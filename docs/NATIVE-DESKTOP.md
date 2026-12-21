# YT-Duo Rust desktop port

The visual baseline is the published 4.7.6 desktop and the checked-in palettes, icon, and screenshot. The Rust window uses egui with the OpenGL backend and Windows dialogs. A separate Python worker handles link scans, release checks, and downloads. The native build uses a separate preferences file so it can run beside the stable portable.

## YT access and queue recovery in 4.8.7

Previews and downloads start with public access. Under **Options → YT access**, choose an existing browser profile to allow automatic recovery on restricted YouTube links. **Open YouTube** opens the selected profile for sign-in. Verify playback there and use **Retry failed**. Choose **Public only** to turn off account use. The app stores the profile identifier and passes it to yt-dlp when needed. It never asks for a password or a cookie export. Browser protection can prevent session access. Keep those protections enabled. Private videos require an invitation and age-restricted videos may require a verified adult account. [yt-dlp warns of account suspension risk](https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies).

Quality is a ceiling. For a restricted full video, the worker checks the selected profile if public quality is below the ceiling. When the profile check fails, a playable public stream can still be saved. The terminal shows the measured resolution and any shortfall. After a batch the queue shows failures first, preserving order within each group. Hover a failed row for details. Copy turns green for five seconds.

On a fresh launch, **Quick guide** introduces Download, Queue, Terminal and YT access. **Got it** closes it. The header button reopens it for 14 days after first launch, then disappears. Opening Quick guide, Options or Terminal closes the other panels. Existing preferences and recovered queues skip the welcome panel. **Always on top** and **Open folder after downloads** start off, **Interface size** starts at 100%, and **Skip already downloaded items** starts on.

Profile changes save immediately. In-place updates reuse the same settings folder. **Remember across versions** starts checked and shares just the browser and profile identifier when you choose a profile. A fresh Windows user starts with public access. An explicit folder-specific choice, including **Public only**, takes priority. Unchecking sharing keeps the current local selection and clears the shared default. Missing profiles fall back to public access.

The **YT access** dropdown beside the tagline changes the same profile as Options. It identifies the selected browser profile, not the signed-in YouTube account. Use Options to refresh the list, open YouTube or change whether the choice is remembered. Changes apply to new downloads and retries.

For public YouTube video downloads, the first HTTPS request uses the selected format from the current metadata check. Retries refresh the stream link. Signed-in sessions and live videos keep their separate extraction step.

## Build and run on Windows

`scripts/build_native_desktop.ps1` builds the Rust executable and packages the headless Python worker, yt-dlp, FFmpeg, FFprobe, and Deno. Run `build/rust-desktop-next/YT-Duo.exe` and keep the worker directory beside it. A source checkout can also run the Cargo executable with a local Python installation. Existing pinned media build prerequisites still apply.

## Finish the port before replacing the stable portable

| Check | Acceptance |
| --- | --- |
| Appearance | Compare 4.7.6 and Rust screenshots at 100% and 125% Windows scaling. Match the main window, expanded Options, all eight themes, download progress, failure states, and queue. |
| Interaction | Verify keyboard focus, window movement, clipboard handling, browsing, and media selection. Preserve the visible bottom rows while switching Options on and off. |
| Downloads | Verify one and multiple downloads, queue changes, duplicate decisions, combined transfer size, split clips, pause, resume, stop, and completed files with the same engine. |
| Release | Compare startup, first and repeated Options opens, and idle memory with equivalent settings. Keep the stable 4.7.6 EXEs available until the new version has passed those checks. |

The Rust port uses the same download engine. Rust and Tk use separate update assets. The Rust worker can scan one link and reports supported video heights for each format mode and whether audio is available. The native build ships as a single portable EXE, a portable ZIP, and Windows Setup.

## Local comparison

One launch of each packaged build on the same Windows PC detected the Rust window at 1.26 seconds and the 4.7.6 window at 5.48 seconds. The UI process working set at detection was 107 MiB for Rust and 81.9 MiB for Tk. These were first-window observations, not repeated or feature-equivalent benchmarks. The Tk portable launcher is a separate process.

The packaged worker completed the IPC smoke test with its control pipe open. The shared engine passed 21 media conversion, duplicate, queue naming, and storage checks. The Rust package opened and toggled Options successfully. Live downloading from the Rust window and screenshot parity across all DPI settings and themes remain to be verified.

The feedback build is staged under `build/rust-desktop-feedback`. The window fits its content, the queue is paginated, and Terminal is the only scrolling region. The top strip uses native Windows caption hit testing for dragging.

The reference-polish pass shows scan state in the link bar and available formats on the quality chips. The split controls use editable hour, minute, and second segments. Wheel and arrow steps carry between segments. To follows From when To is zero or earlier and preserves a later To time.

The polished build is staged under uild/rust-desktop-polished. Options and Terminal are mutually exclusive. The scan spinner occupies the link indicator slot while metadata is pending, and reversed or equal split times are blocked before launching the worker.

## Windows release editions

`scripts/package_native_release.ps1 -OutputName rust-desktop-final` stages the YT-Duo portable EXE and ZIP, per-user Setup EXE, and SHA-256 checksums under `build/rust-release`.

From 4.8.0, Windows Setup uses the original YT-Duo installation identity and settings directory. Setup can copy preferences from the standard-location Rust preview and remove its separate entry. The old preview folder can retain user data. Users on 4.7.x should run Setup manually for the move to 4.8.0.

The app checks GitHub on startup. Portable offers the newest matching ZIP. Installed copies show Setup download progress, verify the published size and SHA-256 digest, and let Setup restart the app after installation.

The download progress row has a fixed layout height and window auto-sizing is bounded by monitor height. Starting the download process and writing worker controls happen off the UI thread. The portable EXE extracts its bundled worker into a per-user runtime cache and keeps portable preferences beside the downloaded EXE. If using the ZIP, extract the entire folder to keep the worker alongside the app.

## Resume after closing or a crash

YT-Duo saves unfinished queue rows in order as you add or change them. When you reopen the same installed profile or portable folder, the Queue section opens with unfinished items marked **Paused**. Select **Resume queue** to continue in order, or **Resume** on an individual row. Each row keeps its original download settings and destination. Completed and skipped items leave the saved queue, and failed items remain available to retry.

The worker reuses compatible partial streams and restarts any interrupted final processing. For split downloads it can reuse completed byte ranges from the local recycle cache, subject to the existing age and size limits. A changed format, a server that cannot resume a transfer, or a missing local checkpoint can require downloading that stream again.

Queue recovery starts with items added in 4.8.6. For interrupted downloads from earlier builds, add the original link again with the same settings so the worker can find compatible partial files.
