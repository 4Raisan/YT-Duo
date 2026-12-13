"""JSON-lines worker for the native frontend. The Tk UI is never imported."""
import json
import sys
import subprocess
import zipfile
import threading
from urllib.parse import urlencode, urlsplit
from urllib.request import urlopen

from ytduo import downloader_updates

if len(sys.argv) == 3 and sys.argv[1] == "--validate-downloader":
    downloader_updates.validate(sys.argv[2])
    raise SystemExit(0)

downloader_updates.activate()

from ytduo import engine, selector
from ytduo.config import Settings, read_user_config
from ytduo.gui_worker import EventBridge


def bootstrap():
    settings = Settings()
    saved = read_user_config(settings)
    print(json.dumps({"output_dir": settings.output_dir, **saved}), flush=True)


def preview():
    request = json.loads(sys.stdin.readline())
    settings = Settings(
        socket_timeout=5, download_attempts=0,
        cookies_from_browser=request.get("browser"))
    url = request["url"]
    try:
        if not engine.is_host_supported(url):
            result = {"status": "invalid", "message": "Unsupported link"}
        else:
            info = engine.probe(url, settings, quick=True)
            formats = info.get("formats") or []
            heights = {mode: sorted(selector.available_heights(formats, mode), reverse=True)
                       for mode in ("best", "efficient", "compat")}
            try:
                selector.pick_music(formats, "best")
                audio = True
            except selector.NoSuitableFormat:
                audio = False
            result = {"status": "ready", "heights": heights, "audio": audio, "title": info.get("title")}
    except Exception as error:
        failure = engine.failure_info(error)
        category = failure["category"]
        invalid = category == "unavailable" or any(
            text in str(error).lower() for text in ("incomplete youtube id", "invalid url"))
        result = {"status": "invalid" if invalid else "unverified", "message": failure["reason"]}
    print(json.dumps(result), flush=True)


def queue_title():
    request = json.loads(sys.stdin.readline())
    url = request["url"]
    title = None
    try:
        if urlsplit(url).hostname in {"youtube.com", "www.youtube.com", "m.youtube.com",
                                      "music.youtube.com", "youtu.be"}:
            query = urlencode({"url": url, "format": "json"})
            with urlopen("https://www.youtube.com/oembed?" + query, timeout=4) as response:
                title = json.load(response).get("title")
    except (OSError, ValueError):
        pass
    print(json.dumps({"title": title}), flush=True)


def main():
    if sys.argv[1:] == ["--check-downloader"]:
        try:
            result = downloader_updates.check()
        except (OSError, ValueError, KeyError, StopIteration, TypeError, zipfile.BadZipFile,
                subprocess.TimeoutExpired) as error:
            result = {"status": "error", "error": str(error)}
        print(json.dumps(result), flush=True)
        return

    if sys.argv[1:] == ["--queue-title"]:
        queue_title()
        return
    if len(sys.argv) == 4 and sys.argv[1] == "--rust-release":
        from ytduo.native_updates import check_release
        print(json.dumps(check_release(sys.argv[2], sys.argv[3])), flush=True)
        return
    if len(sys.argv) == 4 and sys.argv[1] in (
        "--stage-rust-setup", "--stage-rust-portable", "--update-downloader"
    ):
        from ytduo.native_updates import UpdateCancelled, stage_setup

        condition = threading.Condition()
        action = "resume"

        def controls():
            nonlocal action
            with open(sys.stdin.fileno(), "rb", buffering=0, closefd=False) as stream:
                for line in stream:
                    command = line.strip()
                    if command not in (b"pause", b"resume", b"cancel"):
                        continue
                    with condition:
                        action = command.decode("ascii")
                        condition.notify_all()
                    if command == b"cancel":
                        return

        def checkpoint():
            with condition:
                condition.wait_for(lambda: action != "pause")
                if action == "cancel":
                    raise UpdateCancelled()

        def report(received, total):
            print(json.dumps({"progress": received, "total": total}), flush=True)

        threading.Thread(target=controls, daemon=True).start()
        try:
            if sys.argv[1] == "--update-downloader":
                result = downloader_updates.install(sys.argv[2], int(sys.argv[3]),
                                                    progress=report, checkpoint=checkpoint)
            else:
                edition = "portable" if sys.argv[1] == "--stage-rust-portable" else "installed"
                result = {"path": stage_setup(sys.argv[2], sys.argv[3], progress=report,
                                              checkpoint=checkpoint, edition=edition)}
        except UpdateCancelled:
            result = {"cancelled": True}
        except (OSError, ValueError, TypeError, KeyError, AttributeError,
                StopIteration, zipfile.BadZipFile, subprocess.TimeoutExpired) as error:
            result = {"error": str(error)}
        print(json.dumps(result), flush=True)
        return
    if sys.argv[1:] == ["--preview"]:
        preview()
        return
    if sys.argv[1:] == ["--settings"]:
        bootstrap()
        return
    stream = open(sys.stdin.fileno(), "rb", buffering=0, closefd=False)
    def emit(event, data):
        print(json.dumps({"event": event, "data": data}, default=str), flush=True)

    def queue_entries(message, defaults):
        if "items" not in message:
            return message["urls"]
        return [(item["url"], defaults.replace(**item["settings"]))
                for item in message["items"]]

    try:
        request = json.loads(stream.readline())
        settings = Settings(**request["settings"])
        urls = queue_entries(request, settings)
    except (ValueError, TypeError, KeyError) as error:
        emit("worker_error", {"reason": engine.classify_error(error)})
        return

    bridge = EventBridge()
    confirmation = threading.Condition()
    answers = []
    pending = []
    pending_lock = threading.Lock()

    def take_more():
        with pending_lock:
            links = list(pending)
            pending.clear()
        return links

    def confirm(url):
        with confirmation:
            emit("confirm_redownload", {"url": url})
            confirmation.wait_for(lambda: answers or bridge.cancelled, timeout=5)
            return bool(answers and answers.pop(0))

    def controls():
        try:
            for line in stream:
                command = json.loads(line)
                action = command["action"]
                if action == "pause":
                    bridge.request_pause()
                elif action == "resume":
                    bridge.request_resume()
                elif action == "add":
                    items = queue_entries(command, settings)
                    with pending_lock:
                        pending.extend(items)
                elif action == "confirm":
                    with confirmation:
                        answers.append(command["approved"])
                        confirmation.notify_all()
                elif action == "stop":
                    return
        finally:
            bridge.request_cancel()
            with confirmation:
                confirmation.notify_all()

    threading.Thread(target=controls, daemon=True).start()
    try:
        engine.run_batch(urls, settings, emit=emit, should_stop=bridge.checkpoint,
                         take_more=take_more, confirm_redownload=confirm)
    except Exception as error:
        emit("worker_error", {"reason": engine.classify_error(error)})


if __name__ == "__main__":
    main()
