use eframe::egui;
use serde_json::{Value, json};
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
}

impl Updater {
    pub fn new(ctx: &egui::Context, root: &Path) -> Self {
        let installed = std::env::current_exe()
            .ok()
            .is_some_and(|exe| exe.with_file_name("ytduo-rust-installed.txt").is_file());
        let edition = if installed { "installed" } else { "portable" };
        Self {
            state: json!({"status":"checking"}),
            job: Some(request(ctx, root, &["--rust-release", VERSION, edition])),
            installed,
            installing: false,
        }
    }

    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let job = self.job.as_ref()?;
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => json!({"status":"offline"}),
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
                    self.installing = true;
                } else if let Some(url) = self.state["url"].as_str().filter(|value| {
                    value.starts_with("https://github.com/4Raisan/YT-Duo/releases/download/")
                }) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
        } else {
            ui.label(if self.installing {
                "Preparing update…"
            } else {
                match status {
                    "checking" => "Checking for updates…",
                    "current" => "Up to date",
                    "unpublished" => "Rust release unpublished",
                    _ => "Update check unavailable",
                }
            });
        }
    }
}

fn request(ctx: &egui::Context, root: &Path, args: &[&str]) -> Receiver<Value> {
    let mut command = super::worker_command(root);
    command.args(args).stdin(Stdio::null());
    let ctx = ctx.clone();
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let output = command
            .output()
            .ok()
            .filter(|result| result.status.success())
            .and_then(|result| serde_json::from_slice(&result.stdout).ok())
            .unwrap_or(json!({"status":"offline"}));
        let _ = send.send(output);
        ctx.request_repaint();
    });
    receive
}

pub fn launch_verified_setup(path: &Path) -> std::io::Result<()> {
    Command::new(path).args(["/SILENT", "/NORESTART"]).spawn()?;
    Ok(())
}
