"""Exercise the worker request and completion protocol without network access."""
import json
import os
import subprocess
import sys
import tempfile


def main():
    command = sys.argv[1:] or [sys.executable, "-m", "ytduo.native_worker"]
    with tempfile.TemporaryDirectory(prefix="ytduo-native-smoke-") as root:
        env = dict(os.environ, PYTHONIOENCODING="utf-8")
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
    print("Worker exited cleanly and reported a completed batch with the control pipe open.")


if __name__ == "__main__":
    main()
