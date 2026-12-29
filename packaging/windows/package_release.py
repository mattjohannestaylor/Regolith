#!/usr/bin/env python3
"""Assemble, verify and checksum the portable Windows release (Windows 11 x86_64).

The staged folder is `Regolith-<version>-x86_64/` and mirrors `packaging/linux/tarball.sh` exactly,
except that the application binary is `Regolith.exe` and the bundled PDFium library is
`Bin/pdfium.dll` (the name `pdfium-render`'s `libloading` lookup uses on Windows). The top level is
exactly `Regolith.exe`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/` and `Data/`.

Usage (from the repository root, on Windows):

    python scripts/gen_icons.py
    REGOLITH_PDFIUM_LIB=C:/path/to/pdfium.dll \
        python packaging/windows/package_release.py target/release 0.5.12 [OUTPUT.zip]

Or verify an existing release archive and its `.sha256` without rebuilding:

    python packaging/windows/package_release.py --verify \
        releases/Windows/0.5.12/Regolith-0.5.12-x86_64-Windows.zip --version 0.5.12

The default output is `releases/Windows/<version>/Regolith-<version>-x86_64-Windows.zip` at the
repository root (gitignored), with a matching `.sha256` beside it. Nothing is downloaded. Put
`pdfium.dll` in the binary directory or set `REGOLITH_PDFIUM_LIB`; `REGOLITH_PDFIUM_LICENSE`
overrides the licence file checked at `fixtures/pdf-corpus/PDFIUM-LICENSE.txt`. The script copy
operations are byte-for-byte (no newline or BOM conversion) and the archive is reproducible (sorted
names, fixed timestamp, fixed Unix modes). Set `REGOLITH_WINDOWS_KEEP=1` to keep the staging folder.

SPDX-License-Identifier: AGPL-3.0-or-later
Copyright (C) 2026 Blended Sigmoid
"""

from __future__ import annotations

import hashlib
import importlib.util
import os
import re
import shutil
import stat
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
WINDOWS = Path(__file__).resolve().parent
ICONS = WINDOWS.parent / "linux" / "icons"
PDFIUM_PIN = WINDOWS / "pdfium.sha256"

ARCH = "x86_64"
BINARY_NAME = "Regolith.exe"
PDFIUM_NAME = "pdfium.dll"
TOP_LEVEL = ("Bin", "DEPENDENCIES.md", "Data", "LICENSE.md", "README.md", BINARY_NAME)
BIN_ENTRIES = (PDFIUM_NAME, "share")
DATA_ENTRIES = ("Cache", "Logs", "Models", "State", "settings.toml")
DATA_DIRS = ("Cache", "Logs", "Models", "State")
DOCUMENTS = ("README.md", "LICENSE.md", "DEPENDENCIES.md")
LICENSE_TEXTS = (
    "The GNU Affero General Public License",
    "PDFium (BSD-3-Clause and Apache-2.0)",
    "CommitMono (SIL Open Font License 1.1)",
    "Third-party notices",
)
FIXED_ZIP_TIME = (1980, 1, 1, 0, 0, 0)
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")


class ReleaseError(Exception):
    """A refusal that should be printed as a one-line packaging error."""


def fail(message: str) -> None:
    raise ReleaseError(message)


def read_text(path: Path) -> str:
    """Read UTF-8 text tolerating a BOM and Windows newlines (for checks, never for copying)."""
    return (
        path.read_text(encoding="utf-8-sig")
        .replace("\r\n", "\n")
        .replace("\r", "\n")
    )


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_name(version: str) -> str:
    return f"Regolith-{version}-{ARCH}"


def archive_name(version: str) -> str:
    return f"{package_name(version)}-Windows.zip"


def default_output(version: str) -> Path:
    return ROOT / "releases" / "Windows" / version / archive_name(version)


def load_icons_module():
    """Import scripts/gen_icons.py so the sizes and icon names come from the one generator."""
    path = ROOT / "scripts" / "gen_icons.py"
    spec = importlib.util.spec_from_file_location("regolith_gen_icons", path)
    if spec is None or spec.loader is None:
        fail(f"cannot import {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def icon_paths(icons_dir: Path | None = None) -> list[Path]:
    icons_dir = ICONS if icons_dir is None else icons_dir
    generator = load_icons_module()
    paths = [path for _, path in generator.outputs(icons_dir)]
    paths.append(generator.scalable_path(icons_dir))
    return paths


def icon_relative_paths(icons_dir: Path | None = None) -> dict[str, Path]:
    """Map each icon path (relative to Bin/share/icons) to its generated source file."""
    icons_dir = ICONS if icons_dir is None else icons_dir
    return {path.relative_to(icons_dir).as_posix(): path for path in icon_paths(icons_dir)}


def expected_relative_files(icons_dir: Path | None = None) -> set[str]:
    files = {BINARY_NAME, "Bin/" + PDFIUM_NAME, "Data/settings.toml"}
    files.update(DOCUMENTS)
    for relative in icon_relative_paths(icons_dir):
        files.add("Bin/share/icons/" + relative)
    return files


def expected_relative_dirs(icons_dir: Path | None = None) -> set[str]:
    directories = {"Bin", "Bin/share", "Bin/share/icons", "Data"}
    directories.update("Data/" + name for name in DATA_DIRS)
    for relative in expected_relative_files(icons_dir):
        parts = relative.split("/")[:-1]
        for count in range(1, len(parts) + 1):
            directories.add("/".join(parts[:count]))
    return directories


def parse_pdfium_pin() -> str:
    if not PDFIUM_PIN.is_file():
        fail(f"missing PDFium pin file {PDFIUM_PIN}")
    pins: list[str] = []
    for number, line in enumerate(read_text(PDFIUM_PIN).splitlines(), start=1):
        text = line.strip()
        if not text or text.startswith("#"):
            continue
        parts = text.split()
        if len(parts) != 2 or not HEX64_RE.fullmatch(parts[0]) or parts[1] != PDFIUM_NAME:
            fail(
                f"{PDFIUM_PIN.name}:{number}: expected '<64 lowercase hex>  {PDFIUM_NAME}'"
            )
        pins.append(parts[0])
    if len(pins) != 1:
        fail(f"{PDFIUM_PIN.name} must pin exactly one {PDFIUM_NAME} (found {len(pins)})")
    return pins[0]


def validate_version(version: str) -> None:
    if not VERSION_RE.fullmatch(version):
        fail(f"invalid version {version!r}; expected MAJOR.MINOR.PATCH")
    cargo = read_text(ROOT / "Cargo.toml")
    match = re.search(r'^version = "([^"]+)"', cargo, re.MULTILINE)
    if not match:
        fail("Cargo.toml has no workspace version")
    if match.group(1) != version:
        fail(
            f"version {version} does not match the workspace version "
            f"{match.group(1)} in Cargo.toml"
        )
    lock_path = ROOT / "Cargo.lock"
    if not lock_path.is_file():
        fail("Cargo.lock is missing")
    lock = read_text(lock_path)
    workspace = []
    mismatches = []
    for block in lock.split("[[package]]"):
        name = re.search(r'^name = "([^"]+)"', block, re.MULTILINE)
        if not name or not name.group(1).startswith("regolith-markdown-"):
            continue
        if "source =" in block:
            continue
        found = re.search(r'^version = "([^"]+)"', block, re.MULTILINE)
        if not found or found.group(1) != version:
            mismatches.append(name.group(1))
        else:
            workspace.append(name.group(1))
    if not workspace:
        fail("Cargo.lock has no workspace entries")
    if mismatches:
        fail(
            f"Cargo.lock workspace entries do not match version {version}: "
            + ", ".join(mismatches[:5])
        )


def validate_documents() -> None:
    for name in DOCUMENTS:
        if not (ROOT / name).is_file():
            fail(f"required document {ROOT / name} is missing")
    pdfium_license = Path(
        os.environ.get(
            "REGOLITH_PDFIUM_LICENSE",
            ROOT / "fixtures" / "pdf-corpus" / "PDFIUM-LICENSE.txt",
        )
    )
    if not pdfium_license.is_file():
        fail(f"required PDFium licence file {pdfium_license} is missing")
    commitmono = ROOT / "crates" / "app-ui" / "assets" / "fonts" / "LICENSE-CommitMono.txt"
    if not commitmono.is_file():
        fail(f"required CommitMono licence file {commitmono} is missing")
    lock_hash = sha256_file(ROOT / "Cargo.lock")
    license_text = read_text(ROOT / "LICENSE.md")
    if f"Cargo.lock sha256: {lock_hash}" not in license_text:
        fail(
            "the notices in LICENSE.md were made for another Cargo.lock; "
            "run: python scripts/gen_notices.py"
        )
    for needle in LICENSE_TEXTS:
        if needle not in license_text:
            fail(f"LICENSE.md does not contain {needle!r}")


def check_icons_present() -> dict[str, Path]:
    icons = icon_relative_paths()
    for relative, source in icons.items():
        if not source.is_file():
            fail(
                f"missing icon {source} ({relative}); run: python scripts/gen_icons.py"
            )
    return icons


def validate_pdfium(path: Path, allow_untested: bool) -> str:
    if not path.is_file():
        fail(
            f"PDFium library {path} is missing; put {PDFIUM_NAME} in the binary "
            "directory or set REGOLITH_PDFIUM_LIB (see packaging/windows/README.md)"
        )
    if path.name.lower() != PDFIUM_NAME:
        fail(f"the library must be named {PDFIUM_NAME}, not {path.name}")
    actual = sha256_file(path)
    pinned = parse_pdfium_pin()
    if actual != pinned and not allow_untested:
        fail(
            f"{path} is not the PDFium this repository was tested with "
            f"(sha256 {actual}, expected {pinned} in packaging/windows/pdfium.sha256); "
            "set REGOLITH_PDFIUM_UNTESTED=1 to package it anyway"
        )
    return actual


def scan_tree(root: Path) -> tuple[set[str], set[str], list[str]]:
    """Return (files, directories, odd entries) below root as POSIX relative paths."""
    files: set[str] = set()
    directories: set[str] = set()
    odd: list[str] = []
    for dirpath, dirnames, filenames in os.walk(root, topdown=True, followlinks=False):
        base = Path(dirpath)
        dirnames.sort()
        filenames.sort()
        for name in list(dirnames):
            path = base / name
            relative = path.relative_to(root).as_posix()
            if path.is_symlink():
                odd.append(relative)
                dirnames.remove(name)
            else:
                directories.add(relative)
        for name in filenames:
            path = base / name
            relative = path.relative_to(root).as_posix()
            if path.is_symlink() or not path.is_file():
                odd.append(relative)
            else:
                files.add(relative)
    return files, directories, odd


def verify_layout(
    package_dir: Path,
    version: str,
    allow_untested_pdfium: bool = False,
) -> str:
    """Check a staged or extracted package folder against the exact portable layout."""
    if not package_dir.is_dir():
        fail(f"the package folder {package_dir} is not a directory")
    if package_dir.name != package_name(version):
        fail(
            f"the package folder must be named {package_name(version)}, "
            f"not {package_dir.name}"
        )
    files, directories, odd = scan_tree(package_dir)
    if odd:
        fail(f"the package holds symlinks or special files: {sorted(odd)[:20]}")
    wanted_files = expected_relative_files()
    wanted_dirs = expected_relative_dirs()
    missing_files = sorted(wanted_files - files)
    extra_files = sorted(files - wanted_files)
    missing_dirs = sorted(wanted_dirs - directories)
    extra_dirs = sorted(directories - wanted_dirs)
    if missing_files:
        fail(f"the package is missing files: {missing_files}")
    if extra_files:
        fail(f"the package holds unexpected files: {extra_files}")
    if missing_dirs:
        fail(f"the package is missing folders: {missing_dirs}")
    if extra_dirs:
        fail(f"the package holds unexpected folders: {extra_dirs}")

    top_level = sorted(entry.name for entry in package_dir.iterdir())
    if top_level != sorted(TOP_LEVEL):
        fail(f"the package top level is {top_level}, expected {sorted(TOP_LEVEL)}")

    binary = package_dir / BINARY_NAME
    if not binary.is_file() or binary.stat().st_size == 0:
        fail(f"{BINARY_NAME} is missing or empty")

    payload = package_dir / "Bin"
    payload_entries = sorted(entry.name for entry in payload.iterdir())
    if payload_entries != sorted(BIN_ENTRIES):
        fail(
            f"Bin/ entries are {payload_entries}, expected {sorted(BIN_ENTRIES)}"
        )

    data = package_dir / "Data"
    data_entries = sorted(entry.name for entry in data.iterdir())
    if data_entries != sorted(DATA_ENTRIES):
        fail(f"Data/ entries are {data_entries}, expected {sorted(DATA_ENTRIES)}")
    for name in DATA_DIRS:
        if not (data / name).is_dir() or (data / name).is_symlink():
            fail(f"Data/{name} is not a directory")
    # A fresh settings file is zero bytes: no BOM and no newline are written into it.
    if (data / "settings.toml").read_bytes() != b"":
        fail("Data/settings.toml must be empty (no BOM, no newline)")

    for name in DOCUMENTS:
        target = package_dir / name
        if target.read_bytes() != (ROOT / name).read_bytes():
            fail(
                f"{name} bytes differ from the repository copy "
                "(copying must not rewrite BOM or line endings)"
            )
    license_text = read_text(package_dir / "LICENSE.md")
    for needle in LICENSE_TEXTS:
        if needle not in license_text:
            fail(f"LICENSE.md does not contain {needle!r}")

    pdfium_hash = sha256_file(payload / PDFIUM_NAME)
    pinned = parse_pdfium_pin()
    if pdfium_hash != pinned and not allow_untested_pdfium:
        fail(
            f"Bin/{PDFIUM_NAME} sha256 {pdfium_hash} does not match "
            f"packaging/windows/pdfium.sha256 ({pinned})"
        )
    return pdfium_hash


def write_zip(package_dir: Path, output: Path) -> None:
    """Write a reproducible zip: sorted names, fixed time, fixed create system and modes."""
    files, directories, odd = scan_tree(package_dir)
    if odd:
        fail(f"cannot archive symlinks or special files: {sorted(odd)[:20]}")
    entries: list[tuple[str, bool]] = [("", True)]
    entries.extend((relative, True) for relative in sorted(directories))
    entries.extend((relative, False) for relative in sorted(files))
    entries.sort(key=lambda item: item[0])
    name = package_dir.name
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(
        output, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
    ) as archive:
        for relative, is_directory in entries:
            if is_directory:
                member = f"{name}/{relative}/" if relative else f"{name}/"
                info = zipfile.ZipInfo(member, date_time=FIXED_ZIP_TIME)
                info.create_system = 3
                info.external_attr = ((stat.S_IFDIR | 0o755) << 16) | 0x10
                info.compress_type = zipfile.ZIP_STORED
                archive.writestr(info, b"")
            else:
                member = f"{name}/{relative}"
                info = zipfile.ZipInfo(member, date_time=FIXED_ZIP_TIME)
                info.create_system = 3
                mode = (
                    0o755
                    if relative in (BINARY_NAME, "Bin/" + PDFIUM_NAME)
                    else 0o644
                )
                info.external_attr = (stat.S_IFREG | mode) << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                archive.writestr(
                    info,
                    (package_dir / relative).read_bytes(),
                    compress_type=zipfile.ZIP_DEFLATED,
                    compresslevel=9,
                )


def verify_archive(
    archive_path: Path,
    version: str,
    checksum_path: Path | None = None,
    expected_root: Path | None = None,
    allow_untested_pdfium: bool = False,
) -> None:
    """Verify the `.sha256` file, every archive member and the extracted portable layout."""
    if not archive_path.is_file():
        fail(f"the archive {archive_path} is missing")
    checksum_path = (
        checksum_path
        if checksum_path is not None
        else archive_path.with_name(archive_path.name + ".sha256")
    )
    if not checksum_path.is_file():
        fail(f"the checksum file {checksum_path} is missing")
    digest = sha256_file(archive_path)
    expected_checksum = f"{digest}  {archive_path.name}\n".encode("ascii")
    actual_checksum = checksum_path.read_bytes()
    if actual_checksum != expected_checksum:
        fail(
            f"{checksum_path} does not match the archive (expected ASCII "
            f"'{digest}  {archive_path.name}' followed by LF, without a BOM or CRLF)"
        )

    name = package_name(version)
    expected_files = {"{}/{}".format(name, relative) for relative in expected_relative_files()}
    expected_dirs = {"{}/".format(name)} | {
        "{}/{}/".format(name, relative) for relative in expected_relative_dirs()
    }

    with zipfile.ZipFile(archive_path) as archive:
        infos = archive.infolist()
        names = [info.filename for info in infos]
        if len(set(names)) != len(names):
            fail("the archive contains duplicate member names")
        if names != sorted(names):
            fail("the archive members are not in sorted order (not reproducible)")
        actual_files: set[str] = set()
        actual_dirs: set[str] = set()
        for info in infos:
            member = info.filename
            if "\\" in member or member.startswith("/") or ":" in member.split("/", 1)[0]:
                fail(f"unsafe archive member name {member!r}")
            parts = member.rstrip("/").split("/")
            if any(part in ("", ".", "..") for part in parts):
                fail(f"unsafe archive member name {member!r}")
            if not (member.startswith(name + "/") or member == name + "/"):
                fail(f"archive member {member!r} is outside {name}/")
            if info.date_time != FIXED_ZIP_TIME or info.create_system != 3:
                fail(f"archive member {member!r} is not reproducibly stamped")
            if member.endswith("/"):
                actual_dirs.add(member)
                if member not in expected_dirs:
                    fail(f"unexpected archive folder {member!r}")
            else:
                actual_files.add(member)
                if member not in expected_files:
                    fail(f"unexpected archive file {member!r}")
        if actual_files != expected_files:
            fail(
                "archive files are incomplete or unexpected: missing "
                f"{sorted(expected_files - actual_files)}, extra "
                f"{sorted(actual_files - expected_files)}"
            )
        if actual_dirs != expected_dirs:
            fail(
                "archive folders are incomplete or unexpected: missing "
                f"{sorted(expected_dirs - actual_dirs)}, extra "
                f"{sorted(actual_dirs - expected_dirs)}"
            )

        with tempfile.TemporaryDirectory(prefix="regolith-windows-verify-") as temp:
            extracted = Path(temp) / name
            extracted.mkdir()
            for info in infos:
                relative = info.filename[len(name) :].strip("/")
                if info.is_dir():
                    target = (
                        extracted / Path(*relative.split("/")) if relative else extracted
                    )
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    target = extracted / Path(*relative.split("/"))
                    target.parent.mkdir(parents=True, exist_ok=True)
                    with archive.open(info, "r") as source, target.open("wb") as dest:
                        shutil.copyfileobj(source, dest)
                    if expected_root is not None:
                        staged = expected_root / Path(*relative.split("/"))
                        if not staged.is_file() or target.read_bytes() != staged.read_bytes():
                            fail(
                                f"archive member {info.filename} differs from the staged file"
                            )
            verify_layout(
                extracted,
                version,
                allow_untested_pdfium=allow_untested_pdfium,
            )


def stage_package(
    bin_dir: Path,
    version: str,
    pdfium_path: Path,
    output: Path,
) -> None:
    validate_version(version)
    validate_documents()
    icons = check_icons_present()
    allow_untested = os.environ.get("REGOLITH_PDFIUM_UNTESTED") == "1"
    if not bin_dir.is_dir():
        fail(f"binary directory {bin_dir} does not exist")
    binary_source = bin_dir / "regolith.exe"
    if not binary_source.is_file():
        fail(f"expected the built executable {binary_source}")
    validate_pdfium(pdfium_path, allow_untested)

    keep = os.environ.get("REGOLITH_WINDOWS_KEEP") == "1"
    stage_root = Path(tempfile.mkdtemp(prefix="regolith-windows-release-"))
    package_dir = stage_root / package_name(version)
    try:
        package_dir.mkdir()
        shutil.copyfile(binary_source, package_dir / BINARY_NAME)
        for name in DOCUMENTS:
            shutil.copyfile(ROOT / name, package_dir / name)
        (package_dir / "Bin").mkdir()
        shutil.copyfile(pdfium_path, package_dir / "Bin" / PDFIUM_NAME)
        for relative, source in icons.items():
            target = package_dir / "Bin" / "share" / "icons" / Path(*relative.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
        data = package_dir / "Data"
        data.mkdir()
        for name in DATA_DIRS:
            (data / name).mkdir()
        (data / "settings.toml").write_bytes(b"")

        verify_layout(package_dir, version, allow_untested_pdfium=allow_untested)
        write_zip(package_dir, output)
        checksum_path = output.with_name(output.name + ".sha256")
        checksum_path.write_bytes(
            f"{sha256_file(output)}  {output.name}\n".encode("ascii")
        )
        verify_archive(
            output,
            version,
            checksum_path=checksum_path,
            expected_root=package_dir,
            allow_untested_pdfium=allow_untested,
        )
        print(f"wrote {output}")
        print(f"wrote {checksum_path}")
    finally:
        if keep:
            print(f"kept staging directory at {package_dir}")
        else:
            shutil.rmtree(stage_root, ignore_errors=True)


def usage() -> None:
    print(
        "Usage:\n"
        "  package_release.py BIN_DIR VERSION [OUTPUT.zip]\n"
        "  package_release.py --verify ARCHIVE.zip --version VERSION\n"
        "Environment: REGOLITH_PDFIUM_LIB, REGOLITH_PDFIUM_LICENSE, "
        "REGOLITH_PDFIUM_UNTESTED, REGOLITH_WINDOWS_KEEP",
        file=sys.stderr,
    )


def main(argv: list[str]) -> int:
    if not argv:
        usage()
        return 2
    try:
        if argv[0] == "--verify":
            archive: str | None = None
            version: str | None = None
            rest = argv[1:]
            index = 0
            while index < len(rest):
                if rest[index] == "--version":
                    if index + 1 >= len(rest):
                        usage()
                        return 2
                    version = rest[index + 1]
                    index += 2
                elif archive is None:
                    archive = rest[index]
                    index += 1
                else:
                    usage()
                    return 2
            if archive is None or version is None:
                usage()
                return 2
            validate_version(version)
            validate_documents()
            verify_archive(Path(archive), version)
            print(f"verified {archive}")
            return 0
        if len(argv) not in (2, 3):
            usage()
            return 2
        bin_dir = Path(argv[0])
        version = argv[1]
        validate_version(version)
        output = Path(argv[2]) if len(argv) == 3 else default_output(version)
        if not output.is_absolute():
            output = Path.cwd() / output
        pdfium_override = os.environ.get("REGOLITH_PDFIUM_LIB")
        pdfium_path = (
            Path(pdfium_override) if pdfium_override else bin_dir / PDFIUM_NAME
        )
        stage_package(bin_dir, version, pdfium_path, output)
        return 0
    except ReleaseError as error:
        print(f"package_release.py: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
