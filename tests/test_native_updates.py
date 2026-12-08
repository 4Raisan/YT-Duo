import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from ytduo.native_updates import RELEASES_API, UpdateCancelled, check_release, stage_setup


class ReleaseClient:
    def __init__(self, releases, payload=b""):
        self.releases = releases
        self.payload = payload

    def open(self, request, timeout):
        if request.full_url == RELEASES_API:
            return io.BytesIO(json.dumps(self.releases).encode())
        return io.BytesIO(self.payload)


def release(version, names, payload=b""):
    return {"tag_name": f"v{version}", "assets": [
        {"name": name, "size": len(payload),
         "digest": "sha256:" + hashlib.sha256(payload).hexdigest(),
         "browser_download_url": f"https://github.com/4Raisan/YT-Duo/releases/download/v{version}/{name}"}
        for name in names
    ]}


class NativeReleaseTests(unittest.TestCase):
    def test_tk_and_wrong_edition_are_not_updates(self):
        client = ReleaseClient([release("4.7.9", ["YT-Duo-4.7.9-Setup.exe",
                                                   "YT-Duo-4.7.9-Rust-Portable.zip"])])
        self.assertEqual(check_release("4.7.6", "installed", client)["status"], "unpublished")
        self.assertEqual(check_release("4.7.6", "portable", client)["latest"], "4.7.9")

    def test_normal_names_begin_at_48(self):
        client = ReleaseClient([
            release("4.7.9", ["YT-Duo-4.7.9-Rust-Setup.exe"]),
            release("4.8.0", ["YT-Duo-4.8.0-Setup.exe", "YT-Duo-4.8.0-Portable.zip"]),
        ])
        self.assertTrue(check_release("4.7.9", "installed", client)["url"].endswith("4.8.0-Setup.exe"))
        self.assertTrue(check_release("4.7.9", "portable", client)["url"].endswith("4.8.0-Portable.zip"))

    def test_installer_stage_checks_content_before_exposing_path(self):
        data = b"fixture installer"
        listing = release("4.7.8", ["YT-Duo-4.7.8-Rust-Setup.exe"], data)
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root) / "staging"
            folder.mkdir()
            with patch("ytduo.native_updates.tempfile.mkdtemp", return_value=str(folder)):
                events = []
                result = stage_setup("4.7.6", "4.7.8", ReleaseClient([listing], data),
                                     progress=lambda received, total: events.append((received, total)))
                self.assertEqual(events, [(0, len(data)), (len(data), len(data))])
                self.assertEqual(Path(result).read_bytes(), data)
                Path(result).unlink()
                with self.assertRaisesRegex(ValueError, "verification failed"):
                    stage_setup("4.7.6", "4.7.8", ReleaseClient([listing], b"x" * len(data)))
                self.assertFalse(folder.exists())

    def test_update_reports_size_before_staging(self):
        data = b"fixture installer"
        client = ReleaseClient([release("4.8.2", ["YT-Duo-4.8.2-Setup.exe"], data)])
        self.assertEqual(check_release("4.8.1", "installed", client)["size"], len(data))

    def test_cancel_after_transfer_removes_staged_file(self):
        data = b"fixture installer"
        client = ReleaseClient([release("4.8.2", ["YT-Duo-4.8.2-Setup.exe"], data)], data)
        cancel = False

        def progress(received, total):
            nonlocal cancel
            cancel = received == total

        def checkpoint():
            if cancel:
                raise UpdateCancelled()

        with tempfile.TemporaryDirectory() as root:
            folder = Path(root) / "staging"
            folder.mkdir()
            with patch("ytduo.native_updates.tempfile.mkdtemp", return_value=str(folder)):
                with self.assertRaises(UpdateCancelled):
                    stage_setup("4.8.1", "4.8.2", client, progress=progress, checkpoint=checkpoint)
            self.assertFalse(folder.exists())
