#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod access;
mod queue_store;
mod split_time;
mod updater;
use queue_store::{QueueItem, QueueStatus, QueueStore};
use split_time::SplitClock;

#[cfg(windows)]
mod window_chrome;

const THEMES: &str = include_str!("palettes.json");
const MIN_WINDOW_HEIGHT: f32 = 360.0;
const ICON: &[u8] = include_bytes!("../../src/ytduo/assets/icon.png");

fn color(palette: &Value, key: &str) -> Color32 {
    let raw = palette[key].as_str().unwrap_or("#ffffff");
    let rgb = u32::from_str_radix(raw.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

fn project_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.ancestors()
                .find(|root| root.join("src/ytduo/native_worker.py").is_file())
                .map(Path::to_path_buf)
        })
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

fn state_home(root: &Path) -> PathBuf {
    if let Some(override_path) = std::env::var_os("YTDUO_HOME") {
        return PathBuf::from(override_path);
    }
    if std::env::current_exe().is_ok_and(|exe| exe.with_file_name("installed.txt").is_file())
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        return PathBuf::from(local).join("YT-Duo").join("data");
    }
    root.to_owned()
}

fn worker_command(root: &Path) -> Command {
    let packaged = std::env::current_exe().ok().and_then(|path| {
        path.parent()
            .map(|folder| folder.join("worker/ytduo-worker.exe"))
    });
    let mut command = if let Some(worker) = packaged.filter(|path| path.is_file()) {
        Command::new(worker)
    } else {
        let mut command = Command::new("py");
        command
            .args(["-3", "-u", "-m", "ytduo.native_worker"])
            .current_dir(root)
            .env("PYTHONPATH", root.join("src"));
        command
    };
    command.env("PYTHONIOENCODING", "utf-8");
    if std::env::var_os("YTDUO_HOME").is_none() {
        command.env("YTDUO_HOME", state_home(root));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

struct Download {
    controls: Sender<Value>,
    events: Receiver<Value>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Closed,
    Guide,
    Options,
    Terminal,
}

const GUIDE_SECONDS: u64 = 14 * 24 * 60 * 60;

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn guide_remaining(first: u64, now: u64) -> u64 {
    GUIDE_SECONDS.saturating_sub(now.saturating_sub(first))
}

impl Panel {
    fn initial(has_queue: bool, has_preferences: bool) -> Self {
        if has_queue {
            Self::Options
        } else if has_preferences {
            Self::Closed
        } else {
            Self::Guide
        }
    }

    fn toggle(&mut self, panel: Self) {
        *self = if *self == panel { Self::Closed } else { panel };
    }
}

struct Desktop {
    root: PathBuf,
    preferences: PathBuf,
    prefs: Value,
    themes: Value,
    icon: Option<egui::TextureHandle>,
    url: String,
    output: String,
    queue: Vec<String>,
    queue_items: HashMap<String, QueueItem>,
    queue_store: Option<QueueStore>,
    queue_error: Option<String>,
    active_url: Option<String>,
    phase: String,
    title_pending: VecDeque<String>,
    title_job: Option<Receiver<(String, Value)>>,
    preview_cache: HashMap<String, Value>,
    log: String,
    message: String,
    progress: Option<f32>,
    transfer: String,
    speed: String,
    updater: updater::Updater,
    panel: Panel,
    guide_started: u64,
    split: bool,
    split_attempted: bool,
    from: SplitClock,
    to: SplitClock,
    audio: bool,
    automatic: bool,
    selected: Option<usize>,
    copied: HashMap<String, Instant>,
    profiles: Vec<access::Profile>,
    paused: bool,
    confirm: Option<String>,
    download: Option<Download>,
    preview: Value,
    preview_url: String,
    preview_due: Option<Instant>,
    preview_job: Option<Receiver<(String, Value)>>,
    auto_url: Option<String>,
    desired_height: f32,
    queue_page: usize,
}

impl Desktop {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(windows)]
        window_chrome::enable_caption_drag(cc);
        let root = project_root();
        let fallback = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Downloads")
            .join("YT-Duo Downloads");
        let state = state_home(&root);
        let state = state.join(".ytduo");
        let preferences = state.join("native-config.json");
        let (queue_store, rows, queue_error) = match QueueStore::open(&state) {
            Ok((store, rows)) => (Some(store), rows, None),
            Err(error) => (
                None,
                Vec::new(),
                Some(format!("Could not open saved queue. {error}")),
            ),
        };
        let mut rows = rows;
        failures_first(&mut rows, |(_, item)| item.status);
        let queue: Vec<_> = rows.iter().map(|(url, _)| url.clone()).collect();
        let panel = Panel::initial(
            !queue.is_empty(),
            preferences.exists() || state.join("config.json").exists(),
        );
        let mut prefs: Value = [&preferences, &state.join("config.json")]
            .iter()
            .find_map(|file| serde_json::from_slice(&fs::read(file).ok()?).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        access::restore(&mut prefs);
        apply_defaults(&mut prefs);
        // Older builds have no timestamp. Use the original settings file's creation
        // time so an in-place upgrade does not restart the welcome period.
        let guide_started = prefs["guide_started"].as_u64().unwrap_or_else(|| {
            unix_seconds(
                fs::metadata(&preferences)
                    .and_then(|m| m.created())
                    .unwrap_or_else(|_| SystemTime::now()),
            )
        });
        prefs["guide_started"] = json!(guide_started);
        if prefs["always_on_top"] == true {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::AlwaysOnTop,
                ));
        }
        let output = prefs["output_dir"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| fallback.to_string_lossy().into_owned());
        let mut fonts = egui::FontDefinitions::default();
        if let Some(windows) = std::env::var_os("WINDIR") {
            let fonts_path = PathBuf::from(windows).join("Fonts");
            if let Ok(font) = fs::read(fonts_path.join("segoeui.ttf")) {
                fonts
                    .font_data
                    .insert("Segoe UI".into(), egui::FontData::from_owned(font).into());
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .insert(0, "Segoe UI".into());
            }
            if let Ok(font) = fs::read(fonts_path.join("Nirmala.ttc")) {
                fonts
                    .font_data
                    .insert("Nirmala UI".into(), egui::FontData::from_owned(font).into());
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts
                        .families
                        .entry(family)
                        .or_default()
                        .push("Nirmala UI".into());
                }
            }
        }
        cc.egui_ctx.set_fonts(fonts);
        let icon = image::load_from_memory(ICON).ok().map(|image| {
            let rgba = image.to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            );
            cc.egui_ctx
                .load_texture("YT-Duo", color, Default::default())
        });
        Self {
            updater: updater::Updater::new(&cc.egui_ctx, &root),
            root,
            preferences,
            prefs,
            themes: serde_json::from_str(THEMES).unwrap(),
            icon,
            url: String::new(),
            output,
            queue,
            queue_items: rows.into_iter().collect(),
            queue_store,
            queue_error,
            active_url: None,
            phase: String::new(),
            title_pending: VecDeque::new(),
            title_job: None,
            preview_cache: HashMap::new(),
            log: String::new(),
            message: String::new(),
            progress: None,
            transfer: String::new(),
            speed: String::new(),
            panel,
            guide_started,
            split: false,
            split_attempted: false,
            from: SplitClock::new(0),
            to: SplitClock::new(0),
            audio: false,
            automatic: false,
            selected: None,
            copied: HashMap::new(),
            profiles: access::discover(),
            paused: false,
            confirm: None,
            download: None,
            preview: Value::Null,
            preview_url: String::new(),
            preview_due: None,
            preview_job: None,
            auto_url: None,
            desired_height: 0.0,
            queue_page: 0,
        }
    }

    fn reset_split_range(&mut self) {
        self.from = SplitClock::new(0);
        self.to = SplitClock::new(0);
        self.split_attempted = false;
    }

    fn schedule_preview(&mut self, ctx: &egui::Context, pasted: bool) {
        self.reset_split_range();
        self.preview = Value::Null;
        self.preview_due = None;
        self.auto_url = None;
        let mut links = self.url.split_whitespace();
        let first = links.next().unwrap_or_default();
        self.preview_url.clear();
        if first.is_empty() {
            return;
        }
        if links.next().is_some() {
            self.preview =
                json!({"status":"unverified","message":"Multiple links · add them to the queue"});
            return;
        }
        if !url::Url::parse(first).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        }) {
            self.preview = json!({"status":"invalid","message":"Invalid link"});
            return;
        }
        self.preview_url = first.to_owned();
        if pasted && self.automatic {
            self.auto_url = Some(self.preview_url.clone());
        }
        self.preview = json!({"status":"scanning","message":"Scanning…"});
        let delay = Duration::from_millis(if pasted { 0 } else { 180 });
        self.preview_due = Some(Instant::now() + delay);
        ctx.request_repaint_after(delay);
    }

    fn accept_preview(&mut self, ctx: &egui::Context, url: String, result: Value) {
        if result["status"] == "ready" {
            if self.preview_cache.len() >= 64 {
                self.preview_cache.clear();
            }
            self.preview_cache.insert(url.clone(), result.clone());
            if let Some(title) = result["title"].as_str()
                && let Some(item) = self.queue_items.get_mut(&url)
            {
                item.title = title.to_owned();
                self.checkpoint_queue();
            }
        }
        if url != self.preview_url || self.preview_due.is_some() {
            return;
        }
        self.preview = result;
        let ready = if self.audio {
            self.preview["audio"].as_bool().unwrap_or(false)
        } else {
            self.available_heights()
                .is_some_and(|heights| !heights.is_empty())
        };
        if ready
            && self.automatic
            && self.auto_url.take().as_deref() == Some(url.as_str())
            && self.download.is_none()
        {
            self.start(ctx, vec![url], false);
            if self.download.is_some() && !self.split {
                self.url.clear();
                self.schedule_preview(ctx, false);
            }
        }
    }

    fn preview_tick(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.title_job {
            match job.try_recv() {
                Ok((url, result)) => {
                    self.title_job = None;
                    if let Some(item) = self.queue_items.get_mut(&url)
                        && item.title.is_empty()
                        && let Some(title) = result["title"].as_str()
                    {
                        item.title = title.to_owned();
                        self.checkpoint_queue();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.title_job = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(job) = &self.preview_job {
            match job.try_recv() {
                Ok((url, result)) => {
                    self.preview_job = None;
                    self.accept_preview(ctx, url, result);
                }
                Err(mpsc::TryRecvError::Disconnected) => self.preview_job = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(due) = self.preview_due {
            if let Some(delay) = due.checked_duration_since(Instant::now()) {
                ctx.request_repaint_after(delay);
            } else if self.preview_job.is_none() {
                self.preview_due = None;
                let url = self.preview_url.clone();
                if let Some(result) = self.preview_cache.get(&url).cloned() {
                    self.accept_preview(ctx, url, result);
                } else {
                    self.preview_job =
                        Some(link_job(&self.root, ctx, "--preview", url, Value::Null));
                }
            }
        }
        if self.title_job.is_none() && self.preview_due.is_none() && self.preview_job.is_none() {
            while let Some(url) = self.title_pending.pop_front() {
                if self
                    .queue_items
                    .get(&url)
                    .is_some_and(|item| item.title.is_empty())
                {
                    self.title_job =
                        Some(link_job(&self.root, ctx, "--queue-title", url, Value::Null));
                    break;
                }
            }
        }
    }

    fn enqueue(&mut self, urls: Vec<String>) -> Vec<String> {
        let mut added = Vec::new();
        if self.queue_store.is_none() {
            return added;
        }
        if self.split
            && self.from.range_error(&self.to).is_some()
            && urls.iter().any(|url| !self.queue_items.contains_key(url))
        {
            self.split_attempted = true;
            return added;
        }
        let settings = self.download_settings();
        for url in urls {
            if self.queue_items.contains_key(&url) {
                continue;
            }
            let title = self
                .preview_cache
                .get(&url)
                .and_then(|v| v["title"].as_str())
                .unwrap_or_default()
                .to_owned();
            if title.is_empty() {
                self.title_pending.push_back(url.clone());
            }
            self.queue.push(url.clone());
            self.queue_items.insert(
                url.clone(),
                QueueItem {
                    settings: settings.clone(),
                    title,
                    ..QueueItem::default()
                },
            );
            added.push(url);
        }
        if !added.is_empty() && !self.checkpoint_queue() {
            self.queue.truncate(self.queue.len() - added.len());
            for url in &added {
                self.queue_items.remove(url);
            }
            self.title_pending
                .retain(|url| self.queue_items.contains_key(url));
            return Vec::new();
        }
        added
    }

    fn checkpoint_queue(&mut self) -> bool {
        let Some(store) = &self.queue_store else {
            return false;
        };
        let rows = self.queue.iter().map(|url| (url, &self.queue_items[url]));
        self.queue_error = store
            .save(rows)
            .err()
            .map(|error| format!("Could not save the queue. {error}"));
        self.queue_error.is_none()
    }

    fn queue_payload(&self, urls: &[String]) -> Vec<Value> {
        urls.iter()
            .map(|url| {
                let mut settings = self.queue_items[url].settings.clone();
                access::apply(&mut settings, url, &self.prefs, &self.profiles);
                json!({"url":url,"settings":settings})
            })
            .collect()
    }

    fn queue_urls(&self, filter: impl Fn(QueueStatus) -> bool) -> Vec<String> {
        self.queue
            .iter()
            .filter(|url| filter(self.queue_items[*url].status))
            .cloned()
            .collect()
    }

    fn active_item(&self) -> &str {
        self.active_url
            .as_deref()
            .map(|url| {
                let title = &self.queue_items[url].title;
                if title.is_empty() { url } else { title }
            })
            .unwrap_or("Download")
    }

    fn phase(&mut self, phase: &str) {
        if self.phase != phase {
            self.phase = phase.to_owned();
            self.note(&format!("{} · {phase}", self.active_item()));
        }
        self.message = format!("{phase}…");
    }

    fn finish_item(&mut self, url: &str, status: QueueStatus, detail: String) {
        if let Some(item) = self.queue_items.get_mut(url) {
            item.status = status;
            item.detail = detail;
            self.checkpoint_queue();
        }
        if self.active_url.as_deref() == Some(url) {
            self.active_url = None;
        }
    }

    fn available_heights(&self) -> Option<&Vec<Value>> {
        self.preview["heights"][self.prefs["mode"].as_str().unwrap_or("best")].as_array()
    }

    fn link_feedback(&self) -> (String, &str) {
        match self.preview["status"].as_str() {
            Some("ready") if self.audio => {
                if self.preview["audio"] == true {
                    ("Audio available".into(), "success")
                } else {
                    ("No playable audio".into(), "danger")
                }
            }
            Some("ready") => {
                let counts = self.available_heights().map_or(0, |heights| heights.len());
                if counts > 0 {
                    let resolutions = self
                        .available_heights()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_i64)
                        .map(|height| format!("{height}p"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let audio = if self.preview["audio"] == true {
                        " · Audio available"
                    } else {
                        ""
                    };
                    (
                        format!(
                            "{}{counts} video resolutions · {resolutions}{audio}",
                            if self.preview["restricted"] == true {
                                "18+ · "
                            } else {
                                ""
                            }
                        ),
                        "success",
                    )
                } else {
                    ("No playable video for this format".into(), "danger")
                }
            }
            Some(status) => (
                self.preview["message"]
                    .as_str()
                    .unwrap_or("Could not verify")
                    .to_owned(),
                match status {
                    "invalid" => "danger",
                    "scanning" => "text_dim",
                    _ => "warning",
                },
            ),
            None => (String::new(), "text_faint"),
        }
    }

    fn links(&self) -> Vec<String> {
        self.url
            .split_whitespace()
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .map(str::to_owned)
            .collect()
    }

    fn access_controls(&mut self, ui: &mut egui::Ui, header: bool) {
        if access::controls(ui, &mut self.prefs, &mut self.profiles, header)
            && let Err(error) = self.save()
        {
            self.note(&format!("Could not save YouTube access locally. {error}"));
        }
    }

    fn save(&mut self) -> std::io::Result<()> {
        self.prefs["output_dir"] = json!(self.output);
        let bytes = serde_json::to_vec_pretty(&self.prefs)?;
        if let Some(folder) = self.preferences.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.preferences, bytes)
    }

    fn send(&mut self, value: Value) {
        if let Some(job) = &self.download {
            let _ = job.controls.send(value);
        }
    }

    fn download_settings(&self) -> Value {
        json!({
            "output_dir": self.output, "mode": if self.audio {"best"} else {self.prefs["mode"].as_str().unwrap_or("best")},
            "max_height": self.prefs["max_height"], "media_type": if self.audio {"audio"} else {"video"},
            "audio_format": self.prefs["audio_format"].as_str().unwrap_or("original"),
            "audio_bitrate": self.prefs["audio_bitrate"], "use_archive": self.prefs["use_archive"].as_bool().unwrap_or(true),
            "cookies_from_browser": null, "cookie_fallback": [],
            "split_start": self.split.then(|| self.from.timestamp()), "split_end": self.split.then(|| self.to.timestamp())
        })
    }

    fn start(&mut self, ctx: &egui::Context, urls: Vec<String>, numbered: bool) {
        if urls.is_empty()
            || self.download.is_some()
            || self.updater.installing
            || self.updater.updating_downloader
        {
            return;
        }
        let mut unique = std::collections::HashSet::new();
        let urls: Vec<_> = urls
            .into_iter()
            .filter(|url| unique.insert(url.clone()))
            .collect();
        self.enqueue(urls.clone());
        if urls.iter().any(|url| !self.queue_items.contains_key(url)) {
            return;
        }
        if let Err(error) = self.save() {
            self.note(&format!(
                "Could not save preferences to {}. {error} This download will use the current settings.",
                self.preferences.display()
            ));
        }
        for url in &urls {
            let item = self.queue_items.get_mut(url).unwrap();
            if item.settings["numbered"].is_null() {
                item.settings["numbered"] = json!(numbered);
            }
            item.status = QueueStatus::Queued;
            item.detail.clear();
        }
        if !self.checkpoint_queue() {
            return;
        }
        let items = self.queue_payload(&urls);
        self.download = Some(start_worker(
            self.root.clone(),
            ctx.clone(),
            json!({"items": items, "settings": {"numbered": numbered}}),
        ));
        self.paused = false;
        if matches!(self.panel, Panel::Closed | Panel::Guide) {
            self.panel = Panel::Terminal;
        }
        self.progress = Some(0.0);
        self.transfer.clear();
        self.speed.clear();
        self.message = "Preparing…".into();
    }

    fn note(&mut self, message: &str) {
        let message = message.trim();
        if message.is_empty() || self.log.lines().last() == Some(message) {
            return;
        }
        self.log.push_str(message);
        self.log.push('\n');
        if self.log.len() > 64_000 {
            let start = (self.log.len() - 48_000..self.log.len())
                .find(|index| self.log.is_char_boundary(*index))
                .unwrap();
            let boundary = self.log[start..]
                .find('\n')
                .map_or(start, |offset| start + offset + 1);
            self.log.drain(..boundary);
        }
    }

    fn events(&mut self) {
        let events: Vec<_> = self
            .download
            .as_ref()
            .map(|job| job.events.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            let d = &event["data"];
            match event["event"].as_str().unwrap_or_default() {
                "item_start" => {
                    if let Some(url) = d["url"].as_str() {
                        self.active_url = Some(url.to_owned());
                        if let Some(item) = self.queue_items.get_mut(url) {
                            item.status = QueueStatus::Active;
                            item.detail.clear();
                        }
                        if let Some(index) = self.queue.iter().position(|item| item == url) {
                            self.queue_page = index / 3;
                        }
                    }
                    self.phase.clear();
                    self.message = "Checking link…".into();
                    self.progress = Some(0.0);
                    self.transfer.clear();
                    self.speed.clear();
                }
                "probe" => {
                    if let Some(url) = &self.active_url
                        && let Some(item) = self.queue_items.get_mut(url)
                        && let Some(title) = d["title"].as_str()
                    {
                        item.title = title.to_owned();
                        self.checkpoint_queue();
                    }
                    self.phase("Downloading");
                }
                "phase" => {
                    if let Some(label) = d["label"].as_str() {
                        self.phase(label);
                        self.speed.clear();
                    }
                }
                "item_skipped" => {
                    if let Some(url) = d["url"].as_str() {
                        if let Some(title) = d["title"].as_str()
                            && let Some(item) = self.queue_items.get_mut(url)
                        {
                            item.title = title.to_owned();
                        }
                        self.note(&format!("{} · Skipped existing file", self.active_item()));
                        self.finish_item(
                            url,
                            QueueStatus::Skipped,
                            "Existing file found in download history.".into(),
                        );
                    }
                }
                "batch_interrupted" => {
                    if let Some(url) = self.active_url.clone() {
                        self.note(&format!("{} · Stopped", self.active_item()));
                        self.finish_item(
                            &url,
                            QueueStatus::Paused,
                            "Download paused. Select Resume to continue.".into(),
                        );
                    }
                }
                "progress" => {
                    self.progress = Some(
                        d["percent"]
                            .as_str()
                            .unwrap_or("")
                            .trim_end_matches('%')
                            .parse::<f32>()
                            .unwrap_or_default()
                            / 100.0,
                    );
                    self.transfer = transfer_details(d);
                    self.speed = transfer_speed(d["speed_bytes_per_second"].as_f64());
                    self.message = if self.paused {
                        "Paused"
                    } else {
                        "Downloading…"
                    }
                    .into();
                }
                "warning" => {
                    if let Some(message) = d["message"].as_str()
                        && message.starts_with("Could not remove completed temporary stream")
                    {
                        self.note("Cleanup warning · The saved file is ready. A temporary stream could not be removed.");
                    }
                }
                "retry" => self.note(&format!("{} · Retrying transfer", self.active_item())),
                "item_failed" => {
                    let reason = d["reason"].as_str().unwrap_or("Download failed.");
                    let action = d["gui_action"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Retry this item.");
                    self.note(&format!(
                        "{} · Failed\n{reason}\nTry: {action}",
                        self.active_item()
                    ));
                    if let Some(url) = d["url"].as_str() {
                        self.finish_item(url, QueueStatus::Failed, format!("{reason}\n{action}"));
                    }
                }
                "item_ok" => {
                    let path = d["report"]["path"].as_str().unwrap_or_default();
                    let resolution = d["report"]["resolution"]
                        .as_str()
                        .map(|r| format!(" · {r}"))
                        .unwrap_or_default();
                    self.note(&format!("{} · Saved{resolution}", self.active_item()));
                    if let Some(notes) = d["report"]["notes"].as_array() {
                        for note in notes.iter().filter_map(Value::as_str) {
                            self.note(note);
                        }
                    }
                    if let Some(url) = d["url"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| self.active_url.clone())
                    {
                        self.finish_item(&url, QueueStatus::Saved, format!("{path}{resolution}"));
                    }
                    if !path.is_empty()
                        && self.prefs["open_after_download"].as_bool().unwrap_or(false)
                        && let Some(parent) = Path::new(path).parent()
                    {
                        let _ = Command::new("explorer.exe").arg(parent).spawn();
                    }
                }
                "browser_retry" => self.note(&format!(
                    "{} · {} Checking access with {}",
                    self.active_item(),
                    d["reason"].as_str().unwrap_or_default(),
                    d["browser"].as_str().unwrap_or_default()
                )),
                "confirm_redownload" => self.confirm = d["url"].as_str().map(str::to_owned),
                "batch_done" => {
                    if self
                        .queue
                        .iter()
                        .any(|url| self.queue_items[url].status == QueueStatus::Failed)
                    {
                        failures_first(&mut self.queue, |url| self.queue_items[url].status);
                        self.selected = None;
                        self.queue_page = 0;
                        self.checkpoint_queue();
                    }
                    let label = if d["cancelled"].as_bool().unwrap_or(false) {
                        "Stopped"
                    } else {
                        "Done"
                    };
                    self.message = format!(
                        "{label} · {} saved · {} skipped · {} failed",
                        d["completed"], d["skipped"], d["failed"]
                    );
                }
                "worker_error" => {
                    self.progress = None;
                    self.transfer.clear();
                    self.speed.clear();
                    self.message = d["reason"]
                        .as_str()
                        .unwrap_or("Download failed.")
                        .to_owned();
                    let message = self.message.clone();
                    self.note(&message);
                }
                "exit" => {
                    if let Some(url) = self.active_url.clone() {
                        self.finish_item(
                            &url,
                            QueueStatus::Paused,
                            "Download engine stopped before reporting a result. Select Resume."
                                .into(),
                        );
                    }
                    self.confirm = None;
                    self.download = None;
                    self.progress = None;
                    if !d["success"].as_bool().unwrap_or(false) {
                        self.message = d["reason"]
                            .as_str()
                            .unwrap_or("Download engine stopped unexpectedly.")
                            .to_owned();
                        let message = self.message.clone();
                        self.note(&message);
                    }
                }
                _ => {}
            }
        }
    }
}

fn link_job(
    root: &Path,
    ctx: &egui::Context,
    mode: &'static str,
    url: String,
    browser: Value,
) -> Receiver<(String, Value)> {
    let (send, receive) = mpsc::channel();
    let root = root.to_owned();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let result = (|| -> Option<Value> {
            let mut child = worker_command(&root)
                .arg(mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            if let Some(mut input) = child.stdin.take() {
                let _ = writeln!(input, "{}", json!({"url":url,"browser":browser}));
            }
            let deadline =
                Instant::now() + Duration::from_secs(if mode == "--preview" { 12 } else { 7 });
            loop {
                if child.try_wait().ok()?.is_some() {
                    let output = child.wait_with_output().ok()?;
                    return serde_json::from_slice(&output.stdout).ok();
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(40));
            }
        })();
        let fallback = || json!({"status":"unverified","message":"Couldn't check qualities yet. You can still download."});
        let _ = send.send((url, result.unwrap_or_else(fallback)));
        ctx.request_repaint();
    });
    receive
}

fn start_worker(root: PathBuf, ctx: egui::Context, request: Value) -> Download {
    let (controls, commands) = mpsc::channel::<Value>();
    let (events, receive) = mpsc::channel();
    thread::spawn(move || {
        let emit = |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        let failure = |reason: String| {
            emit(json!({"event":"worker_error","data":{"reason":reason}}));
        };
        let packaged_worker = std::env::current_exe().ok().is_some_and(|exe| {
            exe.with_file_name("worker")
                .join("ytduo-worker.exe")
                .is_file()
        });
        if !packaged_worker && !root.join("src/ytduo/native_worker.py").is_file() {
            failure(
                "Download worker is missing. Extract the full portable ZIP before opening YT-Duo."
                    .into(),
            );
            emit(json!({"event":"exit","data":{"success":true}}));
            return;
        }
        let worker = worker_command(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                failure(format!("Could not start download engine. {error}"));
                emit(json!({"event":"exit","data":{"success":true}}));
                return;
            }
        };
        let mut input = worker.stdin.take().unwrap();
        let stdout = worker.stdout.take().unwrap();
        let stderr = worker.stderr.take().unwrap();
        let errors = thread::spawn(move || {
            BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| concise_diagnostic(&line))
                .last()
        });
        let write_events = events.clone();
        let write_ctx = ctx.clone();
        thread::spawn(move || {
            if let Err(error) = writeln!(input, "{request}").and_then(|()| input.flush()) {
                let _ = write_events.send(json!({"event":"worker_error","data":{
                    "reason":format!("Could not send the download request. {error}")
                }}));
                write_ctx.request_repaint();
                return;
            }
            for command in commands {
                if writeln!(input, "{command}")
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    break;
                }
                if command["action"] == "stop" {
                    break;
                }
            }
        });
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(event) = serde_json::from_str::<Value>(&line) {
                emit(event);
            }
        }
        let status = worker.wait();
        let diagnostic = errors.join().ok().flatten();
        emit(json!({"event":"exit","data":{
            "success":status.is_ok_and(|s| s.success()), "reason":diagnostic
        }}));
    });
    Download {
        controls,
        events: receive,
    }
}

fn transfer_speed(speed: Option<f64>) -> String {
    let Some(bytes) = speed.filter(|value| value.is_finite() && *value > 0.0) else {
        return String::new();
    };
    if bytes >= 1_000_000.0 {
        format!("{:.1} MB/s", bytes / 1_000_000.0)
    } else {
        format!("{:.1} KB/s", bytes / 1_000.0)
    }
}

fn transfer_details(data: &Value) -> String {
    let mut fields = Vec::new();
    if let Some(size) = data["transfer_size"]
        .as_str()
        .filter(|size| !size.is_empty())
    {
        fields.push(size.to_owned());
    }
    if let Some(eta) = data["eta"].as_str().filter(|eta| !eta.trim().is_empty()) {
        fields.push(format!("ETA {eta}"));
    }
    fields.join("   ·   ")
}

fn draw_download_progress(
    ui: &mut egui::Ui,
    progress: f32,
    status: &str,
    details: &str,
    speed: &str,
    palette: &Value,
) -> egui::Rect {
    // A progress row must never inherit the viewport's remaining height.
    let (row, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 43.0), egui::Sense::hover());
    let left = 106.0;
    let bar = egui::Rect::from_min_max(
        row.min + egui::vec2(left, 22.0),
        row.max - egui::vec2(0.0, 2.0),
    );
    ui.painter().text(
        egui::pos2(row.left(), bar.center().y),
        egui::Align2::LEFT_CENTER,
        status,
        egui::FontId::proportional(13.0),
        color(palette, "text"),
    );
    ui.painter().text(
        egui::pos2(bar.right(), row.top()),
        egui::Align2::RIGHT_TOP,
        details,
        egui::FontId::proportional(12.0),
        color(palette, "text_dim"),
    );
    let progress = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    ui.put(
        bar,
        egui::ProgressBar::new(progress)
            .desired_width(bar.width())
            .desired_height(bar.height())
            .fill(color(palette, "accent")),
    );
    if !speed.is_empty() {
        let right = bar.right_center() - egui::vec2(7.0, 0.0);
        let filled = bar.left() + bar.width() * progress;
        ui.painter().text(
            right,
            egui::Align2::RIGHT_CENTER,
            speed,
            egui::FontId::proportional(11.0),
            color(
                palette,
                if right.x < filled {
                    "accent_text"
                } else {
                    "text"
                },
            ),
        );
    }
    row
}

fn paint_grip(ui: &egui::Ui, center: egui::Pos2, palette: &Value) {
    ui.painter().line_segment(
        [
            center - egui::vec2(12.0, 0.0),
            center + egui::vec2(12.0, 0.0),
        ],
        egui::Stroke::new(1.4, color(palette, "text_faint").gamma_multiply(0.55)),
    );
}

fn concise_diagnostic(line: &str) -> Option<String> {
    let line = line.trim();
    if line.starts_with("[PYI-")
        || line.starts_with("Traceback")
        || line.starts_with("File ")
        || line.starts_with('^')
        || line.is_empty()
    {
        return None;
    }
    if let Some((kind, detail)) = line.split_once(": ") {
        if kind.ends_with("Error") || kind.eq_ignore_ascii_case("error") {
            let detail = detail.trim_start_matches("ERROR: ").trim();
            return (!detail.is_empty()).then(|| detail.chars().take(240).collect());
        }
    }
    None
}

fn apply_defaults(prefs: &mut Value) {
    for (key, default) in [
        ("always_on_top", json!(false)),
        ("open_after_download", json!(false)),
        ("font_scale", json!(100)),
        ("use_archive", json!(true)),
    ] {
        if prefs[key].is_null() {
            prefs[key] = default;
        }
    }
}

fn quick_guide(ui: &mut egui::Ui, palette: &Value, panel: &mut Panel) {
    let accent = color(palette, "accent");
    egui::Frame::new()
        .fill(color(palette, "surface"))
        .stroke(egui::Stroke::new(1., color(palette, "border")))
        .inner_margin(14)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Welcome to YT-Duo").size(19.).strong().color(color(palette, "text")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, "Got it", palette, 68.).clicked() {
                        *panel = Panel::Closed;
                    }
                });
            });
            for (index, (title, hint)) in [
                ("Download", "Paste a link, choose Video or Music, check quality and Save to, then click Download."),
                ("Queue", "Use + Queue for each link. Review the list in Options, then click Start queue."),
                ("Terminal", "Open Terminal for progress, saved quality and help with failed downloads."),
                ("YouTube access", "For 18+ or private videos, choose a profile in Options that can play the video."),
            ].iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(format!("{:02}",index+1)).color(accent).strong());
                    ui.add_sized([112.,18.],egui::Label::new(RichText::new(*title).strong().color(color(palette,"text"))).halign(egui::Align::Min));
                    ui.add(egui::Label::new(RichText::new(*hint).color(color(palette,"text_dim"))).wrap());
                });
            }
        });
}

fn pill(ui: &mut egui::Ui, text: &str, selected: bool, palette: &Value) -> egui::Response {
    let ink = color(palette, if selected { "accent" } else { "text" });
    let fill = color(
        palette,
        if selected {
            "surface_hi"
        } else {
            "surface_alt"
        },
    );
    ui.add(
        egui::Button::new(RichText::new(text).color(ink).strong())
            .fill(fill)
            .stroke(egui::Stroke::new(
                1.0,
                color(palette, if selected { "accent" } else { "border" }),
            ))
            .corner_radius(6)
            .min_size(egui::vec2(54.0, 28.0)),
    )
}

fn compact_control(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    size: f32,
    enabled: bool,
    palette: &Value,
) -> egui::Response {
    let button = egui::Button::new(
        RichText::new(glyph)
            .size(17.0)
            .color(color(palette, "text")),
    )
    .fill(color(palette, "surface_alt"))
    .stroke(egui::Stroke::new(1.0, color(palette, "border")))
    .corner_radius(6)
    .min_size(egui::vec2(size, size));
    ui.add_enabled(enabled, button).on_hover_text(label)
}

fn queue_status_mark(ui: &mut egui::Ui, status: QueueStatus, palette: &Value) {
    let (space, _) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
    let center = space.center();
    let painter = ui.painter();
    let offset = |x, y| center + egui::vec2(x, y);
    match status {
        QueueStatus::Paused => {
            let stroke = egui::Stroke::new(1.8, color(palette, "text_dim"));
            for x in [-2.5, 2.5] {
                painter.line_segment([offset(x, -4.0), offset(x, 4.0)], stroke);
            }
        }
        QueueStatus::Active => {
            let ink = color(palette, "accent");
            painter.circle_filled(center, 7.0, ink.gamma_multiply(0.17));
            painter.circle_filled(center, 5.5, ink.gamma_multiply(0.3));
            painter.circle_filled(center, 3.5, ink);
        }
        QueueStatus::Saved => {
            let stroke = egui::Stroke::new(1.9, color(palette, "success"));
            painter.line_segment([offset(-5.0, 0.0), offset(-1.5, 3.4)], stroke);
            painter.line_segment([offset(-1.5, 3.4), offset(5.0, -4.0)], stroke);
        }
        QueueStatus::Failed => {
            let ink = color(palette, "danger");
            painter.add(egui::Shape::closed_line(
                vec![offset(0.0, -6.0), offset(6.5, 5.0), offset(-6.5, 5.0)],
                egui::Stroke::new(1.4, ink),
            ));
            painter.line_segment(
                [offset(0.0, -2.5), offset(0.0, 0.8)],
                egui::Stroke::new(1.4, ink),
            );
            painter.circle_filled(offset(0.0, 3.0), 0.8, ink);
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
enum Triangle {
    Up,
    Down,
    Right,
}

fn paint_triangle(ui: &egui::Ui, center: egui::Pos2, direction: Triangle, ink: Color32) {
    let points = match direction {
        Triangle::Up => [(-3.6, 2.1), (3.6, 2.1), (0.0, -2.6)],
        Triangle::Down => [(-3.6, -2.1), (3.6, -2.1), (0.0, 2.6)],
        Triangle::Right => [(-2.1, -3.6), (-2.1, 3.6), (2.6, 0.0)],
    };
    ui.painter().add(egui::Shape::convex_polygon(
        points
            .into_iter()
            .map(|(x, y)| center + egui::vec2(x, y))
            .collect(),
        ink,
        egui::Stroke::NONE,
    ));
}

fn menu_button(ui: &mut egui::Ui, title: &str, selected: bool, palette: &Value) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 11.;
        pill(ui, title, selected, palette)
    })
    .inner
}

fn disclosure(
    ui: &mut egui::Ui,
    title: &str,
    direction: Triangle,
    palette: &Value,
) -> egui::Response {
    let button = menu_button(ui, &format!("{title}    "), false, palette);
    paint_triangle(
        ui,
        egui::pos2(button.rect.right() - 13.0, button.rect.center().y),
        direction,
        color(palette, "text"),
    );
    button
}

fn primary(ui: &mut egui::Ui, text: &str, palette: &Value, width: f32) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .color(color(palette, "accent_text"))
                .strong(),
        )
        .fill(color(palette, "accent"))
        .corner_radius(6)
        .min_size(egui::vec2(width, 34.0)),
    )
}

fn retry_button(text: &str, palette: &Value) -> egui::Button<'static> {
    let danger = color(palette, "danger");
    egui::Button::new(RichText::new(text.to_owned()).color(danger).strong())
        .fill(color(palette, "surface_alt"))
        .stroke(egui::Stroke::new(1.0, danger))
        .corner_radius(6)
}

fn label(ui: &mut egui::Ui, text: &str, palette: &Value) {
    ui.add_sized(
        [74.0, 26.0],
        egui::Label::new(RichText::new(text).color(color(palette, "text_dim")))
            .halign(egui::Align::Min),
    );
}

impl eframe::App for Desktop {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.events();
        if let Some(result) = self.updater.poll() {
            match result {
                Ok(path) if !self.updater.installed => {
                    if let Some(folder) = path.parent() {
                        let _ = Command::new("explorer.exe").arg(folder).spawn();
                    }
                }
                Ok(path) => match self
                    .save()
                    .and_then(|()| updater::launch_verified_setup(&path))
                {
                    Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(error) => self.message = format!("Could not start the installer. {error}"),
                },
                Err(error) => self.message = error,
            }
        }
        self.preview_tick(&ctx);
        let remaining = guide_remaining(self.guide_started, unix_seconds(SystemTime::now()));
        if remaining == 0 {
            if self.panel == Panel::Guide {
                self.panel = Panel::Closed;
            }
        } else {
            ctx.request_repaint_after(Duration::from_secs(remaining));
        }
        let name = self.prefs["theme"].as_str().unwrap_or("dark");
        let palette = self.themes["palettes"]
            .get(name)
            .unwrap_or(&self.themes["palettes"]["dark"])
            .clone();
        let mut visuals = if name == "light" {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        visuals.override_text_color = Some(color(&palette, "text"));
        visuals.window_fill = color(&palette, "surface");
        visuals.panel_fill = color(&palette, "bg");
        visuals.extreme_bg_color = color(&palette, "surface_alt");
        visuals.selection.bg_fill = color(&palette, "accent");
        visuals.widgets.inactive.bg_fill = color(&palette, "surface_alt");
        visuals.widgets.hovered.bg_fill = color(&palette, "surface_hi");
        ctx.set_visuals(visuals);
        let scale = self.prefs["font_scale"].as_f64().unwrap_or(100.0) as f32 / 100.0;
        ctx.set_zoom_factor(scale.clamp(0.9, 1.25));
        let active = self.download.is_some();
        root.painter()
            .rect_filled(root.max_rect(), 10.0, color(&palette, "bg"));
        root.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);

        let layout = egui::Frame::new()
            .corner_radius(10)
            .fill(color(&palette, "bg"))
            .inner_margin(egui::Margin {
                left: 22,
                right: 22,
                top: 18,
                bottom: 18,
            })
            .stroke(egui::Stroke::new(1.0, color(&palette, "accent")))
            .show(root, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);
                // Keep unchecked boxes legible in both light and dark palettes.
                let widgets = &mut ui.visuals_mut().widgets;
                for state in [
                    &mut widgets.inactive,
                    &mut widgets.hovered,
                    &mut widgets.active,
                ] {
                    state.bg_stroke = egui::Stroke::new(1.0, color(&palette, "text_dim"));
                    state.fg_stroke = egui::Stroke::new(1.4, color(&palette, "text"));
                }
                ui.horizontal(|ui| {
                    if let Some(icon) = &self.icon {
                        let (slot, _) =
                            ui.allocate_exact_size(egui::vec2(30.0, 32.0), egui::Sense::hover());
                        ui.painter().image(
                            icon.id(),
                            egui::Rect::from_center_size(
                                slot.center() + egui::vec2(0.0, 4.0),
                                egui::vec2(30.0, 30.0),
                            ),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    let title = ui.add(
                        egui::Label::new(RichText::new("YT-Duo").size(29.0).strong())
                            .sense(egui::Sense::drag()),
                    );
                    if title.is_pointer_button_down_on()
                        && ctx.input(|i| i.pointer.primary_pressed())
                    {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if compact_control(ui, "×", "Close YT-Duo", 28.0, true, &palette).clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if compact_control(ui, "−", "Minimize", 28.0, true, &palette).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        let themes = menu_button(ui, "Themes    ", false, &palette);
                        let popup = egui::Popup::menu(&themes);
                        paint_triangle(
                            ui,
                            egui::pos2(themes.rect.right() - 13.0, themes.rect.center().y),
                            if popup.is_open() {
                                Triangle::Up
                            } else {
                                Triangle::Down
                            },
                            color(&palette, "text"),
                        );
                        popup.show(|ui| {
                            for theme in [
                                "dark", "light", "midnight", "green", "orange", "pink", "yellow",
                                "contrast",
                            ] {
                                let title = self.themes["labels"][theme].as_str().unwrap_or(theme);
                                if ui
                                    .selectable_label(
                                        self.prefs["theme"].as_str().unwrap_or("dark") == theme,
                                        title,
                                    )
                                    .clicked()
                                {
                                    self.prefs["theme"] = json!(theme);
                                    let _ = self.save();
                                    ui.close();
                                }
                            }
                        });
                        let options = disclosure(
                            ui,
                            "Options",
                            if self.panel == Panel::Options {
                                Triangle::Up
                            } else {
                                Triangle::Down
                            },
                            &palette,
                        );
                        if options.clicked() {
                            self.panel.toggle(Panel::Options);
                        }
                        let leftmost = if remaining > 0 {
                            let guide = menu_button(
                                ui,
                                "Quick guide",
                                self.panel == Panel::Guide,
                                &palette,
                            );
                            if guide.clicked() {
                                self.panel.toggle(Panel::Guide);
                            }
                            guide.rect
                        } else {
                            options.rect
                        };
                        #[cfg(windows)]
                        window_chrome::set_drag_area(
                            leftmost.left() - 3.,
                            leftmost.bottom(),
                            ctx.pixels_per_point(),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 278.).max(100.);
                    ui.add_sized(
                        [width, 22.],
                        egui::Label::new(
                            RichText::new("Download YouTube videos in the best available quality.")
                                .color(color(&palette, "text_dim"))
                                .size(15.0),
                        )
                        .halign(egui::Align::Min)
                        .wrap(),
                    );
                    self.access_controls(ui, true);
                });

                ui.scope(|ui| {
                    let mut start = false;
                    ui.horizontal(|ui| {
                        let edit_width = (ui.available_width() - 247.0).max(100.0);
                        egui::Frame::new()
                            .fill(color(&palette, "surface_alt"))
                            .stroke(egui::Stroke::new(1.0, color(&palette, "border")))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(7, 1))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (feedback, status_ink) = self.link_feedback();
                                    if self.preview["status"] == "scanning" {
                                        ui.add_sized(
                                            [18.0, 30.0],
                                            egui::Spinner::new()
                                                .size(16.0)
                                                .color(color(&palette, "accent")),
                                        )
                                        .on_hover_text("Scanning link…");
                                    } else {
                                        let (dot, status) = ui.allocate_exact_size(
                                            egui::vec2(18.0, 30.0),
                                            egui::Sense::hover(),
                                        );
                                        if !feedback.is_empty() {
                                            status.on_hover_text(feedback);
                                        }
                                        let marker = egui::Rect::from_center_size(
                                            dot.center(),
                                            egui::vec2(5.0, 15.0),
                                        );
                                        ui.painter().rect_filled(
                                            marker,
                                            2,
                                            color(&palette, status_ink),
                                        );
                                    }
                                    let edit = ui.add_sized(
                                        [edit_width, 30.0],
                                        egui::TextEdit::singleline(&mut self.url)
                                            .frame(egui::Frame::NONE)
                                            .vertical_align(egui::Align::Center)
                                            .hint_text("Paste a YouTube link…"),
                                    );
                                    if edit.changed() {
                                        let pasted = ui.input(|i| {
                                            i.events
                                                .iter()
                                                .any(|event| matches!(event, egui::Event::Paste(_)))
                                        });
                                        self.schedule_preview(&ctx, pasted);
                                    }
                                    if self.url.is_empty() {
                                        ui.allocate_space(egui::vec2(26.0, 26.0));
                                    } else {
                                        if compact_control(
                                            ui,
                                            "×",
                                            "Clear link",
                                            26.0,
                                            true,
                                            &palette,
                                        )
                                        .clicked()
                                        {
                                            self.url.clear();
                                            self.schedule_preview(&ctx, false);
                                        }
                                    }
                                    start |= edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                });
                            });
                        start |= primary(ui, "Download", &palette, 86.0).clicked();
                        if pill(ui, "+ Queue", false, &palette).clicked() {
                            let urls = self.enqueue(self.links());
                            if !urls.is_empty() && self.panel == Panel::Guide {
                                self.panel = Panel::Options;
                            }
                            if active && !urls.is_empty() {
                                self.send(
                                    json!({"action":"add","items":self.queue_payload(&urls)}),
                                );
                            }
                            if !urls.is_empty() {
                                self.url.clear();
                                self.schedule_preview(&ctx, false);
                            }
                        }
                    });
                    if start {
                        let urls = self.links();
                        if active && !urls.is_empty() {
                            let urls = self.enqueue(urls);
                            if !urls.is_empty() {
                                self.send(
                                    json!({"action":"add","items":self.queue_payload(&urls)}),
                                );
                                self.url.clear();
                                self.schedule_preview(&ctx, false);
                            }
                        } else if !urls.is_empty() {
                            self.start(&ctx, urls, false);
                            if self.download.is_some() && !self.split {
                                self.url.clear();
                                self.schedule_preview(&ctx, false);
                            }
                        }
                    }
                    ui.horizontal(|ui| {
                        label(ui, "Download", &palette);
                        if pill(ui, "Video", !self.audio, &palette).clicked() {
                            self.audio = false;
                        }
                        if pill(ui, "Music", self.audio, &palette).clicked() {
                            self.audio = true;
                        }
                        ui.checkbox(&mut self.automatic, "Auto download");
                        if ui.checkbox(&mut self.split, "Split").changed() && self.split {
                            self.reset_split_range();
                        }
                    });
                    ui.horizontal(|ui| {
                        label(ui, "Quality", &palette);
                        if self.audio {
                            for (name, value) in [
                                ("Best", None),
                                ("128 kbps", Some(128)),
                                ("192 kbps", Some(192)),
                                ("256 kbps", Some(256)),
                                ("320 kbps", Some(320)),
                            ] {
                                let selected = self.prefs["audio_bitrate"].as_i64() == value;
                                if pill(ui, &name, selected, &palette).clicked() {
                                    self.prefs["audio_bitrate"] = json!(value);
                                    if value.is_some() {
                                        self.prefs["audio_format"] = json!("mp3");
                                    }
                                }
                            }
                        } else {
                            let displayed = [2160, 1440, 1080, 720, 480, 360];
                            let extra: Vec<i64> = self
                                .available_heights()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_i64)
                                .filter(|height| !displayed.contains(height))
                                .collect();
                            let choices = std::iter::once((String::from("Best"), None)).chain(
                                displayed
                                    .into_iter()
                                    .map(|height| (format!("{height}p"), Some(height))),
                            );
                            for (name, value) in choices {
                                let selected = self.prefs["max_height"].as_i64() == value;
                                let offered = value.is_some_and(|height| {
                                    self.available_heights().is_some_and(|heights| {
                                        heights.iter().any(|item| item.as_i64() == Some(height))
                                    })
                                });
                                let response = if offered && !selected {
                                    ui.add(
                                        egui::Button::new(
                                            RichText::new(&name)
                                                .color(color(&palette, "success"))
                                                .strong(),
                                        )
                                        .fill(color(&palette, "surface_alt"))
                                        .corner_radius(6)
                                        .stroke(egui::Stroke::new(1.0, color(&palette, "success")))
                                        .min_size(egui::vec2(54.0, 28.0)),
                                    )
                                } else {
                                    pill(ui, &name, selected, &palette)
                                };
                                if response.clicked() {
                                    self.prefs["max_height"] = json!(value);
                                }
                            }
                            if !extra.is_empty() {
                                let selected = self.prefs["max_height"].as_i64();
                                let title = selected
                                    .filter(|height| extra.contains(height))
                                    .map_or_else(|| "…".into(), |height| format!("{height}p …"));
                                let more = pill(
                                    ui,
                                    &title,
                                    selected.is_some_and(|height| extra.contains(&height)),
                                    &palette,
                                )
                                .on_hover_text("More available resolutions");
                                egui::Popup::menu(&more).show(|ui| {
                                    for height in extra {
                                        if ui
                                            .selectable_label(
                                                selected == Some(height),
                                                format!("{height}p"),
                                            )
                                            .clicked()
                                        {
                                            self.prefs["max_height"] = json!(height);
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        label(ui, "Format", &palette);
                        if self.audio {
                            for (name, key) in [("Original", "original"), ("MP3", "mp3")] {
                                if pill(
                                    ui,
                                    name,
                                    self.prefs["audio_format"].as_str().unwrap_or("original")
                                        == key,
                                    &palette,
                                )
                                .clicked()
                                {
                                    self.prefs["audio_format"] = json!(key);
                                    if key == "original" {
                                        self.prefs["audio_bitrate"] = Value::Null;
                                    }
                                }
                            }
                        } else {
                            for (name, key) in [
                                ("Best quality", "best"),
                                ("Smaller file", "efficient"),
                                ("Most compatible", "compat"),
                            ] {
                                if pill(
                                    ui,
                                    name,
                                    self.prefs["mode"].as_str().unwrap_or("best") == key,
                                    &palette,
                                )
                                .clicked()
                                {
                                    self.prefs["mode"] = json!(key);
                                }
                            }
                            let detail = match self.prefs["mode"].as_str().unwrap_or("best") {
                                "efficient" => "Same resolution, AV1 where offered",
                                "compat" => "H.264 + AAC (MP4)",
                                _ => "Highest resolution available (MKV)",
                            };
                            ui.label(
                                RichText::new(detail)
                                    .color(color(&palette, "text_dim"))
                                    .size(12.0),
                            );
                        }
                    });
                    if self.split {
                        ui.horizontal(|ui| {
                            let surface = color(&palette, "surface_alt");
                            let border = color(&palette, "border");
                            label(ui, "From", &palette);
                            if self.from.draw(ui, "From", surface, border) {
                                self.to.follow_from(&self.from);
                                self.split_attempted = false;
                            }
                            ui.label(RichText::new("To").color(color(&palette, "text_dim")));
                            if self.to.draw(ui, "To", surface, border) {
                                self.split_attempted = false;
                            }
                            let both_zero =
                                self.from.seconds() == Some(0) && self.to.seconds() == Some(0);
                            let error = if !both_zero || self.split_attempted {
                                self.from.range_error(&self.to)
                            } else {
                                None
                            };
                            ui.label(
                                RichText::new(error.unwrap_or("HH:MM:SS · replay only")).color(
                                    color(
                                        &palette,
                                        if error.is_some() {
                                            "danger"
                                        } else {
                                            "text_faint"
                                        },
                                    ),
                                ),
                            );
                        });
                    }
                    ui.horizontal(|ui| {
                        label(ui, "Save to", &palette);
                        let path_width = (ui.available_width() - 142.0).max(20.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(path_width, 28.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(path_width);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.output)
                                            .color(color(&palette, "text_dim")),
                                    )
                                    .halign(egui::Align::Min)
                                    .truncate(),
                                )
                                .on_hover_text(&self.output);
                            },
                        );
                        if pill(ui, "Open", false, &palette).clicked() {
                            let _ = Command::new("explorer.exe").arg(&self.output).spawn();
                        }
                        if pill(ui, "Browse", false, &palette).clicked() {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_directory(&self.output)
                                .pick_folder()
                            {
                                self.output = folder.to_string_lossy().into_owned();
                                let _ = self.save();
                            }
                        }
                    });

                    if let Some(progress) = self.progress {
                        draw_download_progress(
                            ui,
                            progress,
                            &self.message,
                            &self.transfer,
                            &self.speed,
                            &palette,
                        );
                    }

                    if self.panel == Panel::Guide {
                        quick_guide(ui, &palette, &mut self.panel);
                    }
                    if self.panel == Panel::Options {
                        egui::Frame::new()
                            .fill(color(&palette, "surface"))
                            .inner_margin(12)
                            .corner_radius(6)
                            .stroke(egui::Stroke::new(1.0, color(&palette, "border")))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let mut archive =
                                    self.prefs["use_archive"].as_bool().unwrap_or(true);
                                let mut open =
                                    self.prefs["open_after_download"].as_bool().unwrap_or(false);
                                let mut top =
                                    self.prefs["always_on_top"].as_bool().unwrap_or(false);
                                let mut scale = self.prefs["font_scale"].as_i64().unwrap_or(100);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.checkbox(&mut top, "Always on top").changed() {
                                        self.prefs["always_on_top"] = json!(top);
                                        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                                            if top {
                                                egui::WindowLevel::AlwaysOnTop
                                            } else {
                                                egui::WindowLevel::Normal
                                            },
                                        ));
                                    }
                                    ui.checkbox(&mut open, "Open folder after downloads");
                                    ui.add_space(6.);
                                    ui.separator();
                                    ui.add_space(6.);
                                    ui.label("Interface size");
                                    egui::ComboBox::from_id_salt("font-scale")
                                        .selected_text(format!("{scale}%"))
                                        .show_ui(ui, |ui| {
                                            for value in [90, 100, 110, 125] {
                                                ui.selectable_value(
                                                    &mut scale,
                                                    value,
                                                    format!("{value}%"),
                                                );
                                            }
                                        });
                                });
                                ui.checkbox(&mut archive, "Skip already downloaded items");
                                self.prefs["use_archive"] = json!(archive);
                                self.prefs["open_after_download"] = json!(open);
                                self.prefs["font_scale"] = json!(scale);

                                self.access_controls(ui, false);
                                self.copied.retain(|_, expiry| *expiry > Instant::now());
                                ui.label(RichText::new("Queue").strong());
                                let pages = self.queue.len().div_ceil(3).max(1);
                                self.queue_page = self.queue_page.min(pages - 1);
                                let mut run_row = None;
                                ui.indent("queue-items", |ui| {
                                    for (index, url) in self
                                        .queue
                                        .iter()
                                        .enumerate()
                                        .skip(self.queue_page * 3)
                                        .take(3)
                                    {
                                        let item = &self.queue_items[url];
                                        let title = if item.title.is_empty() {
                                            url
                                        } else {
                                            &item.title
                                        };
                                        let tip = if item.detail.is_empty() {
                                            url.clone()
                                        } else {
                                            format!("{url}\n{}", item.detail)
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(format!("{}.", index + 1));
                                            queue_status_mark(ui, item.status, &palette);
                                            ui.label(
                                                RichText::new(match item.status {
                                                    QueueStatus::Failed
                                                        if item.detail.starts_with("18+") =>
                                                    {
                                                        "Failed · 18+"
                                                    }
                                                    QueueStatus::Failed
                                                        if item
                                                            .detail
                                                            .starts_with("Private video") =>
                                                    {
                                                        "Failed · Private"
                                                    }
                                                    _ => item.status.label(),
                                                })
                                                .color(color(&palette, "text_dim"))
                                                .strong(),
                                            )
                                            .on_hover_text(&tip);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let copy = if self.copied.contains_key(url) {
                                                        egui::Button::new(
                                                            RichText::new("Copied")
                                                                .color(Color32::WHITE)
                                                                .strong(),
                                                        )
                                                        .fill(Color32::from_rgb(17, 120, 70))
                                                    } else {
                                                        egui::Button::new("Copy")
                                                    };
                                                    if ui
                                                        .add(
                                                            copy.min_size(egui::vec2(68., 28.))
                                                                .corner_radius(9),
                                                        )
                                                        .on_hover_text("Copy link")
                                                        .clicked()
                                                    {
                                                        ctx.copy_text(url.clone());
                                                        self.copied.insert(
                                                            url.clone(),
                                                            Instant::now() + Duration::from_secs(5),
                                                        );
                                                        ctx.request_repaint();
                                                        ctx.request_repaint_after(
                                                            Duration::from_secs(5),
                                                        );
                                                    }
                                                    let action = match item.status {
                                                        QueueStatus::Failed => "Retry",
                                                        QueueStatus::Paused => "Resume",
                                                        _ => "Download",
                                                    };
                                                    if ui
                                                        .add_enabled(
                                                            !active,
                                                            if item.status == QueueStatus::Failed {
                                                                retry_button(action, &palette)
                                                            } else {
                                                                egui::Button::new(action)
                                                            }
                                                            .min_size(egui::vec2(94., 28.))
                                                            .corner_radius(9),
                                                        )
                                                        .clicked()
                                                    {
                                                        run_row = Some(url.clone());
                                                    }
                                                    let row = ui
                                                        .add_sized(
                                                            [ui.available_width(), 28.],
                                                            egui::Label::new(
                                                                RichText::new(title)
                                                                    .color(color(&palette, "text"))
                                                                    .background_color(
                                                                        if self.selected
                                                                            == Some(index)
                                                                        {
                                                                            color(
                                                                                &palette,
                                                                                "surface_hi",
                                                                            )
                                                                        } else {
                                                                            Color32::TRANSPARENT
                                                                        },
                                                                    ),
                                                            )
                                                            .halign(egui::Align::Min)
                                                            .sense(egui::Sense::click())
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(&tip);
                                                    if row.clicked() {
                                                        self.selected = Some(index);
                                                    }
                                                    if row.double_clicked() && !active {
                                                        run_row = Some(url.clone());
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                                if let Some(url) = run_row {
                                    self.start(&ctx, vec![url], false);
                                }
                                if pages > 1 {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_enabled(
                                                self.queue_page > 0,
                                                egui::Button::new("Previous").corner_radius(8),
                                            )
                                            .clicked()
                                        {
                                            self.queue_page -= 1;
                                        }
                                        ui.label(format!("{} / {pages}", self.queue_page + 1));
                                        if ui
                                            .add_enabled(
                                                self.queue_page + 1 < pages,
                                                egui::Button::new("Next").corner_radius(8),
                                            )
                                            .clicked()
                                        {
                                            self.queue_page += 1;
                                        }
                                    });
                                }
                                ui.add_enabled_ui(!active, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new("Remove selected")
                                                    .corner_radius(8),
                                            )
                                            .clicked()
                                        {
                                            if let Some(index) = self
                                                .selected
                                                .take()
                                                .filter(|index| *index < self.queue.len())
                                            {
                                                let url = self.queue.remove(index);
                                                self.queue_items.remove(&url);
                                                self.checkpoint_queue();
                                            }
                                        }
                                        if ui
                                            .add(egui::Button::new("Clear").corner_radius(8))
                                            .clicked()
                                        {
                                            self.queue.clear();
                                            self.queue_items.clear();
                                            self.title_pending.clear();
                                            self.selected = None;
                                            self.checkpoint_queue();
                                        }
                                    });
                                });
                            });
                    }

                    ui.horizontal(|ui| {
                        if disclosure(
                            ui,
                            "Terminal",
                            if self.panel == Panel::Terminal {
                                Triangle::Down
                            } else {
                                Triangle::Right
                            },
                            &palette,
                        )
                        .clicked()
                        {
                            self.panel.toggle(Panel::Terminal);
                            // The upper panels have already been laid out for this pass.
                            ctx.request_discard("switch to or from Terminal");
                        }
                        if active {
                            if pill(
                                ui,
                                if self.paused { "Resume" } else { "Pause" },
                                false,
                                &palette,
                            )
                            .clicked()
                            {
                                self.paused = !self.paused;
                                self.send(
                                    json!({"action":if self.paused {"pause"} else {"resume"}}),
                                );
                                self.message = if self.paused {
                                    "Pausing…"
                                } else {
                                    "Resuming…"
                                }
                                .into();
                            }
                            if pill(ui, "Cancel", false, &palette).clicked() {
                                self.send(json!({"action":"stop"}));
                                self.message = "Stopping…".into();
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let waiting = self.queue_urls(|s| {
                                s == QueueStatus::Queued || s == QueueStatus::Paused
                            });
                            let waiting_count = waiting.len();
                            let recover = waiting
                                .iter()
                                .any(|url| self.queue_items[url].status == QueueStatus::Paused);
                            let failed = self.queue_urls(|s| s == QueueStatus::Failed);
                            ui.add_enabled_ui(!active && !waiting.is_empty(), |ui| {
                                let action = if recover {
                                    "Resume queue"
                                } else {
                                    "Start queue"
                                };
                                if primary(ui, action, &palette, 108.0).clicked() {
                                    self.start(&ctx, waiting, true);
                                }
                            });
                            if !failed.is_empty()
                                && ui
                                    .add_enabled(
                                        !active,
                                        retry_button(
                                            &format!("Retry failed ({})", failed.len()),
                                            &palette,
                                        )
                                        .min_size(egui::vec2(0.0, 34.0)),
                                    )
                                    .clicked()
                            {
                                self.start(&ctx, failed, true);
                            }
                            if waiting_count > 0
                                && pill(
                                    ui,
                                    &format!(
                                        "{waiting_count} {}",
                                        if recover { "waiting" } else { "queued" }
                                    ),
                                    false,
                                    &palette,
                                )
                                .on_hover_text("Show the download queue")
                                .clicked()
                            {
                                self.panel = Panel::Options;
                            }
                            if self.progress.is_none() && !self.message.is_empty() {
                                let width = ui.available_width().max(0.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(width, 28.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_width(width);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&self.message)
                                                    .color(color(&palette, "text_dim")),
                                            )
                                            .halign(egui::Align::Min)
                                            .truncate(),
                                        )
                                        .on_hover_text(&self.message);
                                    },
                                );
                            }
                        });
                    });
                    if let Some(error) = &self.queue_error {
                        ui.colored_label(color(&palette, "danger"), error);
                    }
                    if self.panel == Panel::Terminal {
                        egui::Frame::new()
                            .fill(color(&palette, "surface"))
                            .inner_margin(10)
                            .stroke(egui::Stroke::new(1.0, color(&palette, "border")))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(ui.available_width(), 86.0));
                                egui::ScrollArea::vertical()
                                    .id_salt("terminal")
                                    .max_height(115.0)
                                    .stick_to_bottom(true)
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&self.log)
                                                .size(13.0)
                                                .color(color(&palette, "text_dim")),
                                        );
                                    });
                            });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("v{}", updater::VERSION))
                                .color(color(&palette, "text_faint")),
                        );
                        self.updater.draw(ui, &self.root, active, &palette);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.hyperlink_to(
                                RichText::new("★ Star on GitHub")
                                    .color(Color32::from_rgb(232, 177, 66))
                                    .strong(),
                                "https://github.com/4Raisan/YT-Duo",
                            );
                            ui.hyperlink_to(
                                "View release",
                                "https://github.com/4Raisan/YT-Duo/releases/latest",
                            );
                        });
                    });
                });
            });

        let shell = layout.response.rect;
        paint_grip(
            root,
            egui::pos2(shell.center().x, shell.top() + 7.0),
            &palette,
        );
        paint_grip(
            root,
            egui::pos2(shell.center().x, shell.bottom() - 7.0),
            &palette,
        );
        let limit = ctx
            .input(|input| input.viewport().monitor_size)
            .map_or(1050.0, |size| (size.y - 48.0).max(MIN_WINDOW_HEIGHT));
        let height = (layout.response.rect.height() + 1.0)
            .ceil()
            .clamp(MIN_WINDOW_HEIGHT, limit);
        if (self.desired_height - height).abs() > 1.0 {
            self.desired_height = height;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                ctx.viewport_rect().width(),
                height,
            )));
        }

        if let Some(url) = self.confirm.clone() {
            egui::Window::new("Already downloaded")
                .collapsible(false)
                .resizable(false)
                .show(&ctx, |ui| {
                    ui.label(url);
                    ui.label("Download it again?");
                    ui.horizontal(|ui| {
                        for (text, approved) in [("Download again", true), ("Skip", false)] {
                            if ui.button(text).clicked() {
                                self.send(json!({"action":"confirm","approved":approved}));
                                self.confirm = None;
                            }
                        }
                    });
                });
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if active {
                self.send(json!({"action":"stop"}));
            }
            if self.queue_error.is_some() {
                self.checkpoint_queue();
            }
            let _ = self.save();
        }
    }
}

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([730.0, MIN_WINDOW_HEIGHT])
        .with_min_inner_size([675.0, MIN_WINDOW_HEIGHT])
        .with_maximize_button(false)
        .with_decorations(false);
    if let Ok(icon) = image::load_from_memory(ICON) {
        let icon = icon.into_rgba8();
        viewport = viewport.with_icon(egui::IconData {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.into_raw(),
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "YT-Duo",
        options,
        Box::new(|cc| Ok(Box::new(Desktop::new(cc)))),
    )
}

fn failures_first<T>(rows: &mut [T], status: impl Fn(&T) -> QueueStatus) {
    rows.sort_by_key(|row| status(row) != QueueStatus::Failed);
}

#[cfg(test)]
mod layout_tests {
    use super::{Panel, THEMES, concise_diagnostic, draw_download_progress};
    use eframe::egui;
    use serde_json::Value;

    #[test]
    fn guide_expires_after_fourteen_days() {
        let start = 100;
        assert_eq!(super::guide_remaining(start, start + 14 * 86400 - 1), 1);
        assert_eq!(super::guide_remaining(start, start + 14 * 86400), 0);
        assert_eq!(super::guide_remaining(start, start + 30 * 86400), 0);
    }

    #[test]
    fn all_three_panels_replace_each_other() {
        for mut panel in [Panel::Guide, Panel::Options, Panel::Terminal] {
            for target in [Panel::Terminal, Panel::Guide, Panel::Options, Panel::Guide] {
                let old = panel;
                panel.toggle(target);
                assert!(panel == if old == target { Panel::Closed } else { target });
            }
        }
    }

    #[test]
    fn first_launch_defaults_and_returning_users() {
        let mut prefs = serde_json::json!({});
        super::apply_defaults(&mut prefs);
        assert_eq!(
            prefs,
            serde_json::json!({"always_on_top":false,"open_after_download":false,"font_scale":100,"use_archive":true})
        );
        prefs["open_after_download"] = Value::Bool(true);
        prefs["font_scale"] = 125.into();
        super::apply_defaults(&mut prefs);
        assert_eq!(prefs["font_scale"], 125);
        assert_eq!(prefs["open_after_download"], true);
        assert!(Panel::initial(false, false) == Panel::Guide);
        assert!(Panel::initial(false, true) == Panel::Closed);
        assert!(Panel::initial(true, false) == Panel::Options);
    }

    #[test]
    fn failures_lead_across_pages_without_reordering_other_rows() {
        use super::QueueStatus::*;
        let mut rows: Vec<_> = (1..=15).collect();
        super::failures_first(&mut rows, |i| match i {
            4 | 8 | 14 => Failed,
            5 => Skipped,
            9 => Paused,
            _ => Saved,
        });
        assert_eq!(rows, [4, 8, 14, 1, 2, 3, 5, 6, 7, 9, 10, 11, 12, 13, 15]);
    }

    #[test]
    fn progress_keeps_a_fixed_height_and_leaves_room_for_the_footer() {
        let context = egui::Context::default();
        let themes: Value = serde_json::from_str(THEMES).unwrap();
        for height in [500.0, 700.0, 950.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(730.0, height),
                )),
                ..Default::default()
            };
            let _ = context.run_ui(input, |ui| {
                let row = draw_download_progress(
                    ui,
                    0.4,
                    "Downloading…",
                    "2.0 MB / 6.0 MB · ETA 00:08",
                    "1.2 MB/s",
                    &themes["palettes"]["green"],
                );
                let footer = ui.label("v4.7.6");
                assert_eq!(row.height(), 43.0);
                assert!(footer.rect.top() >= row.bottom());
                assert!(footer.rect.top() - row.bottom() < 12.0);
                assert!(footer.rect.bottom() < height);
            });
        }
    }

    #[test]
    fn opening_a_panel_replaces_the_other_one() {
        let mut panel = Panel::Closed;
        panel.toggle(Panel::Options);
        assert!(panel == Panel::Options);
        panel.toggle(Panel::Terminal);
        assert!(panel == Panel::Terminal);
        panel.toggle(Panel::Terminal);
        assert!(panel == Panel::Closed);
    }

    #[test]
    fn strips_traceback_lines_and_keeps_the_actionable_error() {
        assert_eq!(
            concise_diagnostic("Traceback (most recent call last):"),
            None
        );
        assert_eq!(
            concise_diagnostic("  File \"native_worker.py\", line 55"),
            None
        );
        assert_eq!(
            concise_diagnostic("[PYI-1:ERROR] Failed to execute script"),
            None
        );
        assert_eq!(
            concise_diagnostic("ytduo.split.SplitError: Split end must be after start."),
            Some("Split end must be after start.".into())
        );
    }
}
