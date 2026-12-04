# YT-Duo Rust desktop port

The visual baseline is the published 4.7.6 desktop and the checked-in palettes, icon, and screenshot. The Rust window uses egui with the OpenGL backend and Windows dialogs. A separate Python worker handles link scans, release checks, and downloads. The native build uses a separate preferences file so it can run beside the stable portable.

## Build and run on Windows

`scripts/build_native_desktop.ps1` builds the Rust executable and packages the headless Python worker, yt-dlp, FFmpeg, FFprobe, and Deno. Run `build/rust-desktop-next/YT-Duo-Rust.exe` and keep the worker directory beside it. A source checkout can also run the Cargo executable with a local Python installation. Existing pinned media build prerequisites still apply.

## Finish the port before replacing the stable portable

| Check | Acceptance |
| --- | --- |
| Appearance | Compare 4.7.6 and Rust screenshots at 100% and 125% Windows scaling. Match the main window, expanded Options, all eight themes, download progress, failure states, and queue. |
| Interaction | Verify keyboard focus, window movement, clipboard handling, browsing, and media selection. Preserve the visible bottom rows while switching Options on and off. |
| Downloads | Verify one and multiple downloads, queue changes, duplicate decisions, combined transfer size, split clips, pause, resume, stop, and completed files with the same engine. |
| Release | Compare startup, first and repeated Options opens, and idle memory with equivalent settings. Keep the stable 4.7.6 EXEs available until the new version has passed those checks. |

The Rust port uses the same download engine. Rust and Tk use separate update assets. The Rust worker can scan one link and reports supported video heights for each format mode and whether audio is available. The native build is a folder portable and does not replace the published installer.

## Local comparison

One launch of each packaged build on the same Windows PC detected the Rust window at 1.26 seconds and the 4.7.6 window at 5.48 seconds. The UI process working set at detection was 107 MiB for Rust and 81.9 MiB for Tk. These were first-window observations, not repeated or feature-equivalent benchmarks. The Tk portable launcher is a separate process.

The packaged worker completed the IPC smoke test with its control pipe open. The shared engine passed 21 media conversion, duplicate, queue naming, and storage checks. The Rust package opened and toggled Options successfully. Live downloading from the Rust window and screenshot parity across all DPI settings and themes remain to be verified.

The feedback build is staged under `build/rust-desktop-feedback`. The window fits its content, the queue is paginated, and Terminal is the only scrolling region. The top strip uses native Windows caption hit testing for dragging.

The reference-polish pass shows scan state in the link bar and available formats on the quality chips. The split controls use editable hour, minute, and second segments. Wheel and arrow steps carry between segments. To follows From when To is zero or earlier and preserves a later To time.

The polished build is staged under uild/rust-desktop-polished. Options and Terminal are mutually exclusive. The scan spinner occupies the link indicator slot while metadata is pending, and reversed or equal split times are blocked before launching the worker.

## Windows release editions

`scripts/package_native_release.ps1 -OutputName rust-desktop-final` stages a Rust portable ZIP, a per-user Setup EXE, and SHA-256 checksums under `build/rust-release`. The package names distinguish this edition from the published Tk packages.

The app checks GitHub when it starts. Portable offers the newest matching Rust ZIP. An installed app shows Setup download progress in the footer, verifies the GitHub asset size and SHA-256 digest, then closes and lets Setup restart it after installation. A release containing only Tk assets produces **Rust release unpublished**. Rust releases are distributed separately from Tk 4.7.6. The GitHub Latest badge stays with the Tk release so existing Tk installations continue to see a compatible update. The Rust edition discovers matching assets independently.

The download progress row has a fixed layout height and window auto-sizing is bounded by monitor height. Starting the download process and writing worker controls happen off the UI thread. Extract the entire portable ZIP to a folder before launching so the worker remains alongside the EXE.
