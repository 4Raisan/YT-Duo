use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let target = env::var("TARGET").expect("Cargo target");
    if !target.ends_with("windows-msvc") {
        return;
    }
    let icon = PathBuf::from("../src/ytduo/assets/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let script = out.join("ytduo-icon.rc");
    let resource = out.join("ytduo-icon.res");
    let icon = env::current_dir()
        .expect("Cargo manifest directory")
        .join(icon);
    fs::write(
        &script,
        format!(
            "1 ICON \"{}\"\n",
            icon.display().to_string().replace('\\', "/")
        ),
    )
    .expect("write Windows icon resource script");

    let compiler = find_msvc_tools::find_windows_sdk(env::consts::ARCH)
        .and_then(|sdk| {
            sdk.path()
                .map(|path| path.join("rc.exe"))
                .find(|path| path.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg(&script)
        .status()
        .expect("run the Windows SDK Resource Compiler");
    assert!(status.success(), "could not embed the YT-Duo icon");
    println!(
        "cargo:rustc-link-arg-bin=ytduo-desktop={}",
        resource.display()
    );
}
