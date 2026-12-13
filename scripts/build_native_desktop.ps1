param([string]$Cargo = "$env:USERPROFILE/.cargo/bin/cargo.exe", [switch]$WorkerOnly, [string]$OutputName = "rust-desktop")
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path -Parent $PSScriptRoot
$portable = Join-Path $root ("build/" + $OutputName)
Push-Location $root
try {
    if (!$WorkerOnly) {
        & $Cargo build --release --locked --manifest-path native/Cargo.toml
    }
    $env:PYTHONPATH = Join-Path $root "src"
    $tools = py -c "from scripts.build_release import prepare_windows_tools; import contextlib,sys; saved=sys.stdout; sys.stdout=sys.stderr; path=prepare_windows_tools(); sys.stdout=saved; print(path)"
    py -m PyInstaller --noconfirm --onedir --console --noupx --name ytduo-worker --paths src --collect-all yt_dlp_ejs --copy-metadata yt-dlp-ejs --copy-metadata yt-dlp --collect-data certifi --copy-metadata certifi --distpath "$portable/worker-stage" --workpath build/rust-worker-work --specpath build src/ytduo/native_worker.py
    $worker = Join-Path $portable "worker-stage/ytduo-worker"
    New-Item -ItemType Directory "$portable/worker" -Force | Out-Null
    Copy-Item (Join-Path $worker '*') "$portable/worker" -Recurse -Force
    New-Item -ItemType Directory "$portable/worker/_internal/tools" -Force | Out-Null
    Copy-Item (Join-Path $tools '*') "$portable/worker/_internal/tools" -Recurse -Force
    if (!$WorkerOnly) {
        Copy-Item -LiteralPath "native/target/release/ytduo-desktop.exe" -Destination "$portable/YT-Duo.exe" -Force
    }
    Copy-Item LICENSE,THIRD_PARTY_NOTICES.md $portable -Force
    $portable
} finally {
    Pop-Location
}
