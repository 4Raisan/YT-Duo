use eframe::egui;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct Updater {
    state: Value,
    job: Option<Receiver<Value>>,
    installed: bool,
    pub installing: bool,
    progress: Option<f32>,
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
        }
    }

    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let job = self.job.as_ref()?;
        let result = loop {
            match job.try_recv() {
                Ok(event) => {
                    if let (Some(bytes), Some(total)) =
                        (event["progress"].as_u64(), event["total"].as_u64())
                        && total > 0
                    {
                        self.progress = Some((bytes as f32 / total as f32).clamp(0.0, 1.0));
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
        Some(result["path"].as_str().map(PathBuf::from).ok_or_else(|| {
            result["error"]
                .as_str()
                .unwrap_or("Could not prepare the installer.")
                .to_owned()
        }))
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, root: &Path, busy: bool) {
        let status = self.state["status"].as_str().unwrap_or("offline");
        if status == "available" && !self.installing {
            let latest = self.state["latest"].as_str().unwrap_or_default();
            let button =
                ui.add_enabled(!busy, egui::Button::new(format!("Get Update · v{latest}")));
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
            let label = match self.progress {
                Some(progress) if progress >= 1.0 => "Verifying update…".to_owned(),
                Some(progress) => format!("Downloading update… {:.0}%", progress * 100.0),
                None => "Connecting for update…".to_owned(),
            };
            ui.add(
                egui::ProgressBar::new(self.progress.unwrap_or_default())
                    .desired_width(170.0)
                    .desired_height(17.0)
                    .text(label),
            );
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

fn request(ctx: &egui::Context, root: &Path, args: &[&str]) -> Receiver<Value> {
    let mut command = super::worker_command(root);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let ctx = ctx.clone();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut result = json!({"status":"offline"});
        if let Ok(mut child) = command.spawn() {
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
    receive
}

pub fn launch_verified_setup(path: &Path) -> std::io::Result<()> {
    Command::new(path)
        .args(["/VERYSILENT", "/SP-", "/NORESTART"])
        .spawn()?;
    Ok(())
}
