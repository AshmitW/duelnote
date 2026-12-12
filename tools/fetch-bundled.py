#!/usr/bin/env python3
"""Downloads what Duelnote bundles in its packages, pinned and checked.

Usage: fetch-bundled.py <output folder, normally target>

Writes <out>/models: the reading models, from PaddlePaddle's Hugging Face
repositories (Apache-2.0) at fixed revisions. keys.txt, each recogniser's
dictionary, is rebuilt from inference.yml and checked the same way. The Korean
recogniser reads names the main one can't.

Writes <out>/scrcpy-server/scrcpy-server: scrcpy's server (Apache-2.0), which
Duelnote pushes to the phone to read its screen. The app starts it with this
exact version (BUNDLED_SCRCPY in duelnote-capture), so the two must agree.

Writes <out>/scrcpy/: scrcpy's own program for this system (Apache-2.0), the
screen viewer Duelnote opens for a phone. Its adb and server copies are left
out: Duelnote passes its own adb and the server above.

Every file must match its SHA-256.
"""

import hashlib
import io
import os
import platform
import sys
import tarfile
import urllib.request
import zipfile

AGENT = "duelnote-build"
MODELS = {
    "pp-ocrv6-small-rec": (
        "PaddlePaddle/PP-OCRv6_small_rec_onnx",
        "b8f84f0b80c529de40b4fbb3544b84fa7233a513",
        {
            "inference.onnx": "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634",
            "inference.yml": "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1",
        },
    ),
    "korean-pp-ocrv5-mobile-rec": (
        "PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx",
        "5c6f574b8e2230adf4287b33e736d71b9fabd28e",
        {
            "inference.onnx": "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
            "inference.yml": "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
        },
    ),
    "pp-ocrv6-small-det": (
        "PaddlePaddle/PP-OCRv6_small_det_onnx",
        "28fe5895c24fd108c19eb3e8479f4ab385fbfc62",
        {
            "inference.onnx": "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e",
            "inference.yml": "193f435274bf9f0b5f71a929bbfbcf148282df7e633b34e7c373e8f44741b516",
        },
    ),
}
KEYS_SHA256 = {
    "pp-ocrv6-small-rec": "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d",
    "korean-pp-ocrv5-mobile-rec": "a88071c68c01707489baa79ebe0405b7beb5cca229f4fc94cc3ef992328802d7",
}
SCRCPY_VERSION = "5.0.1"
SCRCPY_SHA256 = "764eb6f79811d5211fe9df341120882ba9994c7a61b897d7bf3fb662e53bc536"
# The viewer program per system, from the release's SHA256SUMS.txt.
SCRCPY_CLIENTS = {
    ("linux", "x86_64"): ("scrcpy-linux-x86_64", "tar.gz", "9f969d30cc574816077edecda65719c1c70b0aee1df1ba5fa00779ac07b8fd6e"),
    ("windows", "x86_64"): ("scrcpy-win64", "zip", "b12a2c4ee8be317422451fc7dcf8ee20a71b5ea7ef9ad73ddd825a25316227a5"),
    ("windows", "arm64"): ("scrcpy-winarm64", "zip", "16c3fc2068df64946f670e3504b4752073ebae47a416a45b46e79a5ab19c689b"),
    ("macos", "arm64"): ("scrcpy-macos-aarch64", "tar.gz", "33611e51977a8289e2e124b220f727895181ef2eb9060e0987a4dc2db9cf0d6b"),
    ("macos", "x86_64"): ("scrcpy-macos-x86_64", "tar.gz", "31a5467a9e907f162b093267cbbab1276b15c6e709c2ea8159566a8d165beb50"),
}
# Files of the release archive Duelnote doesn't ship.
SCRCPY_SKIP = ("adb", "adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll", "scrcpy-server", "scrcpy.1", "open_a_terminal_here.bat", "scrcpy-console.bat", "scrcpy-noconsole.vbs")


def this_system():
    system = {"linux": "linux", "win32": "windows", "darwin": "macos"}.get(sys.platform, sys.platform)
    machine = platform.machine().lower()
    machine = {"amd64": "x86_64", "aarch64": "arm64"}.get(machine, machine)
    return system, machine


def fetch_viewer(out):
    """Unpacks the scrcpy program for this system into <out>/scrcpy/."""
    key = this_system()
    if key not in SCRCPY_CLIENTS:
        print(f"no scrcpy viewer for {key}; the package will have no screen viewer", file=sys.stderr)
        return 0
    name, kind, want = SCRCPY_CLIENTS[key]
    folder = os.path.join(out, "scrcpy")
    stamp = os.path.join(folder, ".sha256")
    if os.path.exists(stamp) and open(stamp).read().strip() == want:
        return 0
    data = download(
        "https://github.com/Genymobile/scrcpy/releases/download/"
        f"v{SCRCPY_VERSION}/{name}-v{SCRCPY_VERSION}.{kind}"
    )
    if sha256(data) != want:
        print(f"{name} doesn't match its checksum", file=sys.stderr)
        return 1
    os.makedirs(folder, exist_ok=True)
    if kind == "zip":
        archive = zipfile.ZipFile(io.BytesIO(data))
        members = [(m.filename, m.is_dir(), lambda m=m: archive.read(m), 0o644) for m in archive.infolist()]
    else:
        archive = tarfile.open(fileobj=io.BytesIO(data))
        members = [(m.name, m.isdir(), lambda m=m: archive.extractfile(m).read(), m.mode) for m in archive.getmembers()]
    for path, is_dir, read, mode in members:
        # Archives hold one top folder; its contents go straight into scrcpy/.
        parts = path.replace("\\", "/").split("/")[1:]
        if is_dir or not parts or parts[-1] in SCRCPY_SKIP or ".." in parts:
            continue
        target = os.path.join(folder, *parts)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "wb") as f:
            f.write(read())
        os.chmod(target, mode | 0o644)
    with open(stamp, "w") as f:
        f.write(want)
    return 0


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def fetch(repo: str, rev: str, name: str) -> bytes:
    return download(f"https://huggingface.co/{repo}/resolve/{rev}/{name}")


def download(url: str) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": AGENT})
    with urllib.request.urlopen(request, timeout=120) as response:
        return response.read()


def unquote(item: str) -> str:
    """One YAML scalar from the dictionary list: quoted or plain."""
    if len(item) >= 2 and item[0] == item[-1] == "'":
        return item[1:-1].replace("''", "'")
    if len(item) >= 2 and item[0] == item[-1] == '"':
        return bytes(item[1:-1], "utf-8").decode("unicode_escape")
    return item


def keys_from_yml(yml: str) -> str:
    lines = yml.splitlines()
    start = next(i for i, line in enumerate(lines) if line.strip() == "character_dict:")
    indent = lines[start].index("character_dict:")
    keys = []
    for line in lines[start + 1 :]:
        stripped = line[indent:]
        if not stripped.startswith("- "):
            break
        keys.append(unquote(stripped[2:]))
    return "\n".join(keys) + "\n"


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    out = os.path.join(sys.argv[1], "models")
    for folder, (repo, rev, files) in MODELS.items():
        os.makedirs(os.path.join(out, folder), exist_ok=True)
        for name, want in files.items():
            path = os.path.join(out, folder, name)
            if os.path.exists(path) and sha256(open(path, "rb").read()) == want:
                continue
            data = fetch(repo, rev, name)
            if sha256(data) != want:
                print(f"{folder}/{name} doesn't match its checksum", file=sys.stderr)
                return 1
            with open(path, "wb") as f:
                f.write(data)
        if folder.endswith("-rec"):
            yml = open(os.path.join(out, folder, "inference.yml"), encoding="utf-8").read()
            keys = keys_from_yml(yml).encode("utf-8")
            if sha256(keys) != KEYS_SHA256[folder]:
                print(f"{folder}/keys.txt came out different from the pinned one", file=sys.stderr)
                return 1
            with open(os.path.join(out, folder, "keys.txt"), "wb") as f:
                f.write(keys)
    server_dir = os.path.join(sys.argv[1], "scrcpy-server")
    os.makedirs(server_dir, exist_ok=True)
    server = os.path.join(server_dir, "scrcpy-server")
    if not (os.path.exists(server) and sha256(open(server, "rb").read()) == SCRCPY_SHA256):
        data = download(
            "https://github.com/Genymobile/scrcpy/releases/download/"
            f"v{SCRCPY_VERSION}/scrcpy-server-v{SCRCPY_VERSION}"
        )
        if sha256(data) != SCRCPY_SHA256:
            print("scrcpy-server doesn't match its checksum", file=sys.stderr)
            return 1
        with open(server, "wb") as f:
            f.write(data)
    if fetch_viewer(sys.argv[1]):
        return 1
    print(f"models, scrcpy's server and viewer ready in {sys.argv[1]}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
