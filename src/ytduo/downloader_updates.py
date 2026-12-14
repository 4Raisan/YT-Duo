"""Check and stage the two pure-Python downloader wheels for the native worker."""
import hashlib
from importlib import metadata
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import time
import uuid
import zipfile

from ytduo.config import project_root
from ytduo.updates import tls_context

MAX_WHEEL = 20 * 1024 * 1024


def cache():
    return Path(project_root()) / ".ytduo" / "download-engine"


def version_key(version):
    return tuple(map(int, version.split(".")))


def activate():
    try:
        selected = json.loads((cache() / "current.json").read_text())
        version = selected["version"]
        directory = selected["directory"]
        if not re.fullmatch(r"\d+\.\d+\.\d+", version) or not re.fullmatch(
            re.escape(version) + r"-[a-f0-9]{32}", directory
        ):
            return
        try:
            if version_key(version) <= version_key(metadata.version("yt-dlp")):
                return
        except metadata.PackageNotFoundError:
            pass
        bundle = cache() / directory
        if (bundle / "yt_dlp/version.py").is_file() and (bundle / "yt_dlp_ejs").is_dir():
            sys.path.insert(0, str(bundle))
    except (OSError, ValueError, KeyError, TypeError):
        pass


def listing(name, version=None):
    suffix = f"/{version}" if version else ""
    url = f"https://pypi.org/pypi/{name}{suffix}/json"
    context = tls_context()
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, context=context, timeout=6) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            error.close()
            if attempt == 2 or (error.code != 429 and not 500 <= error.code < 600):
                raise
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            if attempt == 2:
                raise
        time.sleep(0.25 * (attempt + 1))


def candidate():
    from yt_dlp.version import __version__
    release = listing("yt-dlp")
    latest = release["info"]["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", latest):
        raise ValueError("Unsupported yt-dlp release version.")
    return __version__, latest, release


def wheel_for(release):
    wheel = next((item for item in release["urls"] if not item.get("yanked")
                  and item["filename"].endswith("-py3-none-any.whl")), None)
    if (wheel is None or not wheel["url"].startswith("https://files.pythonhosted.org/")
            or not 0 < wheel["size"] <= MAX_WHEEL):
        raise ValueError("No compatible verified wheel found.")
    return wheel


def update_plan(release):
    pin = next((match[1] for requirement in (release["info"].get("requires_dist") or [])
                if (match := re.match(r"yt-dlp-ejs\s*==\s*([\d.]+)(?:\s*;|$)", requirement))), None)
    if not pin:
        raise ValueError("The release does not declare a supported YouTube helper version.")
    return [("yt_dlp", wheel_for(release)),
            ("yt_dlp_ejs", wheel_for(listing("yt-dlp-ejs", pin)))]


def check():
    current, latest, release = candidate()
    if version_key(latest) <= version_key(current):
        return {"status": "current", "current": current}
    size = sum(wheel["size"] for _, wheel in update_plan(release))
    return {"status": "available", "current": current, "latest": latest, "size": size}


def extract_wheel(wheel, package, target, report, checkpoint):
    data = bytearray()
    checkpoint()
    with urllib.request.urlopen(wheel["url"], context=tls_context(), timeout=25) as response:
        if not response.geturl().startswith("https://files.pythonhosted.org/"):
            raise ValueError("Unexpected wheel host.")
        read = getattr(response, "read1", response.read)
        while True:
            checkpoint()
            chunk = read(128 * 1024)
            if not chunk:
                break
            data.extend(chunk)
            if len(data) > wheel["size"]:
                raise ValueError("Downloader wheel exceeded its published size.")
            report(len(data))
    if len(data) != wheel["size"] or hashlib.sha256(data).hexdigest() != wheel["digests"]["sha256"]:
        raise ValueError("Downloader checksum verification failed.")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if sum(entry.file_size for entry in archive.infolist()) > 4 * MAX_WHEEL:
            raise ValueError("Downloader wheel expands beyond its size limit.")
        for entry in archive.infolist():
            parts = entry.filename.split("/")
            if entry.is_dir() or re.fullmatch(rf"{package}-[\d.]+\.data", parts[0]):
                continue
            if (parts[0] != package and not re.fullmatch(rf"{package}-[\d.]+\.dist-info", parts[0])
                    or any(part in ("", ".", "..") or "\\" in part or ":" in part for part in parts)):
                raise ValueError("Unexpected downloader wheel contents.")
            output = target.joinpath(*parts)
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(archive.read(entry))


def validate(bundle):
    sys.path.insert(0, str(bundle))
    import yt_dlp
    import yt_dlp_ejs
    from importlib.resources import files
    for module in (yt_dlp, yt_dlp_ejs):
        if not Path(module.__file__).resolve().is_relative_to(Path(bundle).resolve()):
            raise ValueError("Worker did not load the staged downloader.")
    solver = files(yt_dlp_ejs).joinpath("yt", "solver")
    if not all(solver.joinpath(name).is_file() for name in ("core.min.js", "lib.min.js")):
        raise ValueError("Missing YouTube JavaScript helpers.")
    with yt_dlp.YoutubeDL({"quiet": True, "no_warnings": True}):
        pass


def install(expected_version, expected_size, *, progress, checkpoint):
    current, version, release = candidate()
    if version_key(version) <= version_key(current):
        return {"status": "current", "current": current}
    plan = update_plan(release)
    total = sum(wheel["size"] for _, wheel in plan)
    if version != expected_version or total != expected_size:
        raise ValueError("The usability update changed. Check again before downloading.")
    checkpoint()
    progress(0, total)
    root = cache()
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="stage-", dir=root) as stage:
        bundle = Path(stage) / "bundle"
        bundle.mkdir()
        received = 0
        last_report = time.monotonic()
        for package, wheel in plan:
            def report(count):
                nonlocal last_report
                now = time.monotonic()
                if now - last_report >= 0.15 or received + count == total:
                    progress(received + count, total)
                    last_report = now

            extract_wheel(wheel, package, bundle, report, checkpoint)
            received += wheel["size"]
        command = [sys.executable]
        if not getattr(sys, "frozen", False):
            command.extend(["-m", "ytduo.native_worker"])
        try:
            # The worker's stdin is reserved for the desktop's update controls.
            result = subprocess.run(command + ["--validate-downloader", str(bundle)],
                                    stdin=subprocess.DEVNULL, capture_output=True, timeout=30,
                                    creationflags=0x08000000 if os.name == "nt" else 0)
        except subprocess.TimeoutExpired as error:
            raise ValueError("Usability update verification timed out. The existing engine is still available.") from error
        if result.returncode:
            raise ValueError("The downloaded engine failed its compatibility check.")
        checkpoint()
        directory = f"{version}-{uuid.uuid4().hex}"
        bundle.rename(root / directory)
        pointer = Path(stage) / "current.json"
        pointer.write_text(json.dumps({"version": version, "directory": directory}))
        pointer.replace(root / "current.json")
    return {"status": "current", "current": version}
