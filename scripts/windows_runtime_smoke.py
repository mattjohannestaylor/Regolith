#!/usr/bin/env python3
"""Exercise the real Windows Regolith executable as a user does.

Owner decision, 2026-12-29: every release channel must test the compiled artifact end to end on its
own runner, not only `--version` or cargo tests. This smoke drives the real Windows window of
either a portable release zip (`--zip`) or the debug executable built by the Tests workflow
(`--app`):

  * starts Regolith with the embedded `--test-vault`, whose temporary copy under
    `Data/Cache/test-vaults` must match `test_vaults/test_vault_primary` byte for byte;
  * finds, focuses and captures the real top-level window and requires a non-blank, varied frame;
  * sends Ctrl+N, waits for `Untitled.md` to be created, types text into the editor through real
    keyboard input, waits for the debounced save, and checks the saved file on disk;
  * sends Ctrl+Alt+Q to close the vault and waits for the temporary copy to be deleted, then
    Ctrl+Q to quit cleanly with exit code 0 and the `exit     code 0` log line;
  * deletes `Data/`, launches again and requires the fresh `Cache/`, `Logs/`, `Models/`, `State/`
    and empty `settings.toml` skeleton to be recreated;
  * checks that `HOME`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`/`TMP`/`TMPDIR` and the
    working folder gain nothing beyond the standard empty Windows profile skeleton under
    `USERPROFILE`, and that the fixed install payload outside `Data/` is unchanged.

`--zip` strips developer overrides so the extracted portable package loads its own
`Bin/pdfium.dll` and writes only beside its own `Regolith.exe`. `--app` keeps any CI PDFium path
and points `REGOLITH_DATA_DIR` at the test's sandbox `Data/`.

For the Release workflow, the artifact test is split across five concurrent runners with
`--shards 5 --shard 0..4`: shards 0-3 each launch the shipped executable and stop after the start
contract, first frame, saved note, and vault-close/delete check respectively; shard 4 runs the full
first and fresh-Data launches and checks clean quit, fresh Data skeleton, and no writes outside
Data/. With the default `--shards 1` the full smoke runs unchanged (the Tests workflow on Windows).

Both modes copy app logs and window screenshots under `--log-dir` for inspection. The pure
helpers are tested on any platform by `scripts/test_windows_runtime_smoke.py`.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import os
import pathlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import release_smoke as rs  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
# RUNNER_TEMP on GitHub Windows runners is the short D:\a\_temp, keeping the
# single-instance AF_UNIX socket under Data/State/run within the 107-byte sun_path limit.
TMP_ROOT = pathlib.Path(
    os.environ.get("REGOLITH_TMP") or os.environ.get("RUNNER_TEMP") or tempfile.gettempdir()
)

BINARY_NAME = "Regolith.exe"
PDFIUM_NAME = "pdfium.dll"
TOP_LEVEL = ("Bin", "DEPENDENCIES.md", "Data", "LICENSE.md", "README.md", BINARY_NAME)
DATA_ENTRIES = ("Cache", "Logs", "Models", "State", "settings.toml")
DATA_DIRS = ("Cache", "Logs", "Models", "State")
COPY_NAME = re.compile(r"^test-vault-[0-9a-f]{16}$")
SENTINEL = "Windows runtime smoke"
# What each of the five Release artifact-test shards verifies. "full" is the complete smoke
# (both launches, clean quit, fresh Data and the outside-write/payload guards).
SHARD_PHASES = ("start", "window", "note", "vault", "full")


def shard_phase(shards: int, shard: int) -> str:
    """The phase this shard runs (pure; validated by the CLI and the unit tests)."""
    if shards < 1:
        raise ValueError("--shards must be at least 1")
    if not 0 <= shard < shards:
        raise ValueError(f"--shard {shard} is outside 0..{shards - 1}")
    if shards == 1:
        return "full"
    if shards != len(SHARD_PHASES):
        raise ValueError(f"--shards must be 1 or {len(SHARD_PHASES)}")
    return SHARD_PHASES[shard]

# Developer environment variables removed so the artifact sees a clean user environment. PDFium
# variables are restored only in `--app` mode, where the debug executable has no bundled library.
REMOVED_ENV = (
    "REGOLITH_DATA_DIR",
    "REGOLITH_LOG_DIR",
    "REGOLITH_PDFIUM",
    "REGOLITH_PDFIUM_LIB",
    "REGOLITH_APP_BIN",
    "REGOLITH_FAKE_UNIX",
    "REGOLITH_FRAME_STRESS",
    "REGOLITH_SHAPE_DEBUG",
    "REGOLITH_TMP",
    "REGOLITH_VAULTS",
    "REGOLITH_OCR_DET",
    "REGOLITH_OCR_REC",
    "REGOLITH_REQUIRE_PDFIUM",
    "REGOLITH_UPDATE_BASELINE",
    "REGOLITH_UPDATE_GOLDEN",
    "REGOLITH_UPDATE_GOLDENS",
)
APP_KEPT_ENV = ("REGOLITH_PDFIUM", "REGOLITH_PDFIUM_LIB")
GUARD_NAMES = (
    "home",
    "userprofile",
    "appdata",
    "localappdata",
    "temp",
    "cwd",
)
# Every Windows user profile has these standard folders; shell and font APIs expect them to
# exist. The guard starts with this empty layout and the smoke requires the app to add nothing.
PROFILE_SKELETON = ("AppData/Local", "AppData/Roaming", "AppData/LocalLow")

VK_CONTROL = 0x11
VK_MENU = 0x12
VK_ESCAPE = 0x1B
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_UNICODE = 0x0004
INPUT_KEYBOARD = 1
SW_RESTORE = 9
SRCCOPY = 0x00CC0020
CAPTUREBLT = 0x40000000
PW_RENDERFULLCONTENT = 0x00000002
DIB_RGB_COLORS = 0


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_checksum(path: pathlib.Path) -> None:
    """Require the shipped ASCII `<64 hex>  <name>\\n` checksum beside an archive."""
    checksum = path.with_name(path.name + ".sha256")
    if not checksum.is_file():
        raise RuntimeError(f"checksum file is missing: {checksum}")
    actual = sha256_file(path)
    expected = f"{actual}  {path.name}\n".encode("ascii")
    written = checksum.read_bytes()
    if written != expected:
        raise RuntimeError(
            f"{checksum} does not match {path}: expected {expected!r}, found {written!r}"
        )


def safe_member_target(root: pathlib.Path, name: str) -> pathlib.Path:
    """Reject absolute, drive-prefixed, backslash and parent-escaping archive names."""
    cleaned = name.rstrip("/")
    if not cleaned or "\\" in cleaned or cleaned.startswith("/"):
        raise RuntimeError(f"unsafe archive member name {name!r}")
    if ":" in cleaned.split("/", 1)[0]:
        raise RuntimeError(f"unsafe archive member name {name!r}")
    parts = cleaned.split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise RuntimeError(f"unsafe archive member name {name!r}")
    target = (root / pathlib.Path(*parts)).resolve()
    resolved_root = root.resolve()
    if target != resolved_root and resolved_root not in target.parents:
        raise RuntimeError(f"archive member escapes the extraction folder: {name!r}")
    return target


def extract_zip(artifact: pathlib.Path, dest: pathlib.Path) -> pathlib.Path:
    """Extract the release zip safely and return its single `Regolith-<version>-x86_64-Windows` folder."""
    if dest.exists():
        raise RuntimeError(f"the extraction folder already exists: {dest}")
    dest.mkdir(parents=True)
    with zipfile.ZipFile(artifact) as archive:
        infos = archive.infolist()
        if not infos:
            raise RuntimeError(f"the zip is empty: {artifact}")
        tops = {info.filename.rstrip("/").split("/", 1)[0] for info in infos}
        if len(tops) != 1:
            raise RuntimeError(f"the zip must have one top-level folder, found {sorted(tops)}")
        for info in infos:
            mode = (info.external_attr >> 16) & 0o170000
            if mode == stat.S_IFLNK:
                raise RuntimeError(f"the zip holds a symbolic link: {info.filename}")
            target = safe_member_target(dest, info.filename)
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with archive.open(info) as source, target.open("wb") as output:
                    shutil.copyfileobj(source, output)
    top = dest / tops.pop()
    if not top.is_dir():
        raise RuntimeError(f"the zip top level is not a folder: {top}")
    return top


def package_name(version: str) -> str:
    return f"Regolith-{version}-x86_64-Windows"


def layout_problems(package: pathlib.Path, version: str) -> list[str]:
    """Every way an extracted Windows portable package differs from its fixed layout."""
    problems: list[str] = []
    if not package.is_dir():
        return [f"{package} is not a directory"]
    wanted_name = package_name(version)
    if package.name != wanted_name:
        problems.append(f"package folder is {package.name}, expected {wanted_name}")
    top = sorted(entry.name for entry in package.iterdir())
    if top != sorted(TOP_LEVEL):
        problems.append(f"top level is {top}, expected {sorted(TOP_LEVEL)}")
    binary = package / BINARY_NAME
    if not binary.is_file() or binary.stat().st_size == 0:
        problems.append(f"{BINARY_NAME} is missing or empty")
    payload = package / "Bin"
    if not payload.is_dir():
        problems.append("Bin/ is missing")
    else:
        entries = sorted(entry.name for entry in payload.iterdir())
        if entries != [PDFIUM_NAME, "share"]:
            problems.append(f"Bin/ entries are {entries}, expected ['pdfium.dll', 'share']")
        lib = payload / PDFIUM_NAME
        if not lib.is_file() or lib.stat().st_size == 0:
            problems.append(f"Bin/{PDFIUM_NAME} is missing or empty")
        if not (payload / "share" / "icons" / "hicolor").is_dir():
            problems.append("Bin/share/icons/hicolor is missing")
    for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
        if not (package / name).is_file():
            problems.append(f"{name} is missing")
    data = package / "Data"
    if not data.is_dir():
        problems.append("Data/ is missing")
    else:
        entries = sorted(entry.name for entry in data.iterdir())
        if entries != sorted(DATA_ENTRIES):
            problems.append(f"Data/ entries are {entries}, expected {sorted(DATA_ENTRIES)}")
        for name in DATA_DIRS:
            if not (data / name).is_dir():
                problems.append(f"Data/{name} is not a directory")
        settings = data / "settings.toml"
        if not settings.is_file():
            problems.append("Data/settings.toml is not a file")
        elif settings.read_bytes() != b"":
            problems.append("Data/settings.toml is not empty")
    return problems


def snapshot_fixed(package: pathlib.Path) -> dict[str, str]:
    """Digest every fixed package entry outside `Data/`; app writes there must not touch these."""
    entries: dict[str, str] = {}
    for path in sorted(package.rglob("*")):
        relative = path.relative_to(package)
        if relative.parts and relative.parts[0] == "Data":
            continue
        key = relative.as_posix()
        if path.is_dir():
            entries[key] = "dir"
        elif path.is_file():
            entries[key] = sha256_file(path)
        else:
            entries[key] = "special"
    return entries


def snapshot_files(paths: list[pathlib.Path]) -> dict[str, str]:
    return {str(path): sha256_file(path) for path in paths if path.is_file()}


def make_guards(root: pathlib.Path) -> dict[str, pathlib.Path]:
    guards = {name: root / name for name in GUARD_NAMES}
    for path in guards.values():
        path.mkdir(parents=True, exist_ok=True)
    for relative in PROFILE_SKELETON:
        (guards["userprofile"] / relative).mkdir(parents=True, exist_ok=True)
    return guards


def guard_entries(guards: dict[str, pathlib.Path]) -> list[str]:
    found: list[str] = []
    for name, root in sorted(guards.items()):
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*")):
            found.append(f"{name}/{path.relative_to(root).as_posix()}")
    return found


def build_app_env(
    base_env: dict[str, str],
    guards: dict[str, pathlib.Path],
    mode: str,
    data_dir: pathlib.Path | None = None,
) -> dict[str, str]:
    """Clean developer paths from the environment and point every writable profile at the guards."""
    removed = {key.upper() for key in REMOVED_ENV}
    env = {key: value for key, value in base_env.items() if key.upper() not in removed}
    if mode == "app":
        if data_dir is None:
            raise RuntimeError("app mode needs a sandbox data folder")
        for key in APP_KEPT_ENV:
            for original, value in base_env.items():
                if original.upper() == key:
                    env[original] = value
                    break
        env["REGOLITH_DATA_DIR"] = str(data_dir)
        env["REGOLITH_LOG_DIR"] = str(data_dir / "Logs")
    elif mode != "zip":
        raise RuntimeError(f"unknown mode {mode!r}")
    env.update(
        HOME=str(guards["home"]),
        USERPROFILE=str(guards["userprofile"]),
        APPDATA=str(guards["appdata"]),
        LOCALAPPDATA=str(guards["localappdata"]),
        TEMP=str(guards["temp"]),
        TMP=str(guards["temp"]),
        TMPDIR=str(guards["temp"]),
        USER="release-smoke",
        USERNAME="release-smoke",
        REGOLITH_NO_REVEAL="1",
        REGOLITH_NO_OPEN_URL="1",
    )
    for key in ("HOMEDRIVE", "HOMEPATH"):
        for present in list(env):
            if present.upper() == key:
                env.pop(present, None)
    return env


def data_skeleton_problems(data: pathlib.Path) -> list[str]:
    """Require Data/ to hold exactly the fresh portable skeleton and an empty settings.toml."""
    if not data.is_dir():
        return [f"{data} is missing"]
    problems: list[str] = []
    entries = sorted(entry.name for entry in data.iterdir())
    if entries != sorted(DATA_ENTRIES):
        problems.append(f"Data/ entries are {entries}, expected {sorted(DATA_ENTRIES)}")
    for name in DATA_DIRS:
        if not (data / name).is_dir():
            problems.append(f"Data/{name} is not a directory")
    settings = data / "settings.toml"
    if not settings.is_file():
        problems.append("Data/settings.toml is not a file")
    elif settings.read_bytes() != b"":
        problems.append("Data/settings.toml is not empty")
    return problems


def parse_copy_path(text: str, marker: str, data_dir: pathlib.Path) -> pathlib.Path:
    """The last path named after `marker` in a log, checked as a test-vault copy under Data/."""
    matches = re.findall(re.escape(marker) + r"(.+)", text)
    if not matches:
        raise RuntimeError(f"the app log has no {marker!r} line")
    path = pathlib.Path(matches[-1].strip())
    expected = (data_dir / "Cache" / "test-vaults").resolve()
    try:
        parent = path.parent.resolve()
    except OSError as error:
        raise RuntimeError(f"{marker!r} named an unusable path {path}: {error}") from error
    if os.path.normcase(str(parent)) != os.path.normcase(str(expected)) or not COPY_NAME.match(
        path.name
    ):
        raise RuntimeError(
            f"{marker!r} named {path}, not a test-vault-<16 hex> folder under {expected}"
        )
    return path


def leftover_copy_entries(data_dir: pathlib.Path) -> list[str]:
    base = data_dir / "Cache" / "test-vaults"
    if not base.exists():
        return []
    return sorted(str(entry.relative_to(base)) for entry in base.rglob("*"))


def parse_start_fields(text: str) -> dict[str, str]:
    """Read the fields of the process `start` line written first by AppLog::start_detail."""
    for line in text.splitlines():
        marker = " start    regolith "
        if marker not in line:
            continue
        detail = line.split(marker, 1)[1]
        exe_at = detail.find(" exe ")
        cwd_at = detail.find(" cwd ")
        args_at = detail.find(" args ")
        before = detail[:exe_at] if exe_at >= 0 else detail
        fields: dict[str, str] = {}
        tokens = before.split()
        index = 0
        while index < len(tokens):
            token = tokens[index]
            if token in ("pid", "os", "arch") and index + 1 < len(tokens):
                fields[token] = tokens[index + 1]
                index += 2
            else:
                index += 1
        if exe_at >= 0 and cwd_at > exe_at:
            fields["exe"] = detail[exe_at + 5 : cwd_at]
        if cwd_at >= 0 and args_at > cwd_at:
            fields["cwd"] = detail[cwd_at + 5 : args_at]
        if args_at >= 0:
            fields["args"] = detail[args_at + 6 :].strip()
        return fields
    return {}


def same_path(left: str, right: pathlib.Path) -> bool:
    return os.path.normcase(os.path.realpath(left)) == os.path.normcase(
        os.path.realpath(str(right))
    )


def analyze_bgra(width: int, height: int, pixels: bytes) -> dict[str, float]:
    """Measure how much of a BGRA frame differs from black and how varied its colours are."""
    if width <= 0 or height <= 0:
        raise RuntimeError(f"invalid frame size {width}x{height}")
    if len(pixels) < width * height * 4:
        raise RuntimeError("the frame buffer is shorter than its dimensions")
    step_x = max(1, width // 160)
    step_y = max(1, height // 100)
    total = 0
    nonblack = 0
    colours: set[tuple[int, int, int]] = set()
    low = 255
    high = 0
    for y in range(0, height, step_y):
        row = y * width * 4
        for x in range(0, width, step_x):
            offset = row + x * 4
            blue = pixels[offset]
            green = pixels[offset + 1]
            red = pixels[offset + 2]
            total += 1
            colour = (red, green, blue)
            if len(colours) < 64:
                colours.add(colour)
            if red or green or blue:
                nonblack += 1
            luma = (299 * red + 587 * green + 114 * blue) // 1000
            if luma < low:
                low = luma
            if luma > high:
                high = luma
    return {
        "width": float(width),
        "height": float(height),
        "sampled": float(total),
        "nonblack_ratio": nonblack / total if total else 0.0,
        "colours": float(len(colours)),
        "luma_range": float(high - low),
    }


def screenshot_problems(stats: dict[str, float]) -> list[str]:
    problems: list[str] = []
    if stats.get("nonblack_ratio", 0.0) < 0.02:
        problems.append(f"mostly black ({stats.get('nonblack_ratio', 0.0):.3f} non-black)")
    if stats.get("colours", 0.0) < 8:
        problems.append(f"only {int(stats.get('colours', 0.0))} distinct colours")
    if stats.get("luma_range", 0.0) < 24:
        problems.append(f"flat image (luma range {stats.get('luma_range', 0.0):.0f})")
    return problems


def write_png(path: pathlib.Path, width: int, height: int, bgra: bytes) -> None:
    """Write a BGRA frame as a PNG with the standard library only."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        row = bgra[y * width * 4 : (y + 1) * width * 4]
        for x in range(0, width * 4, 4):
            rows.extend((row[x + 2], row[x + 1], row[x]))

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            len(data).to_bytes(4, "big")
            + kind
            + data
            + (zlib.crc32(kind + data) & 0xFFFFFFFF).to_bytes(4, "big")
        )

    header = width.to_bytes(4, "big") + height.to_bytes(4, "big") + bytes((8, 2, 0, 0, 0))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(bytes(rows), 6))
        + chunk(b"IEND", b"")
    )


def log_text(directory: pathlib.Path) -> str:
    if not directory.is_dir():
        return ""
    return "".join(
        path.read_text(encoding="utf-8", errors="replace")
        for path in sorted(directory.glob("*.log"))
    )


def copy_evidence(log_dir: pathlib.Path, evidence: pathlib.Path, label: str) -> None:
    if not log_dir.is_dir():
        return
    target = evidence / label
    target.mkdir(parents=True, exist_ok=True)
    for path in sorted(log_dir.glob("*.log")):
        shutil.copy2(path, target / path.name)


def wait_for(process, predicate, timeout: float, what: str, output: pathlib.Path) -> None:
    deadline = time.monotonic() + timeout
    while True:
        if predicate():
            return
        code = process.poll()
        if code is not None:
            detail = ""
            if output.is_file():
                detail = "\n" + rs.tail(output.read_text(encoding="utf-8", errors="replace"))
            raise RuntimeError(f"the app exited {code} while waiting for {what}{detail}")
        if time.monotonic() >= deadline:
            raise RuntimeError(f"timed out waiting for {what}")
        time.sleep(0.1)


class Win32:
    """Small ctypes binding for the window, keyboard and screenshot calls used here."""

    def __init__(self):
        user32 = ctypes.WinDLL("user32", use_last_error=True)
        gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        self.user32 = user32
        self.gdi32 = gdi32
        self.kernel32 = kernel32

        class RECT(ctypes.Structure):
            _fields_ = [
                ("left", ctypes.c_long),
                ("top", ctypes.c_long),
                ("right", ctypes.c_long),
                ("bottom", ctypes.c_long),
            ]

        class BITMAPINFOHEADER(ctypes.Structure):
            _fields_ = [
                ("biSize", ctypes.c_uint32),
                ("biWidth", ctypes.c_long),
                ("biHeight", ctypes.c_long),
                ("biPlanes", ctypes.c_uint16),
                ("biBitCount", ctypes.c_uint16),
                ("biCompression", ctypes.c_uint32),
                ("biSizeImage", ctypes.c_uint32),
                ("biXPelsPerMeter", ctypes.c_long),
                ("biYPelsPerMeter", ctypes.c_long),
                ("biClrUsed", ctypes.c_uint32),
                ("biClrImportant", ctypes.c_uint32),
            ]

        class KEYBDINPUT(ctypes.Structure):
            _fields_ = [
                ("wVk", ctypes.c_uint16),
                ("wScan", ctypes.c_uint16),
                ("dwFlags", ctypes.c_uint32),
                ("time", ctypes.c_uint32),
                ("dwExtraInfo", ctypes.c_size_t),
            ]

        class MOUSEINPUT(ctypes.Structure):
            _fields_ = [
                ("dx", ctypes.c_long),
                ("dy", ctypes.c_long),
                ("mouseData", ctypes.c_uint32),
                ("dwFlags", ctypes.c_uint32),
                ("time", ctypes.c_uint32),
                ("dwExtraInfo", ctypes.c_size_t),
            ]

        class HARDWAREINPUT(ctypes.Structure):
            _fields_ = [
                ("uMsg", ctypes.c_uint32),
                ("wParamL", ctypes.c_uint16),
                ("wParamH", ctypes.c_uint16),
            ]

        class INPUTUNION(ctypes.Union):
            _fields_ = [
                ("ki", KEYBDINPUT),
                ("mi", MOUSEINPUT),
                ("hi", HARDWAREINPUT),
            ]

        class INPUT(ctypes.Structure):
            _anonymous_ = ("u",)
            _fields_ = [("type", ctypes.c_uint32), ("u", INPUTUNION)]

        self.RECT = RECT
        self.BITMAPINFOHEADER = BITMAPINFOHEADER
        self.INPUT = INPUT
        if ctypes.sizeof(INPUT) != 40:
            raise RuntimeError(f"unexpected INPUT size {ctypes.sizeof(INPUT)} on this Python")

        user32.EnumWindows.argtypes = [ctypes.c_void_p, ctypes.c_ssize_t]
        user32.EnumWindows.restype = ctypes.c_int
        user32.IsWindowVisible.argtypes = [ctypes.c_void_p]
        user32.IsWindowVisible.restype = ctypes.c_int
        user32.IsWindow.argtypes = [ctypes.c_void_p]
        user32.IsWindow.restype = ctypes.c_int
        user32.GetWindowThreadProcessId.argtypes = [
            ctypes.c_void_p,
            ctypes.POINTER(ctypes.c_uint32),
        ]
        user32.GetWindowThreadProcessId.restype = ctypes.c_uint32
        user32.GetWindowTextLengthW.argtypes = [ctypes.c_void_p]
        user32.GetWindowTextLengthW.restype = ctypes.c_int
        user32.GetWindowTextW.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int]
        user32.GetWindowTextW.restype = ctypes.c_int
        user32.GetWindowRect.argtypes = [ctypes.c_void_p, ctypes.POINTER(RECT)]
        user32.GetWindowRect.restype = ctypes.c_int
        user32.ShowWindow.argtypes = [ctypes.c_void_p, ctypes.c_int]
        user32.ShowWindow.restype = ctypes.c_int
        user32.BringWindowToTop.argtypes = [ctypes.c_void_p]
        user32.BringWindowToTop.restype = ctypes.c_int
        user32.SetForegroundWindow.argtypes = [ctypes.c_void_p]
        user32.SetForegroundWindow.restype = ctypes.c_int
        user32.GetForegroundWindow.argtypes = []
        user32.GetForegroundWindow.restype = ctypes.c_void_p
        user32.AttachThreadInput.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_int]
        user32.AttachThreadInput.restype = ctypes.c_int
        user32.SetFocus.argtypes = [ctypes.c_void_p]
        user32.SetFocus.restype = ctypes.c_void_p
        user32.SendInput.argtypes = [
            ctypes.c_uint,
            ctypes.POINTER(INPUT),
            ctypes.c_int,
        ]
        user32.SendInput.restype = ctypes.c_uint
        user32.GetWindowDC.argtypes = [ctypes.c_void_p]
        user32.GetWindowDC.restype = ctypes.c_void_p
        user32.ReleaseDC.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        user32.ReleaseDC.restype = ctypes.c_int
        user32.PrintWindow.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
        user32.PrintWindow.restype = ctypes.c_int
        gdi32.CreateCompatibleDC.argtypes = [ctypes.c_void_p]
        gdi32.CreateCompatibleDC.restype = ctypes.c_void_p
        gdi32.CreateCompatibleBitmap.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
        gdi32.CreateCompatibleBitmap.restype = ctypes.c_void_p
        gdi32.SelectObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        gdi32.SelectObject.restype = ctypes.c_void_p
        gdi32.BitBlt.argtypes = [
            ctypes.c_void_p,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_void_p,
            ctypes.c_int,
            ctypes.c_int,
            ctypes.c_uint32,
        ]
        gdi32.BitBlt.restype = ctypes.c_int
        gdi32.GetDIBits.argtypes = [
            ctypes.c_void_p,
            ctypes.c_void_p,
            ctypes.c_uint,
            ctypes.c_uint,
            ctypes.c_void_p,
            ctypes.POINTER(BITMAPINFOHEADER),
            ctypes.c_uint,
        ]
        gdi32.GetDIBits.restype = ctypes.c_int
        gdi32.DeleteObject.argtypes = [ctypes.c_void_p]
        gdi32.DeleteObject.restype = ctypes.c_int
        gdi32.DeleteDC.argtypes = [ctypes.c_void_p]
        gdi32.DeleteDC.restype = ctypes.c_int
        kernel32.GetCurrentThreadId.argtypes = []
        kernel32.GetCurrentThreadId.restype = ctypes.c_uint32
        try:
            user32.SetProcessDPIAware()
        except Exception:  # pragma: no cover - older or unusual session
            pass

    def windows_for_pid(self, pid: int) -> list[dict[str, object]]:
        found: list[dict[str, object]] = []

        @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_ssize_t)
        def callback(hwnd, _lparam):
            if not self.user32.IsWindowVisible(hwnd):
                return True
            owner = ctypes.c_uint32()
            self.user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
            if owner.value != pid:
                return True
            length = self.user32.GetWindowTextLengthW(hwnd)
            buffer = ctypes.create_unicode_buffer(max(1, length + 1))
            self.user32.GetWindowTextW(hwnd, ctypes.cast(buffer, ctypes.c_void_p), length + 1)
            rect = self.RECT()
            if not self.user32.GetWindowRect(hwnd, ctypes.byref(rect)):
                return True
            width = rect.right - rect.left
            height = rect.bottom - rect.top
            if width < 120 or height < 80:
                return True
            found.append(
                {
                    "hwnd": int(hwnd),
                    "title": buffer.value,
                    "width": width,
                    "height": height,
                }
            )
            return True

        self.user32.EnumWindows(callback, 0)
        return found

    def find_window(self, pid: int, timeout: float, process, output: pathlib.Path):
        deadline = time.monotonic() + timeout
        while True:
            window = None
            for candidate in self.windows_for_pid(pid):
                if window is None or (
                    candidate["width"] * candidate["height"]
                    > window["width"] * window["height"]  # type: ignore[operator]
                ):
                    window = candidate
            if window is not None:
                return window
            code = process.poll()
            if code is not None:
                detail = ""
                if output.is_file():
                    detail = "\n" + rs.tail(output.read_text(encoding="utf-8", errors="replace"))
                raise RuntimeError(f"the app exited {code} before opening a window{detail}")
            if time.monotonic() >= deadline:
                raise RuntimeError("timed out waiting for the Regolith window")
            time.sleep(0.2)

    def focus_window(self, hwnd: int) -> bool:
        self.user32.ShowWindow(hwnd, SW_RESTORE)
        target_thread = self.user32.GetWindowThreadProcessId(hwnd, None)
        current_thread = self.kernel32.GetCurrentThreadId()
        foreground = self.user32.GetForegroundWindow()
        foreground_thread = (
            self.user32.GetWindowThreadProcessId(foreground, None) if foreground else 0
        )
        attached_current = bool(
            target_thread
            and target_thread != current_thread
            and self.user32.AttachThreadInput(current_thread, target_thread, 1)
        )
        attached_foreground = bool(
            foreground_thread
            and foreground_thread != current_thread
            and foreground_thread != target_thread
            and self.user32.AttachThreadInput(current_thread, foreground_thread, 1)
        )
        try:
            self.user32.BringWindowToTop(hwnd)
            self.user32.SetForegroundWindow(hwnd)
            self.user32.SetFocus(hwnd)
        finally:
            if attached_current:
                self.user32.AttachThreadInput(current_thread, target_thread, 0)
            if attached_foreground:
                self.user32.AttachThreadInput(current_thread, foreground_thread, 0)
        time.sleep(0.2)
        return self.user32.GetForegroundWindow() == hwnd

    def ensure_foreground(self, hwnd: int) -> None:
        for attempt in range(6):
            if self.focus_window(hwnd):
                return
            if attempt >= 2:
                self.tap(VK_MENU)
            time.sleep(0.25)
        foreground = self.user32.GetForegroundWindow()
        raise RuntimeError(
            f"could not bring the Regolith window {hwnd} to the foreground "
            f"(foreground is {foreground})"
        )

    def send_key(self, vk: int = 0, scan: int = 0, flags: int = 0) -> None:
        event = self.INPUT()
        event.type = INPUT_KEYBOARD
        event.ki.wVk = vk
        event.ki.wScan = scan
        event.ki.dwFlags = flags
        sent = self.user32.SendInput(1, ctypes.byref(event), ctypes.sizeof(self.INPUT))
        if sent != 1:
            raise RuntimeError(f"SendInput failed with Win32 error {ctypes.get_last_error()}")

    def tap(self, vk: int) -> None:
        self.send_key(vk=vk)
        time.sleep(0.05)
        self.send_key(vk=vk, flags=KEYEVENTF_KEYUP)

    def send_chord(self, modifiers: list[int], vk: int) -> None:
        for modifier in modifiers:
            self.send_key(vk=modifier)
            time.sleep(0.12)
        self.send_key(vk=vk)
        time.sleep(0.12)
        self.send_key(vk=vk, flags=KEYEVENTF_KEYUP)
        time.sleep(0.08)
        for modifier in reversed(modifiers):
            self.send_key(vk=modifier, flags=KEYEVENTF_KEYUP)
            time.sleep(0.08)

    def type_text(self, text: str) -> None:
        units = text.encode("utf-16-le")
        for index in range(0, len(units), 2):
            unit = int.from_bytes(units[index : index + 2], "little")
            self.send_key(scan=unit, flags=KEYEVENTF_UNICODE)
            time.sleep(0.015)
            self.send_key(scan=unit, flags=KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)
            time.sleep(0.015)

    def capture(self, hwnd: int, method: str) -> tuple[int, int, bytes] | None:
        rect = self.RECT()
        if not self.user32.GetWindowRect(hwnd, ctypes.byref(rect)):
            return None
        width = rect.right - rect.left
        height = rect.bottom - rect.top
        if width <= 0 or height <= 0:
            return None
        screen_dc = self.user32.GetWindowDC(hwnd)
        if not screen_dc:
            return None
        memory_dc = self.gdi32.CreateCompatibleDC(screen_dc)
        bitmap = self.gdi32.CreateCompatibleBitmap(screen_dc, width, height)
        if not memory_dc or not bitmap:
            self.gdi32.DeleteDC(memory_dc)
            self.user32.ReleaseDC(hwnd, screen_dc)
            return None
        old = self.gdi32.SelectObject(memory_dc, bitmap)
        ok = False
        try:
            if method == "print2":
                ok = bool(self.user32.PrintWindow(hwnd, memory_dc, PW_RENDERFULLCONTENT))
            elif method == "print0":
                ok = bool(self.user32.PrintWindow(hwnd, memory_dc, 0))
            else:
                ok = bool(
                    self.gdi32.BitBlt(
                        memory_dc,
                        0,
                        0,
                        width,
                        height,
                        screen_dc,
                        0,
                        0,
                        SRCCOPY | CAPTUREBLT,
                    )
                )
            if not ok:
                return None
            self.gdi32.SelectObject(memory_dc, old)
            old = None
            header = self.BITMAPINFOHEADER()
            header.biSize = ctypes.sizeof(header)
            header.biWidth = width
            header.biHeight = -height
            header.biPlanes = 1
            header.biBitCount = 32
            header.biCompression = 0
            buffer = (ctypes.c_ubyte * (width * height * 4))()
            lines = self.gdi32.GetDIBits(
                memory_dc,
                bitmap,
                0,
                height,
                ctypes.cast(buffer, ctypes.c_void_p),
                ctypes.byref(header),
                DIB_RGB_COLORS,
            )
            if lines != height:
                return None
            return width, height, bytes(buffer)
        finally:
            if old is not None:
                self.gdi32.SelectObject(memory_dc, old)
            self.gdi32.DeleteObject(bitmap)
            self.gdi32.DeleteDC(memory_dc)
            self.user32.ReleaseDC(hwnd, screen_dc)

    def capture_drawn(
        self,
        hwnd: int,
        timeout: float,
        screenshot: pathlib.Path,
    ) -> dict[str, float]:
        deadline = time.monotonic() + timeout
        last_stats: dict[str, float] = {}
        last_frame: tuple[int, int, bytes] | None = None
        while True:
            for method in ("print2", "print0", "bitblt"):
                frame = self.capture(hwnd, method)
                if frame is None:
                    continue
                width, height, pixels = frame
                last_frame = frame
                stats = analyze_bgra(width, height, pixels)
                last_stats = stats
                if not screenshot_problems(stats):
                    write_png(screenshot, width, height, pixels)
                    return stats
            if time.monotonic() >= deadline:
                if last_frame is not None:
                    write_png(screenshot, *last_frame)
                raise RuntimeError(
                    f"the Regolith window never drew a non-blank varied frame: {last_stats}"
                )
            time.sleep(0.4)


def send_chord_until(
    win: Win32,
    process,
    hwnd: int,
    modifiers: list[int],
    vk: int,
    log_dir: pathlib.Path,
    marker: str,
    what: str,
    output: pathlib.Path,
    timeout: float = 12,
    attempts: int = 3,
) -> None:
    for attempt in range(attempts):
        win.ensure_foreground(hwnd)
        win.send_chord(modifiers, vk)
        try:
            wait_for(
                process,
                lambda: marker in log_text(log_dir),
                timeout if attempt == 0 else 5,
                what,
                output,
            )
            return
        except RuntimeError:
            if marker in log_text(log_dir):
                return
            if process.poll() is not None or attempt + 1 == attempts:
                raise


def run_session(
    label: str,
    exe: pathlib.Path,
    data_dir: pathlib.Path,
    guards: dict[str, pathlib.Path],
    env: dict[str, str],
    scratch: pathlib.Path,
    evidence: pathlib.Path,
    fixtures: pathlib.Path,
    until: str = "quit",
) -> None:
    log_dir = data_dir / "Logs"
    output = scratch / f"app-{label}.out"
    screenshot = evidence / f"{label}-window.png"
    with output.open("w", encoding="utf-8") as captured:
        process = subprocess.Popen(
            [str(exe), "--test-vault"],
            cwd=guards["cwd"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=captured,
            stderr=subprocess.STDOUT,
        )
        try:
            wait_for(
                process,
                lambda: "opened a copy of the test vault at " in log_text(log_dir)
                and "vault    opened," in log_text(log_dir),
                60,
                f"the embedded test vault to open ({label})",
                output,
            )
            text = log_text(log_dir)
            start = parse_start_fields(text)
            if not start:
                raise RuntimeError(f"the app log has no process start line ({label})")
            if start.get("os") != "windows" or start.get("arch") != "x86_64":
                raise RuntimeError(f"unexpected start identity {start} ({label})")
            if not start.get("exe") or not same_path(start["exe"], exe):
                raise RuntimeError(
                    f"the app log says exe {start.get('exe')!r}, expected {exe} ({label})"
                )
            if not start.get("cwd") or not same_path(start["cwd"], guards["cwd"]):
                raise RuntimeError(
                    f"the app log says cwd {start.get('cwd')!r}, expected {guards['cwd']} ({label})"
                )
            if start.get("args") != '["--test-vault"]':
                raise RuntimeError(f"the app log says args {start.get('args')!r} ({label})")
            copy = parse_copy_path(text, "opened a copy of the test vault at ", data_dir)
            rs.assert_same_fixture(copy, fixtures)
            if until == "start":
                return

            win = Win32()
            window = win.find_window(process.pid, 40, process, output)
            hwnd = int(window["hwnd"])
            wait_for(
                process,
                lambda: "first frame after" in log_text(log_dir),
                30,
                f"the first rendered frame ({label})",
                output,
            )
            win.ensure_foreground(hwnd)
            stats = win.capture_drawn(hwnd, 20, screenshot)
            print(
                f"windows runtime smoke: {label} window {window['width']}x{window['height']} "
                f"nonblack {stats['nonblack_ratio']:.2f}, colours {int(stats['colours'])}, "
                f"luma range {stats['luma_range']:.0f} -> {screenshot.name}",
                flush=True,
            )
            if until == "window":
                return

            send_chord_until(
                win,
                process,
                hwnd,
                [VK_CONTROL],
                ord("N"),
                log_dir,
                "note     created Untitled.md",
                f"Ctrl+N to create Untitled.md ({label})",
                output,
            )
            win.ensure_foreground(hwnd)
            win.type_text(SENTINEL)
            note = copy / "Untitled.md"

            def saved_ok() -> bool:
                if "save     saved Untitled.md" not in log_text(log_dir):
                    return False
                if not note.is_file():
                    return False
                try:
                    return SENTINEL in note.read_text(encoding="utf-8")
                except OSError:
                    return False

            try:
                wait_for(
                    process,
                    saved_ok,
                    20,
                    f"the typed note to be saved ({label})",
                    output,
                )
            except RuntimeError:
                # A lost key should not hide a real typing failure; try a manual Save once.
                if not saved_ok():
                    win.ensure_foreground(hwnd)
                    win.send_chord([VK_CONTROL], ord("S"))
                    wait_for(
                        process,
                        saved_ok,
                        10,
                        f"the note to save after Ctrl+S ({label})",
                        output,
                    )
            if not note.is_file():
                raise RuntimeError(f"the new note is missing: {note} ({label})")
            saved = note.read_text(encoding="utf-8")
            if SENTINEL not in saved:
                raise RuntimeError(
                    f"the saved Untitled.md does not contain the typed text: {saved!r} ({label})"
                )
            if until == "note":
                return

            send_chord_until(
                win,
                process,
                hwnd,
                [VK_CONTROL, VK_MENU],
                ord("Q"),
                log_dir,
                "vault    closed",
                f"Ctrl+Alt+Q to close the vault ({label})",
                output,
            )
            wait_for(
                process,
                lambda: "deleted temporary test vault copy at " in log_text(log_dir),
                20,
                f"the temporary test-vault copy to be deleted ({label})",
                output,
            )
            deleted = parse_copy_path(
                log_text(log_dir), "deleted temporary test vault copy at ", data_dir
            )
            if os.path.normcase(str(deleted.resolve())) != os.path.normcase(
                str(copy.resolve())
            ):
                raise RuntimeError(f"closed {deleted}, but the opened copy was {copy} ({label})")
            wait_for(
                process,
                lambda: not copy.exists(),
                10,
                f"the deleted test-vault folder to vanish ({label})",
                output,
            )
            leftovers = leftover_copy_entries(data_dir)
            if leftovers:
                raise RuntimeError(
                    f"the closed test vault left {leftovers} under test-vaults ({label})"
                )
            if until == "vault":
                return

            send_chord_until(
                win,
                process,
                hwnd,
                [VK_CONTROL],
                ord("Q"),
                log_dir,
                "command  quit",
                f"Ctrl+Q to quit ({label})",
                output,
            )
            try:
                code = process.wait(timeout=20)
            except subprocess.TimeoutExpired as error:
                raise RuntimeError(f"the app did not quit after Ctrl+Q ({label})") from error
            if code != 0:
                raise RuntimeError(f"the app exited {code} after Quit ({label})")
            if "exit     code 0" not in log_text(log_dir):
                raise RuntimeError(f"the app log has no clean exit line ({label})")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
            copy_evidence(log_dir, evidence, label)
            if output.is_file():
                evidence.mkdir(parents=True, exist_ok=True)
                shutil.copy2(output, evidence / f"{label}-app-output.log")


def check_outside(
    guards: dict[str, pathlib.Path],
    guards_before: list[str],
    fixed_before: dict[str, str],
    fixed_after: dict[str, str],
    label: str,
) -> None:
    baseline = set(guards_before)
    outside = [entry for entry in guard_entries(guards) if entry not in baseline]
    if outside:
        raise RuntimeError(f"{label}: the app wrote outside its Data folder: {outside[:20]}")
    if fixed_before != fixed_after:
        changed = sorted(set(fixed_before) ^ set(fixed_after)) + sorted(
            key
            for key in set(fixed_before) & set(fixed_after)
            if fixed_before[key] != fixed_after[key]
        )
        raise RuntimeError(f"{label}: the fixed install payload changed: {changed[:20]}")


def run_smoke(
    mode: str,
    archive: pathlib.Path | None,
    app: pathlib.Path | None,
    scratch: pathlib.Path,
    evidence: pathlib.Path,
    shards: int = 1,
    shard: int = 0,
) -> None:
    phase = shard_phase(shards, shard)
    version = rs.workspace_version()
    fixtures = ROOT / "test_vaults" / "test_vault_primary"
    if not fixtures.is_dir():
        raise RuntimeError(f"the repository test vault is missing: {fixtures}")
    guards = make_guards(scratch / "outside")
    guards_before = guard_entries(guards)
    scratch.mkdir(parents=True, exist_ok=True)
    if mode == "zip":
        assert archive is not None
        verify_checksum(archive)
        extracted = extract_zip(archive, scratch / "x")
        problems = layout_problems(extracted, version)
        if problems:
            raise RuntimeError("the release zip layout is wrong: " + "; ".join(problems))
        # A short folder with a space keeps the launch path inside the AF_UNIX 107-byte limit.
        portable_root = scratch / "p q"
        portable_root.mkdir()
        package = portable_root / extracted.name
        shutil.copytree(extracted, package)
        problems = layout_problems(package, version)
        if problems:
            raise RuntimeError("the staged portable install is wrong: " + "; ".join(problems))
        exe = package / BINARY_NAME
        data_dir = package / "Data"
        env = build_app_env(dict(os.environ), guards, "zip")
        fixed_before = snapshot_fixed(package)
        print(
            f"windows runtime smoke: testing release zip {archive.name} as {package} "
            f"(version {version})",
            flush=True,
        )
    else:
        assert app is not None
        exe = app.resolve()
        if not exe.is_file():
            raise RuntimeError(f"the executable is missing: {exe}")
        package = None
        data_dir = scratch / "a" / "Data"
        env = build_app_env(dict(os.environ), guards, "app", data_dir)
        fixed_before = snapshot_files([exe])
        print(
            f"windows runtime smoke: testing executable {exe} with sandbox data {data_dir} "
            f"(version {version})",
            flush=True,
        )

    if phase != "full":
        run_session(
            "first", exe, data_dir, guards, env, scratch, evidence, fixtures, until=phase
        )
        print(
            f"windows runtime smoke: shard {shard + 1}/{shards} ({phase}) passed on the "
            "compiled executable and real window",
            flush=True,
        )
        return

    for label in ("first", "fresh-data"):
        if label == "fresh-data":
            shutil.rmtree(data_dir)
            if data_dir.exists():
                raise RuntimeError(f"could not delete {data_dir} before the fresh-start launch")
        run_session(label, exe, data_dir, guards, env, scratch, evidence, fixtures)
        problems = data_skeleton_problems(data_dir)
        if problems:
            raise RuntimeError(f"{label}: the Data folder is wrong: {'; '.join(problems)}")
        fixed_after = (
            snapshot_fixed(package) if package is not None else snapshot_files([exe])
        )
        check_outside(guards, guards_before, fixed_before, fixed_after, label)
        print(
            f"windows runtime smoke: {label} launch opened the embedded test vault, drew the "
            "window, created and saved Untitled.md, closed the copy and quit cleanly",
            flush=True,
        )

    print(
        "windows runtime smoke: PASS (compiled executable, real window input, test vault copy "
        "and deletion, saved note, fresh Data/ recreation, no writes outside Data/)",
        flush=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zip", default=None, help="release zip Regolith-<version>-x86_64-Windows.zip")
    parser.add_argument("--app", default=None, help="executable to test (debug or release Regolith.exe)")
    parser.add_argument(
        "--log-dir",
        default=None,
        help="folder for copied app logs and window screenshots (default: Logs/windows-runtime)",
    )
    parser.add_argument(
        "--shards",
        type=int,
        default=1,
        help="number of cross-runner release test shards (1, or 5 for the Release workflow)",
    )
    parser.add_argument("--shard", type=int, default=0, help="which shard this runner is, 0-based")
    parser.add_argument("--keep", action="store_true", help="keep the scratch folder for inspection")
    args = parser.parse_args()
    if bool(args.zip) == bool(args.app):
        parser.error("give exactly one of --zip or --app")
    try:
        shard_phase(args.shards, args.shard)
    except ValueError as error:
        parser.error(str(error))
    if sys.platform != "win32":
        print("windows runtime smoke: this smoke runs on Windows only", file=sys.stderr)
        return 1
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    scratch = pathlib.Path(tempfile.mkdtemp(prefix="rw-", dir=TMP_ROOT)).resolve()
    evidence = (
        pathlib.Path(args.log_dir).resolve()
        if args.log_dir
        else ROOT / "Logs" / "windows-runtime"
    )
    evidence.mkdir(parents=True, exist_ok=True)
    try:
        archive = pathlib.Path(args.zip).resolve() if args.zip else None
        app = pathlib.Path(args.app) if args.app else None
        if archive is not None and not archive.is_file():
            raise RuntimeError(f"the release zip is missing: {archive}")
        mode = "zip" if archive is not None else "app"
        run_smoke(mode, archive, app, scratch, evidence, args.shards, args.shard)
        return 0
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"windows runtime smoke: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if args.keep:
            print(f"windows runtime smoke: scratch kept at {scratch}", file=sys.stderr)
        else:
            shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
