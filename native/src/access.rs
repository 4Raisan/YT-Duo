use eframe::egui;
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf, process::Command};

pub struct Profile {
    source: String,
    label: String,
    folder: String,
    executable: &'static str,
}

pub fn discover() -> Vec<Profile> {
    let mut profiles = Vec::new();
    for (browser, root, data, exe) in [
        (
            "Firefox",
            "APPDATA",
            r"Mozilla\Firefox\Profiles",
            r"Mozilla Firefox\firefox.exe",
        ),
        (
            "Brave",
            "LOCALAPPDATA",
            r"BraveSoftware\Brave-Browser\User Data",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ),
        (
            "Chrome",
            "LOCALAPPDATA",
            r"Google\Chrome\User Data",
            r"Google\Chrome\Application\chrome.exe",
        ),
        (
            "Edge",
            "LOCALAPPDATA",
            r"Microsoft\Edge\User Data",
            r"Microsoft\Edge\Application\msedge.exe",
        ),
    ] {
        let Some(base) = env::var_os(root) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(PathBuf::from(base).join(data)) else {
            continue;
        };
        for entry in entries.flatten() {
            let folder = entry.file_name().to_string_lossy().into_owned();
            let firefox = browser == "Firefox";
            if !entry.path().is_dir()
                || if firefox {
                    !entry.path().join("prefs.js").is_file()
                } else {
                    folder != "Default" && !folder.starts_with("Profile ")
                }
            {
                continue;
            }
            profiles.push(Profile {
                source: format!("{}:{folder}", browser.to_lowercase()),
                label: format!("{browser} · {folder}"),
                folder,
                executable: exe,
            });
        }
    }
    profiles.sort_by_key(|p| (!p.source.starts_with("firefox:"), p.label.clone()));
    profiles
}

fn selected<'a>(prefs: &Value, profiles: &'a [Profile]) -> Option<&'a Profile> {
    profiles
        .iter()
        .find(|p| prefs["youtube_profile"] == p.source)
}

// Queue snapshots can predate the current access choice. Resolve it only at dispatch.
pub fn apply(settings: &mut Value, url: &str, prefs: &Value, profiles: &[Profile]) {
    settings["cookies_from_browser"] = Value::Null;
    settings["cookie_fallback"] = json!([]);
    let Ok(link) = url::Url::parse(url) else {
        return;
    };
    if link.scheme() == "https"
        && matches!(
            link.host_str(),
            Some(
                "www.youtube.com"
                    | "youtube.com"
                    | "m.youtube.com"
                    | "music.youtube.com"
                    | "youtu.be"
            )
        )
        && let Some(profile) = selected(prefs, profiles)
    {
        settings["cookie_fallback"] = json!([profile.source]);
    }
}

fn open(profile: &Profile) -> bool {
    let Some(path) = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|base| PathBuf::from(base).join(profile.executable))
        .find(|path| path.is_file())
    else {
        return false;
    };
    let mut cmd = Command::new(path);
    if profile.source.starts_with("firefox:") {
        let Some(base) = env::var_os("APPDATA") else {
            return false;
        };
        cmd.arg("-profile").arg(
            PathBuf::from(base)
                .join(r"Mozilla\Firefox\Profiles")
                .join(&profile.folder),
        );
    } else {
        cmd.arg(format!("--profile-directory={}", profile.folder));
    }
    cmd.arg("https://www.youtube.com/").spawn().is_ok()
}

fn shared_path() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("YT-Duo/youtube-profile.json"))
}

// A local selection (including explicit Public only) always wins over a shared default.
pub fn restore(prefs: &mut Value) {
    let shared = shared_path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|data| serde_json::from_slice::<Option<String>>(&data).ok())
        .flatten();
    restore_choice(prefs, shared);
}

fn restore_choice(prefs: &mut Value, shared: Option<String>) {
    if (prefs["share_youtube_profile"] == true && prefs["youtube_profile"].is_string())
        || (shared.is_some() && remember_profile(prefs) && prefs.get("youtube_profile").is_none())
    {
        prefs["share_youtube_profile"] = json!(shared.is_some());
        prefs["youtube_profile"] = json!(shared);
    }
}

fn save_shared(choice: &Value) -> std::io::Result<()> {
    let path =
        shared_path().ok_or_else(|| std::io::Error::other("Local application data unavailable"))?;
    fs::create_dir_all(path.parent().unwrap())?;
    let stage = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&stage, serde_json::to_vec(choice)?)?;
    fs::rename(stage, path)
}

fn remember_profile(prefs: &Value) -> bool {
    prefs["share_youtube_profile"].as_bool().unwrap_or(true)
}

fn picker(ui: &mut egui::Ui, prefs: &mut Value, profiles: &[Profile], header: bool) {
    let label = selected(prefs, profiles).map_or("Public only", |p| &p.label);
    let hint = if prefs["youtube_profile"].is_string() && selected(prefs, profiles).is_none() {
        "Saved profile unavailable. Using public access. Refresh profiles in Options.".to_owned()
    } else {
        format!("YT access: {label}. Change the profile used for restricted videos.")
    };
    let width = if header { 155. } else { 140. };
    let surface = ui.visuals().widgets.inactive.bg_fill;
    let ink = ui.visuals().text_color();
    let outline = surface.lerp_to_gamma(ink, 0.34);
    let button = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(9., 1.);
            ui.spacing_mut().interact_size.y = 22.;
            ui.add(
                egui::Button::new(egui::RichText::new(label).strong())
                    .truncate()
                    .min_size(egui::vec2(width, 22.))
                    .fill(surface)
                    .stroke(egui::Stroke::new(1., outline))
                    .corner_radius(8)
                    .right_text("   "),
            )
            .on_hover_text(hint)
        })
        .inner;
    let popup = egui::Popup::menu(&button);
    super::paint_triangle(
        ui,
        egui::pos2(button.rect.right() - 12., button.rect.center().y),
        if popup.is_open() {
            super::Triangle::Up
        } else {
            super::Triangle::Down
        },
        ink,
    );
    let tint = surface.lerp_to_gamma(ui.visuals().selection.bg_fill, 0.09);
    let frame = egui::Frame::popup(ui.style())
        .fill(tint.gamma_multiply(0.965))
        .corner_radius(13)
        .inner_margin(10)
        .stroke(egui::Stroke::new(1., outline))
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 1,
            color: egui::Color32::from_black_alpha(95),
        });
    popup.frame(frame).width(258.).show(|ui| {
        ui.set_width(238.);
        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
            ui.label(egui::RichText::new("YT access").strong().size(15.));
            ui.add(
                egui::Label::new(
                    "Public access first. Using a profile\nmay risk account suspension.",
                )
                .wrap(),
            );
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(160.)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if ui
                        .selectable_value(&mut prefs["youtube_profile"], Value::Null, "Public only")
                        .clicked()
                    {
                        ui.close();
                    }
                    for p in profiles {
                        if ui
                            .selectable_value(
                                &mut prefs["youtube_profile"],
                                json!(p.source),
                                &p.label,
                            )
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
        });
    });
}

pub fn controls(
    ui: &mut egui::Ui,
    prefs: &mut Value,
    profiles: &mut Vec<Profile>,
    header: bool,
) -> bool {
    let previous = prefs["youtube_profile"].clone();
    let was_shared = remember_profile(prefs);
    let mut shared = was_shared;
    let error_id = ui.id().with("profile-open-error");
    let save_error = egui::Id::new("profile-save-error");
    if header {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            picker(ui, prefs, profiles, true);
            ui.label("YT access");
        });
    } else {
        ui.horizontal_wrapped(|ui| {
        ui.label("YT access");
        picker(ui,prefs,profiles,false);
        if ui
            .add(egui::Button::new("Refresh").corner_radius(8))
            .clicked()
        {
            *profiles = discover();
        }
        if let Some(profile) = selected(prefs, profiles) {
            if ui
                .add(egui::Button::new("Open YouTube").corner_radius(8))
                .on_hover_text("Sign in to YouTube in this profile, then retry here.")
                .clicked()
            {
                let failed = !open(profile);
                ui.data_mut(|data| data.insert_temp(error_id, failed));
            }
        }
        ui.checkbox(&mut shared, "Remember across versions")
            .on_hover_text("Remember the browser profile you choose for future installations on this Windows account. Only the profile name is shared.");
    });
    }
    let changed = previous != prefs["youtube_profile"] || was_shared != shared;
    if changed {
        let failed = ((was_shared && previous.is_string())
            || (shared && prefs["youtube_profile"].is_string()))
            && save_shared(if shared {
                &prefs["youtube_profile"]
            } else {
                &Value::Null
            })
            .is_err();
        ui.data_mut(|data| data.insert_temp(save_error, failed));
        if failed {
            prefs["youtube_profile"] = previous;
        } else {
            prefs["share_youtube_profile"] = json!(shared);
        }
    }
    if header {
        return changed;
    }
    if ui
        .data(|data| data.get_temp::<bool>(save_error))
        .unwrap_or(false)
    {
        ui.label("Could not save the shared profile. The previous setting is still active.");
    }
    if selected(prefs, profiles).is_some() {
        ui.label("Public first. Using your account for restricted videos can lead to a suspension. Sign in only in your browser.");
        if ui
            .data(|data| data.get_temp::<bool>(error_id))
            .unwrap_or_default()
        {
            ui.label("Open YouTube manually in the selected browser profile.");
        }
    } else if prefs["youtube_profile"].is_string() {
        ui.label(
            "Saved profile unavailable. Using public access. Refresh or select another profile.",
        );
    } else {
        ui.label("For 18+ or private videos, select a browser profile that can play the video.");
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remember_defaults_on_without_selecting_an_account() {
        let mut prefs = json!({});
        restore_choice(&mut prefs, None);
        assert!(remember_profile(&prefs));
        assert!(prefs["youtube_profile"].is_null());
        prefs["share_youtube_profile"] = json!(false);
        restore_choice(&mut prefs, Some("brave:Default".into()));
        assert!(!remember_profile(&prefs));
        assert!(prefs["youtube_profile"].is_null());
        prefs["share_youtube_profile"] = json!(true);
        restore_choice(&mut prefs, None);
        assert!(remember_profile(&prefs));
        prefs["youtube_profile"] = Value::Null;
        restore_choice(&mut prefs, Some("brave:Default".into()));
        assert!(prefs["youtube_profile"].is_null());
    }
    #[test]
    fn upgrade_and_fresh_install_respect_profile_scope() {
        let mut local = json!({"youtube_profile":"brave:Default"});
        restore_choice(&mut local, Some("chrome:Default".into()));
        assert_eq!(local["youtube_profile"], "brave:Default");
        let mut fresh = json!({});
        restore_choice(&mut fresh, Some("brave:Default".into()));
        assert_eq!(fresh["youtube_profile"], "brave:Default");
        assert_eq!(fresh["share_youtube_profile"], true);
        restore_choice(&mut fresh, None);
        assert!(fresh["youtube_profile"].is_null());
        restore_choice(&mut fresh, Some("chrome:Default".into()));
        assert!(fresh["youtube_profile"].is_null());
    }
    #[test]
    fn only_selected_profile_for_youtube() {
        let profiles = [Profile {
            source: "brave:Default".into(),
            label: String::new(),
            folder: String::new(),
            executable: "",
        }];
        let mut settings =
            json!({"cookies_from_browser":"chrome","cookie_fallback":["brave","chrome"]});
        let prefs = json!({"youtube_profile":"brave:Default"});
        apply(&mut settings, "https://youtu.be/test", &prefs, &profiles);
        assert_eq!(settings["cookie_fallback"], json!(["brave:Default"]));
        assert!(settings["cookies_from_browser"].is_null());
        for link in [
            "https://youtube.com.example.org",
            "http://youtube.com",
            "https://example.org",
        ] {
            apply(&mut settings, link, &prefs, &profiles);
            assert_eq!(settings["cookie_fallback"], json!([]));
        }
        apply(&mut settings, "https://youtube.com", &json!({}), &profiles);
        assert_eq!(settings["cookie_fallback"], json!([]));
    }
}
