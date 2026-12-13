use eframe::egui;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

struct UpdateJob {
    events: Receiver<Value>,
    controls: Sender<&'static str>,
}

const AUTO_UPDATE_LIMIT: u64 = 11_000_000;

#[derive(Default)]
struct Transfer {
    sample: Option<(u64, u64, std::time::Instant)>,
    bytes_per_second: f64,
    paused: bool,
    cancelling: bool,
}

impl Transfer {
    fn update(&mut self, received: u64, total: u64) {
        let now = std::time::Instant::now();
        if let Some((previous, _, time)) = self.sample {
            let seconds = now.duration_since(time).as_secs_f64();
            if received > previous && seconds > 0.0 {
                self.bytes_per_second = (received - previous) as f64 / seconds;
            }
        }
        self.sample = Some((received, total, now));
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        job: &UpdateJob,
        title: &str,
        expected: u64,
        palette: &Value,
    ) {
        let (received, total) = self
            .sample
            .map_or((0, expected), |(bytes, total, _)| (bytes, total));
        let fraction = if total == 0 {
            0.0
        } else {
            (received as f32 / total as f32).clamp(0.0, 1.0)
        };
        let label = if self.cancelling {
            "Cancelling…".to_owned()
        } else if self.paused {
            "Paused".to_owned()
        } else if total > 0 && received >= total {
            "Verifying update…".to_owned()
        } else {
            format!("{title}… {:.1} MB/s", self.bytes_per_second / 1_000_000.0)
        };
        let (bar, _) = ui.allocate_exact_size(egui::vec2(265.0, 24.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(bar, 6, super::color(palette, "track"));
        let fill =
            egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * fraction, bar.height()));
        if fill.width() > 0.0 {
            painter.rect_filled(fill, 6, super::color(palette, "accent"));
        }
        let paint_label = |painter: egui::Painter, ink| {
            painter.text(
                bar.center(),
                egui::Align2::CENTER_CENTER,
                &label,
                egui::FontId::proportional(12.0),
                ink,
            );
        };
        paint_label(painter.clone(), super::color(palette, "text"));
        if fill.width() > 0.0 {
            paint_label(
                painter.with_clip_rect(fill),
                super::color(palette, "accent_text"),
            );
        }
        ui.label(size_label(total)).on_hover_text(format!(
            "{} of {} downloaded",
            size_label(received),
            size_label(total)
        ));
        let (icon, hint, action) = if self.paused {
            ("▶", "Resume update", "resume")
        } else {
            ("Ⅱ", "Pause update", "pause")
        };
        if super::compact_control(
            ui,
            icon,
            hint,
            24.0,
            !self.cancelling && received < total,
            palette,
        )
        .clicked()
            && job.controls.send(action).is_ok()
        {
            self.paused = !self.paused;
            self.sample = self
                .sample
                .map(|(bytes, total, _)| (bytes, total, std::time::Instant::now()));
        }
        if super::compact_control(ui, "×", "Cancel update", 24.0, !self.cancelling, palette)
            .clicked()
        {
            self.cancelling = true;
            let _ = job.controls.send("cancel");
        }
    }
}

pub struct Updater {
    state: Value,
    job: Option<UpdateJob>,
    downloader: Value,
    downloader_job: Option<UpdateJob>,
    pub updating_downloader: bool,
    pub installed: bool,
    pub installing: bool,
    transfer: Transfer,
    auto_download: bool,
}

impl Updater {
    pub fn new(ctx: &egui::Context, root: &Path) -> Self {
        let installed = std::env::current_exe().ok().is_some_and(|exe| {
            ["installed.txt", "ytduo-rust-installed.txt"]
                .iter()
                .any(|marker| exe.with_file_name(marker).is_file())
        });
        let edition = if installed { "installed" } else { "portable" };
        Self {
            state: json!({"status":"checking"}),
            job: Some(request(ctx, root, &["--rust-release", VERSION, edition])),
            downloader: Value::Null,
            downloader_job: None,
            updating_downloader: false,
            installed,
            installing: false,
            transfer: Transfer::default(),
            auto_download: true,
        }
    }

    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        if let Some(result) = poll_job(&mut self.downloader_job, &mut self.transfer) {
            let cancelled = self.transfer.cancelling || result["cancelled"] == true;
            if self.updating_downloader && (cancelled || result["status"] != "current") {
                self.auto_download = false;
            }
            if !self.updating_downloader || !cancelled {
                self.downloader = if result["error"].is_string() {
                    json!({"status":"error","error":result["error"]})
                } else {
                    result
                };
            }
            self.updating_downloader = false;
        }
        let result = poll_job(&mut self.job, &mut self.transfer)?;
        if !self.installing {
            self.state = result;
            return None;
        }
        self.installing = false;
        #[cfg(feature = "update-review")]
        if result["review_complete"] == true {
            self.state = json!({"status":"review_complete"});
            return None;
        }
        if self.transfer.cancelling || result["cancelled"] == true {
            if let Some(path) = result["path"].as_str().map(Path::new) {
                let _ = std::fs::remove_file(path);
                if let Some(folder) = path.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
            }
            return None;
        }
        if !self.installed
            && let Some(path) = result["path"].as_str()
        {
            self.state = json!({"status":"downloaded","path":path});
        }
        Some(result["path"].as_str().map(PathBuf::from).ok_or_else(|| {
            result["error"]
                .as_str()
                .unwrap_or("Could not prepare the app update.")
                .to_owned()
        }))
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, root: &Path, busy: bool, palette: &Value) {
        match self.state["status"].as_str() {
            Some("available") => {
                let size = self.state["size"].as_u64().unwrap_or_default();
                if self.installing {
                    if let Some(job) = &self.job {
                        self.transfer
                            .draw(ui, job, "Downloading update", size, palette);
                    }
                    return;
                }
                let latest = self.state["latest"].as_str().unwrap_or_default();
                let button = egui::Button::new(
                    egui::RichText::new(format!("Get Update · v{latest}"))
                        .color(super::color(palette, "accent_text")),
                )
                .fill(super::color(palette, "accent"))
                .corner_radius(6)
                .min_size(egui::vec2(0.0, 26.0));
                if ui.add_enabled(!busy && size > 0, button).clicked() {
                    let command = if self.installed {
                        "--stage-rust-setup"
                    } else {
                        "--stage-rust-portable"
                    };
                    self.job = Some(request(ui.ctx(), root, &[command, VERSION, latest]));
                    self.transfer = Transfer::default();
                    self.installing = true;
                }
                if size > 0 {
                    ui.label(size_label(size));
                }
            }
            Some("current" | "unpublished") => {
                if self.downloader.is_null() {
                    self.downloader = json!({"status":"checking"});
                    self.downloader_job = Some(request(ui.ctx(), root, &["--check-downloader"]));
                }
                self.draw_downloader(ui, root, busy, palette);
            }
            Some("downloaded") => {
                ui.label("Portable update downloaded")
                    .on_hover_text(self.state["path"].as_str().unwrap_or_default());
            }
            #[cfg(feature = "update-review")]
            Some("review_complete") => {
                ui.label("Preview complete · no installer launched");
            }
            Some("checking") => {
                ui.label("Checking for updates…");
            }
            _ => {
                ui.label("App update check unavailable");
            }
        }
    }

    fn draw_downloader(&mut self, ui: &mut egui::Ui, root: &Path, busy: bool, palette: &Value) {
        let size = self.downloader["size"].as_u64().unwrap_or_default();
        if self.updating_downloader {
            if let Some(job) = &self.downloader_job {
                self.transfer
                    .draw(ui, job, "Download Usability Update", size, palette);
            }
            return;
        }
        match self.downloader["status"].as_str() {
            Some("available") if size > 0 => {
                let latest = self.downloader["latest"].as_str().unwrap_or_default();
                let automatic = self.auto_download && size <= AUTO_UPDATE_LIMIT;
                let clicked = if automatic {
                    if busy {
                        ui.label("Usability update will start after downloads");
                    }
                    false
                } else {
                    let danger = super::color(palette, "danger");
                    let clicked = ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                egui::RichText::new("Get-Usability-Update !")
                                    .color(danger)
                                    .strong(),
                            )
                            .fill(super::color(palette, "surface_alt"))
                            .stroke(egui::Stroke::new(1.0, danger))
                            .corner_radius(6),
                        )
                        .on_hover_text(format!("yt-dlp {latest} and its YouTube helper"))
                        .clicked();
                    ui.label(size_label(size));
                    clicked
                };
                if !busy && (automatic || clicked) {
                    self.downloader_job = Some(request(
                        ui.ctx(),
                        root,
                        &["--update-downloader", latest, &size.to_string()],
                    ));
                    self.transfer = Transfer::default();
                    self.updating_downloader = true;
                }
            }
            Some("current") => {
                ui.label("Up to date").on_hover_text(format!(
                    "yt-dlp {}",
                    self.downloader["current"].as_str().unwrap_or_default()
                ));
            }
            Some("checking") => {
                ui.label("Checking usability updates…");
            }
            _ => {
                let reason = self.downloader["error"]
                    .as_str()
                    .unwrap_or("The usability updater did not return a result.");
                let danger = super::color(palette, "danger");
                ui.add_sized(
                    [210.0, 24.0],
                    egui::Label::new(egui::RichText::new(reason).color(danger)).truncate(),
                )
                .on_hover_text(reason);
                if ui
                    .add_enabled(!busy, egui::Button::new("Retry check"))
                    .on_hover_text("Check for a usability update again.")
                    .clicked()
                {
                    self.downloader = json!({"status":"checking"});
                    self.downloader_job = Some(request(ui.ctx(), root, &["--check-downloader"]));
                }
            }
        }
    }
}

fn poll_job(slot: &mut Option<UpdateJob>, transfer: &mut Transfer) -> Option<Value> {
    let job = slot.as_ref()?;
    let result = loop {
        match job.events.try_recv() {
            Ok(event) => {
                if let (Some(bytes), Some(total)) =
                    (event["progress"].as_u64(), event["total"].as_u64())
                {
                    transfer.update(bytes, total);
                    continue;
                }
                break event;
            }
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => break json!({"status":"offline"}),
        }
    };
    *slot = None;
    Some(result)
}

fn size_label(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

fn request(ctx: &egui::Context, root: &Path, args: &[&str]) -> UpdateJob {
    #[cfg(feature = "update-review")]
    if let Some(case) =
        std::env::args().find_map(|arg| arg.strip_prefix("--review-updates=").map(str::to_owned))
    {
        return review_request(ctx, &case, args[0]);
    }
    let mut command = super::worker_command(root);
    let staging = matches!(
        args.first().copied(),
        Some("--stage-rust-setup" | "--stage-rust-portable" | "--update-downloader")
    );
    command
        .args(args)
        .stdin(if staging {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let ctx = ctx.clone();
    let (send, receive) = mpsc::channel();
    let (controls, commands) = mpsc::channel::<&'static str>();
    thread::spawn(move || {
        let mut result = json!({"status":"offline"});
        if let Ok(mut child) = command.spawn() {
            if let Some(mut input) = child.stdin.take() {
                thread::spawn(move || {
                    for action in commands {
                        if writeln!(input, "{action}").is_err() || action == "cancel" {
                            break;
                        }
                    }
                });
            }
            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(event) = serde_json::from_str::<Value>(&line) {
                        if event["progress"].is_u64() {
                            if send.send(event).is_err() {
                                break;
                            }
                            ctx.request_repaint();
                        } else {
                            result = event;
                        }
                    }
                }
            }
            if !child.wait().is_ok_and(|status| status.success()) {
                result = json!({"status":"offline"});
            }
        }
        let _ = send.send(result);
        ctx.request_repaint();
    });
    UpdateJob {
        events: receive,
        controls,
    }
}

pub fn launch_verified_setup(path: &Path) -> std::io::Result<()> {
    Command::new(path)
        .args(["/VERYSILENT", "/SP-", "/NORESTART"])
        .spawn()?;
    Ok(())
}

#[cfg(feature = "update-review")]
fn review_request(ctx: &egui::Context, case: &str, action: &str) -> UpdateJob {
    let (send, events) = mpsc::channel();
    let (controls, commands) = mpsc::channel();
    let ctx = ctx.clone();
    let (case, action) = (case.to_owned(), action.to_owned());
    thread::spawn(move || {
        let emit = |value| {
            let open = send.send(value).is_ok();
            ctx.request_repaint();
            open
        };
        let size = match case.as_str() {
            "app" => 61_000_000,
            "large" => 13_500_000,
            _ => 3_250_000,
        };
        match action.as_str() {
            "--rust-release" => {
                let state = if case == "app" {
                    json!({"status":"available","latest":"4.8.4","size":size})
                } else {
                    json!({"status":"current"})
                };
                emit(state);
            }
            "--check-downloader" => {
                emit(
                    json!({"status":"available","current":"2026.08.19","latest":"2026.12.12","size":size}),
                );
            }
            _ => {
                let mut paused = false;
                let mut progress = 0;
                while progress < 50 {
                    match commands.recv_timeout(std::time::Duration::from_millis(180)) {
                        Ok("cancel") => {
                            emit(json!({"cancelled":true}));
                            return;
                        }
                        Ok("pause") => paused = true,
                        Ok("resume") => paused = false,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        _ => {}
                    }
                    if !paused {
                        progress += 1;
                        if !emit(json!({"progress":size*progress/50,"total":size})) {
                            return;
                        }
                    }
                }
                if case == "app" {
                    emit(json!({"review_complete":true}));
                } else {
                    emit(json!({"status":"current","current":"2026.12.12"}));
                }
            }
        }
    });
    UpdateJob { events, controls }
}
