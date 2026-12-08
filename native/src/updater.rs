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

pub struct Updater {
    state: Value,
    job: Option<UpdateJob>,
    installed: bool,
    pub installing: bool,
    progress: Option<(u64, u64)>,
    paused: bool,
    cancelling: bool,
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
            installed,
            installing: false,
            progress: None,
            paused: false,
            cancelling: false,
        }
    }

    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let job = self.job.as_ref()?;
        let result = loop {
            match job.events.try_recv() {
                Ok(event) => {
                    if let (Some(bytes), Some(total)) =
                        (event["progress"].as_u64(), event["total"].as_u64())
                        && total > 0
                    {
                        self.progress = Some((bytes, total));
                        continue;
                    }
                    break event;
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => break json!({"status":"offline"}),
            }
        };
        self.job = None;
        if !self.installing {
            self.state = result;
            return None;
        }
        self.installing = false;
        self.paused = false;
        if std::mem::take(&mut self.cancelling) || result["cancelled"] == true {
            if let Some(path) = result["path"].as_str().map(Path::new) {
                let _ = std::fs::remove_file(path);
                if let Some(folder) = path.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
            }
            return None;
        }
        Some(result["path"].as_str().map(PathBuf::from).ok_or_else(|| {
            result["error"]
                .as_str()
                .unwrap_or("Could not prepare the installer.")
                .to_owned()
        }))
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, root: &Path, busy: bool, palette: &Value) {
        let status = self.state["status"].as_str().unwrap_or("offline");
        let expected = self.state["size"].as_u64().filter(|size| *size > 0);
        let accent = super::color(palette, "accent");
        let accent_text = super::color(palette, "accent_text");
        if status == "available" && !self.installing {
            let latest = self.state["latest"].as_str().unwrap_or_default();
            let label = expected.map_or_else(
                || format!("Update v{latest} · size unavailable"),
                |size| format!("Get Update · v{latest} · {}", size_label(size)),
            );
            let button = ui.add_enabled(
                !busy && expected.is_some(),
                egui::Button::new(egui::RichText::new(label).color(accent_text))
                    .fill(accent)
                    .stroke(egui::Stroke::new(1.0, accent))
                    .corner_radius(6)
                    .min_size(egui::vec2(0.0, 26.0)),
            );
            if button.clicked() {
                if self.installed {
                    self.job = Some(request(
                        ui.ctx(),
                        root,
                        &["--stage-rust-setup", VERSION, latest],
                    ));
                    self.progress = None;
                    self.installing = true;
                } else if let Some(url) = self.state["url"].as_str().filter(|value| {
                    value.starts_with("https://github.com/4Raisan/YT-Duo/releases/download/")
                }) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        } else if self.installing {
            let (received, total) = self.progress.unwrap_or((0, expected.unwrap_or(1)));
            let fraction = (received as f32 / total as f32).clamp(0.0, 1.0);
            let label = if self.cancelling {
                "Cancelling…".to_owned()
            } else if self.paused {
                format!("Paused · {:.0}% · {}", fraction * 100.0, size_label(total))
            } else if received >= total {
                "Verifying update…".to_owned()
            } else {
                format!(
                    "{:.0}% · {} / {}",
                    fraction * 100.0,
                    size_label(received),
                    size_label(total)
                )
            };
            let (bar, _) = ui.allocate_exact_size(egui::vec2(205.0, 24.0), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(bar, 6, super::color(palette, "track"));
            let fill = egui::Rect::from_min_size(
                bar.min,
                egui::vec2(bar.width() * fraction, bar.height()),
            );
            if fill.width() > 0.0 {
                painter.rect_filled(fill, 6, accent);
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
                paint_label(painter.with_clip_rect(fill), accent_text);
            }
            if let Some(job) = &self.job {
                let (icon, label, action) = if self.paused {
                    ("▶", "Resume update", "resume")
                } else {
                    ("Ⅱ", "Pause update", "pause")
                };
                if super::compact_control(
                    ui,
                    icon,
                    label,
                    24.0,
                    !self.cancelling && received < total,
                    palette,
                )
                .clicked()
                    && job.controls.send(action).is_ok()
                {
                    self.paused = !self.paused;
                }
                if super::compact_control(ui, "×", "Cancel update", 24.0, !self.cancelling, palette)
                    .clicked()
                {
                    self.cancelling = true;
                    let _ = job.controls.send("cancel");
                }
            }
        } else {
            ui.label(match status {
                "checking" => "Checking for updates…",
                "current" => "Up to date",
                "unpublished" => "Rust release unpublished",
                _ => "Update check unavailable",
            });
        }
    }
}

fn size_label(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

fn request(ctx: &egui::Context, root: &Path, args: &[&str]) -> UpdateJob {
    let mut command = super::worker_command(root);
    let staging = args.first() == Some(&"--stage-rust-setup");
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
