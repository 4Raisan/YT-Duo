"""Exercise the worker request and completion protocol without network access."""
import json
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def check_interrupted_parent(command, env, root):
    import msvcrt

    state = Path(root) / ".ytduo"
    state.mkdir(exist_ok=True)
    with (state / "native-download.lock").open("a+b") as lock:
        msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        with ThreadPoolExecutor(max_workers=1) as reader:
            with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE, text=True, encoding="utf-8", env=env) as child:
                try:
                    child.stdin.write(json.dumps({"urls": [], "settings": {"root": root}}) + "\n")
                    child.stdin.flush()
                    event = json.loads(reader.submit(child.stdout.readline).result(timeout=45))
                    assert event == {"event": "phase", "data": {
                        "label": "Waiting for previous download to pause"}}, event
                    child.stdin.close()
                    assert child.wait(timeout=10) == 0, child.stderr.read()
                    assert child.stdout.read() == ""
                finally:
                    if child.poll() is None:
                        child.kill()


def main():
    command = sys.argv[1:] or [sys.executable, "-m", "ytduo.native_worker"]
    with tempfile.TemporaryDirectory(prefix="ytduo-native-smoke-") as root:
        env = dict(os.environ, PYTHONIOENCODING="utf-8")
        if os.name == "nt":
            check_interrupted_parent(command, env, root)
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True, encoding="utf-8", env=env) as child:
            try:
                child.stdin.write(json.dumps({"urls": [], "settings": {"root": root}}) + "\n")
                child.stdin.flush()
                # The GUI keeps the control stream open until the child exits.
                child.wait(timeout=150)
                events = [json.loads(line) for line in child.stdout]
                assert child.returncode == 0, child.stderr.read()
                assert events[-1]["event"] == "batch_done", events
                assert events[-1]["data"]["total"] == 0, events
                assert not events[-1]["data"]["cancelled"], events
            finally:
                if child.poll() is None:
                    child.kill()
    print("Worker completed a batch with the control pipe open.")
    if os.name == "nt":
        print("A second worker waited for the download lock and exited when the parent pipe closed.")


if __name__ == "__main__":
    main()
