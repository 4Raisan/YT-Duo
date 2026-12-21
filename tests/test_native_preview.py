import io
import json
import unittest
from unittest.mock import patch

from ytduo import native_worker


class NativeLinkPreview(unittest.TestCase):
    def test_recovery_points_to_actual_controls(self):
        for message, reason in [("Confirm your age", "18+"), ("Private video", "Private"),
                                ("Failed to decrypt using DPAPI", "decrypt")]:
            failure = native_worker.engine.failure_info(RuntimeError(message))
            self.assertIn(reason, failure["reason"])
            guidance = native_worker.access_guidance(failure)
            for control in ("Options > YT access", "Open YouTube", "Retry failed"):
                self.assertIn(control, guidance)
            preview, _ = self.scan(True, RuntimeError(message))
            self.assertIn("Options > YT access", preview["message"])
        offline = native_worker.engine.failure_info(RuntimeError("network unreachable"))
        self.assertNotIn("YT access", native_worker.access_guidance(offline))

    def scan(self, supported, probe):
        request = io.StringIO(json.dumps({"url": "https://youtu.be/abcdefghijk"}) + "\n")
        response = io.StringIO()
        with patch("sys.stdin", request), patch("sys.stdout", response), \
                patch.object(native_worker.engine, "is_host_supported", return_value=supported), \
                patch.object(native_worker.engine, "probe", side_effect=probe) as extract:
            native_worker.preview()
        return json.loads(response.getvalue()), extract

    def test_reports_distinct_resolutions_and_audio(self):
        info = {"formats": [
            {"format_id": "video", "height": 720, "protocol": "https", "vcodec": "h264", "acodec": "none", "ext": "mp4"},
            {"format_id": "video2", "height": 720, "protocol": "https", "vcodec": "av01", "acodec": "none", "ext": "mp4"},
            {"format_id": "audio", "protocol": "https", "abr": 128, "vcodec": "none", "acodec": "mp4a", "ext": "m4a"},
        ]}
        result, extract = self.scan(True, [info])
        self.assertEqual(result["status"], "ready")
        self.assertEqual(result["heights"]["best"], [720])
        self.assertTrue(result["audio"])
        extract.assert_called_once()

    def test_unsupported_link_does_not_probe(self):
        result, extract = self.scan(False, [])
        self.assertEqual(result["status"], "invalid")
        extract.assert_not_called()

    def test_network_error_is_not_an_invalid_link(self):
        result, _ = self.scan(True, OSError("getaddrinfo failed"))
        self.assertEqual(result["status"], "unverified")
