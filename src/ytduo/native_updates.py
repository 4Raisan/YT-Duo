"""Release discovery and installer staging for the Rust desktop edition."""
import hashlib
import json
from pathlib import Path
import re
import tempfile
import time
import urllib.request

from .updates import AssetRedirect, RELEASE_URL, REPO_URL, tls_context, version_parts

RELEASES_API = "https://api.github.com/repos/4Raisan/YT-Duo/releases?per_page=20"
MAX_ASSET_SIZE = 200 * 1024 * 1024


def opener():
    return urllib.request.build_opener(
        AssetRedirect(), urllib.request.HTTPSHandler(context=tls_context()))


def fetch_releases(client):
    request = urllib.request.Request(RELEASES_API, headers={
        "User-Agent": "YT-Duo-Rust", "Accept": "application/vnd.github+json"})
    with client.open(request, timeout=12) as response:
        return json.load(response)


def compatible_release(releases, edition):
    suffix = {"portable": "Portable.zip", "installed": "Setup.exe"}[edition]
    candidates = []
    for release in releases:
        version = version_parts(release.get("tag_name"))
        if not version or release.get("draft") or release.get("prerelease"):
            continue
        latest = ".".join(map(str, version))
        names = [f"YT-Duo-{latest}-Rust-{suffix}"]
        if version >= (4, 8, 0):
            names.insert(0, f"YT-Duo-{latest}-{suffix}")
            if edition == "portable":
                names.insert(0, f"YT-Duo-{latest}-Windows-Portable.exe")
        for name in names:
            url = f"{REPO_URL}/releases/download/v{latest}/{name}"
            asset = next((item for item in release.get("assets", ())
                          if item.get("name") == name
                          and item.get("browser_download_url") == url), None)
            if asset:
                candidates.append((version, latest, asset))
                break
    return max(candidates, key=lambda item: item[0], default=None)


def check_release(current, edition, client=None):
    try:
        releases = fetch_releases(client or opener())
        match = compatible_release(releases, edition)
        if match is None:
            return {"status": "unpublished", "url": RELEASE_URL}
        version, latest, asset = match
        return {"status": "available" if version > version_parts(current) else "current",
                "latest": latest, "url": asset["browser_download_url"], "size": asset.get("size")}
    except (OSError, ValueError, TypeError, KeyError, AttributeError):
        return {"status": "offline", "url": RELEASE_URL}


class UpdateCancelled(Exception):
    pass


def stage_setup(current, latest, client=None, *, progress=None, checkpoint=None, edition="installed"):
    check = checkpoint or (lambda: None)
    check()
    client = client or opener()
    match = compatible_release(fetch_releases(client), edition)
    if match is None or match[1] != latest or match[0] <= version_parts(current):
        raise ValueError("No newer matching Rust installer was found.")
    _, _, asset = match
    expected = asset.get("digest") or ""
    size = asset.get("size")
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", expected) or not isinstance(size, int) or not 0 < size <= MAX_ASSET_SIZE:
        raise ValueError("GitHub did not provide a valid installer checksum and size.")
    check()
    folder = Path(tempfile.mkdtemp(prefix="ytduo-rust-update-"))
    target = folder / asset["name"]
    try:
        hash_value = hashlib.sha256()
        received = 0
        request = urllib.request.Request(asset["browser_download_url"],
                                         headers={"User-Agent": "YT-Duo-Rust"})
        if progress:
            progress(0, size)
        last_report = time.monotonic()
        with client.open(request, timeout=30) as response, target.open("wb") as output:
            read = getattr(response, "read1", response.read)
            while True:
                check()
                chunk = read(256 * 1024)
                if not chunk:
                    break
                received += len(chunk)
                if received > size:
                    raise ValueError("The installer exceeded its published size.")
                hash_value.update(chunk)
                output.write(chunk)
                now = time.monotonic()
                if progress and (received == size or now - last_report >= 0.15):
                    progress(received, size)
                    last_report = now
        check()
        if received != size or "sha256:" + hash_value.hexdigest() != expected:
            raise ValueError("Installer verification failed. The existing app is intact.")
        return str(target)
    except Exception:
        target.unlink(missing_ok=True)
        folder.rmdir()
        raise
