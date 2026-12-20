<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/yt-duo-logo.svg">
    <img src="docs/assets/yt-duo-logo-motion.svg" width="392" alt="YT-Duo">
  </picture>
</p>
<p align="center">Download YouTube videos in the best available quality.</p>

<p align="center">
  <a href="https://github.com/4Raisan/YT-Duo/actions/workflows/checks.yml"><img src="https://github.com/4Raisan/YT-Duo/actions/workflows/checks.yml/badge.svg?branch=main" alt="YT-Duo offline checks"></a>
</p>

<p align="center">A desktop app and command-line tool for downloading <strong>videos or music</strong>, powered by yt-dlp and FFmpeg.<br><a href="https://github.com/4Raisan/YT-Duo/releases/latest">Download YT-Duo</a></p>

<p align="center">
  <img src="docs/assets/app-preview.png" width="720" alt="YT-Duo desktop showing video quality controls and a usability update being verified">
</p>

## Download

**[Windows 4.8.6](https://github.com/4Raisan/YT-Duo/releases/tag/v4.8.6) · [Legacy 4.7.6](https://github.com/4Raisan/YT-Duo/releases/tag/v4.7.6)**

| Platform | Download |
| --- | --- |
| Windows 10/11 x64 | [Portable EXE](https://github.com/4Raisan/YT-Duo/releases/download/v4.8.6/YT-Duo-4.8.6-Windows-Portable.exe) · [Portable ZIP](https://github.com/4Raisan/YT-Duo/releases/download/v4.8.6/YT-Duo-4.8.6-Portable.zip) · [Setup](https://github.com/4Raisan/YT-Duo/releases/download/v4.8.6/YT-Duo-4.8.6-Setup.exe) |
| Linux | [Launcher](https://github.com/4Raisan/YT-Duo/releases/download/v4.7.6/YT-Duo-4.7.6-Linux.sh) |
| macOS | [Launcher](https://github.com/4Raisan/YT-Duo/releases/download/v4.7.6/YT-Duo-4.7.6-macOS.command) |

**Windows:** Python, Tk, yt-dlp, YouTube JS helpers, FFmpeg, FFprobe, and Deno are included—no separate dependency installation.

**Linux/macOS and source installs:** follow the [dependency setup guide](Releases/README.md#dependencies).

For Windows 4.8.6, run the Portable EXE, extract the entire Portable ZIP, or run Setup. Users of a 4.7.x Windows build should run Setup manually once. Windows builds are unsigned. Unix downloads are Python launchers, not native app bundles; native macOS GUI execution is unverified. See the [download guide](Releases/README.md) for setup, [source ZIP](https://github.com/4Raisan/YT-Duo/releases/download/v4.7.6/YT-Duo-4.7.6-source.zip), and [checksums](https://github.com/4Raisan/YT-Duo/releases/download/v4.8.6/SHA256SUMS.txt).

Windows 4.8.6 restores unfinished downloads as **Paused** after a close or crash. Open YT-Duo and select **Resume queue** to continue. See [how queue recovery works](docs/NATIVE-DESKTOP.md#resume-after-closing-or-a-crash).

For newer downloads, see the [latest release](https://github.com/4Raisan/YT-Duo/releases/latest).

Windows checks for a YT-Duo update first. When the app is current, it checks for a usability update (yt-dlp and its YouTube helper). Updates up to 11 MB download automatically while idle. Larger updates ask before downloading. Both download bars show the speed and total size, with pause and cancel controls.

## Quick start

1. Open YT-Duo and paste a link. Wait for the quality scan.
2. Choose **Video** or **Music**, then your quality. Music supports original audio or MP3.
3. Click **Download**, or enable **Auto download** for verified pastes.

Use **Browse** to change the save folder. Current Windows source and local builds default to the YT-Duo Downloads folder inside Downloads. Music goes into the **Audio** subfolder. Working files and settings stay in a private folder. Single files use the title; queues keep numbered positions.

Also included: queues, pause/resume/stop, duplicate-download prompts, eight themes, adjustable text size, and update checks.

**Split downloads:** enable **Split** and enter From / To times to save part of a video or music track. Only the selected interval plus a short decoding overlap is fetched. See [split downloads](docs/USAGE.md#split-downloads) for supported streams and limits.

The app checks for updates on startup. A green neon **Update to latest** button appears only when a newer version is found; click it to download, verify, and restart. Finish active downloads first. Builds older than 4.6.4 need one manual upgrade. **Star on GitHub** opens the repository.

## Run from source

```sh
python -m pip install -e .
python -m ytduo --gui
```

Verify dependencies with `python -m ytduo --check-dependencies`. For command-line options: `python -m ytduo --help`.

## Learn more

[Usage and settings](docs/USAGE.md) · [Architecture and diagrams](docs/ARCHITECTURE.md) · [Development and builds](docs/DEVELOPMENT.md)

## Architecture

![YT-Duo architecture](docs/assets/architecture.svg)

## License

[MIT](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) for bundled components. [Report a problem](https://github.com/4Raisan/YT-Duo/issues).

Split controls let you adjust time segments with arrows or the mouse wheel, keep a later end time when the start changes, and reuse a link for multiple clips.
