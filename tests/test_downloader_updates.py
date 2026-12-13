import io
import urllib.error
import unittest
from unittest import mock

from ytduo import downloader_updates


class DownloaderListingTests(unittest.TestCase):
    @mock.patch.object(downloader_updates.time, "sleep")
    @mock.patch.object(downloader_updates.urllib.request, "urlopen")
    def test_recovers_after_transient_timeout(self, open_url, sleep):
        open_url.side_effect = [TimeoutError(), io.BytesIO(b'{"info":{"version":"2026.12.12"}}')]
        self.assertEqual(downloader_updates.listing("yt-dlp")["info"]["version"], "2026.12.12")
        self.assertEqual(open_url.call_count, 2)
        sleep.assert_called_once()

    @mock.patch.object(downloader_updates.time, "sleep")
    @mock.patch.object(downloader_updates.urllib.request, "urlopen")
    def test_network_retry_has_a_limit(self, open_url, sleep):
        open_url.side_effect = urllib.error.URLError("offline")
        with self.assertRaises(urllib.error.URLError):
            downloader_updates.listing("yt-dlp")
        self.assertEqual(open_url.call_count, 3)
        self.assertEqual(sleep.call_count, 2)

    @mock.patch.object(downloader_updates.time, "sleep")
    @mock.patch.object(downloader_updates.urllib.request, "urlopen")
    def test_missing_release_is_not_retried(self, open_url, sleep):
        open_url.side_effect = urllib.error.HTTPError("https://pypi.org/", 404, "not found", None, None)
        with self.assertRaises(urllib.error.HTTPError):
            downloader_updates.listing("yt-dlp-ejs", "0.0.0")
        open_url.assert_called_once()
        sleep.assert_not_called()
