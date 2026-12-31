#!/usr/bin/env python3
"""Check the Linux packaging files against the icon generator and the licence files (3.7, DOD-9).

    python3 packaging/linux/check_packages.py

Standard library only. This checks the deliverables, not a built package: no cargo, dpkg-deb,
rpmbuild, appimagetool or nix is required. The generated icons only have to be named, because they
are not committed; the third-party notices live in `LICENSE.md` and carry a Cargo.lock stamp. The
exact icon sizes are read from scripts/gen_icons.py itself.
"""

from __future__ import annotations

import hashlib
import importlib.util
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
LINUX = ROOT / "packaging" / "linux"

SCRIPTS = ("build_deb.sh", "appimage.sh", "tarball.sh", "flake.nix", "regolith.spec")
ALL_FILES = SCRIPTS + (
    "appimage_release.sh",
    "ci_release.sh",
    "check_packages.py",
    "regolith.desktop",
    "README.md",
)

# SIZES=(...), sizes = [ ... ], `for size in ...` and iconSizes = [ ... ] in the deliverables.
SIZE_DECL = re.compile(
    r"(?:SIZES|sizes|iconSizes|for size in)\s*=?\s*\(?\[?\s*([0-9]+(?:[\s,]+[0-9]+)*)"
)

# File names the packages must mention. LICENSE.md and the component licence files also have to
# exist in the repository; libpdfium.so is supplied by the packager.
LICENSE_NAMES = (
    "LICENSE.md",
    "LICENSE-CommitMono.txt",
    "PDFIUM-LICENSE.txt",
    "libpdfium.so",
)
LICENSE_SOURCES = {
    "LICENSE.md": ROOT / "LICENSE.md",
    "LICENSE-CommitMono.txt": ROOT / "crates" / "app-ui" / "assets" / "fonts" / "LICENSE-CommitMono.txt",
    "PDFIUM-LICENSE.txt": ROOT / "fixtures" / "pdf-corpus" / "PDFIUM-LICENSE.txt",
}

results: list[tuple[bool, str]] = []


def check(ok: bool, message: str) -> None:
    results.append((ok, message))
    print(("PASS" if ok else "FAIL") + ": " + message)


def read(path: pathlib.Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except OSError:
        return ""


def load_generator():
    """Import scripts/gen_icons.py so the sizes and names come from the generator, not a guess."""
    path = ROOT / "scripts" / "gen_icons.py"
    spec = importlib.util.spec_from_file_location("regolith_gen_icons", path)
    if spec is None or spec.loader is None:
        return None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def declared_sizes(text: str) -> set[int]:
    found: set[int] = set()
    for match in SIZE_DECL.finditer(text):
        found.update(int(number) for number in re.findall(r"\d+", match.group(1)))
    return found


def desktop_field(text: str, key: str) -> str | None:
    for line in text.splitlines():
        if line.startswith(key + "="):
            return line.split("=", 1)[1].strip()
    return None


def main() -> int:
    for name in ALL_FILES:
        check((LINUX / name).is_file(), f"packaging/linux/{name} exists")

    generator = load_generator()
    if generator is None:
        check(False, "scripts/gen_icons.py can be imported")
        return finish()

    # Where the generator writes; also the layout the packages must install.
    expected = generator.outputs(LINUX / "icons")
    scalable = generator.scalable_path(LINUX / "icons")
    sizes = set(generator.SIZES)
    check(bool(sizes) and len(sizes) == len(generator.SIZES), "the generator declares unique PNG sizes")
    check(sizes == {size for size, _ in expected}, "gen_icons.outputs() covers its SIZES")
    check(
        all(
            path.name == generator.NAME + ".png"
            and path.parent.name == "apps"
            and path.parent.parent.name == f"{size}x{size}"
            and path.parent.parent.parent.name == "hicolor"
            for size, path in expected
        ),
        "the generated PNG paths are hicolor/<size>x<size>/apps/regolith.png",
    )
    check(
        scalable.name == generator.NAME + ".svg"
        and scalable.parent.name == "apps"
        and scalable.parent.parent.name == "scalable"
        and scalable.parent.parent.parent.name == "hicolor",
        "the generated scalable icon is hicolor/scalable/apps/regolith.svg",
    )
    check((ROOT / generator.SOURCE).is_file(), f"icon source {generator.SOURCE} exists")

    desktop = read(LINUX / "regolith.desktop")
    check(desktop_field(desktop, "Type") == "Application", "desktop entry is an Application")
    check(desktop_field(desktop, "Icon") == generator.NAME, "desktop entry Icon matches gen_icons.NAME")
    check(desktop_field(desktop, "Exec") == "regolith %F", "desktop entry launches regolith with files")

    # Every packaging file that lists sizes must list exactly the generator's sizes, no more and no fewer.
    for name in SCRIPTS:
        text = read(LINUX / name)
        found = declared_sizes(text)
        check(found == sizes, f"{name} icon sizes match gen_icons.SIZES {sorted(sizes)} (found {sorted(found)})")
        check("hicolor" in text, f"{name} installs the icons")
        # The tarball ships no desktop entry: its layout is exactly Regolith, README.md, LICENSE.md,
        # DEPENDENCIES.md, Bin/ and Data/, with icons under Bin/share/icons (owner, 2026-12-28).
        if name != "tarball.sh":
            check("regolith.desktop" in text, f"{name} installs the desktop entry")

    for name, needles in {
        "build_deb.sh": ("set -euo pipefail", "DEBIAN/control", "Architecture:", "dpkg-deb", "/usr/bin/regolith"),
        "regolith.spec": ("%build", "%install", "%files", "License:", "libpdfium.so"),
        "appimage.sh": ("set -euo pipefail", "AppRun", "appimagetool", "usr/share/icons/hicolor"),
        "tarball.sh": ("set -euo pipefail", "tar ", "libpdfium.so", "share/icons/hicolor"),
        "flake.nix": ("devShells", "packages", "buildRustPackage", "cargoLock", "--features", "window"),
    }.items():
        text = read(LINUX / name)
        for needle in needles:
            check(needle in text, f"{name} contains {needle!r}")

    tarball = read(LINUX / "tarball.sh")
    check(
        '"$STAGE/$PKG/Regolith"' in tarball
        and '"$STAGE/$PKG/Bin/libpdfium.so"' in tarball,
        "tarball.sh puts the binary at the top level and libpdfium.so under Bin/",
    )
    check(
        '"$STAGE/$PKG/LICENSE.md"' in tarball
        and '"$STAGE/$PKG/README.md"' in tarball
        and '"$STAGE/$PKG/DEPENDENCIES.md"' in tarball
        and '"$STAGE/$PKG/Data/settings.toml"' in tarball
        and '"$STAGE/$PKG/Data/Logs"' in tarball
        and '"$STAGE/$PKG/Data/Models"' in tarball
        and '"$STAGE/$PKG/Data/Cache"' in tarball
        and '"$STAGE/$PKG/Data/State"' in tarball,
        "tarball.sh keeps the three documents at the top level and the runtime data under Data/",
    )
    check(
        '"$top" == "Bin DEPENDENCIES.md Data LICENSE.md README.md Regolith "' in tarball,
        "tarball.sh validates exactly six top-level items: Regolith, README.md, LICENSE.md, DEPENDENCIES.md, Bin/ and Data/",
    )
    license_md = read(ROOT / "LICENSE.md")
    check(
        (ROOT / "LICENSE.md").is_file()
        and "GNU Affero General Public License" in license_md
        and "PDFium" in license_md
        and "CommitMono" in license_md
        and "GENERATED THIRD-PARTY NOTICES" in license_md
        and "Third-party notices" in license_md,
        "the repository LICENSE.md combines the AGPL, PDFium and CommitMono licences with the third-party notices",
    )
    lock_path = ROOT / "Cargo.lock"
    lock_stamp = hashlib.sha256(lock_path.read_bytes()).hexdigest() if lock_path.is_file() else ""
    check(
        bool(lock_stamp) and f"Cargo.lock sha256: {lock_stamp}" in license_md,
        "the repository LICENSE.md carries the current Cargo.lock sha256 stamp",
    )
    appimage = read(LINUX / "appimage.sh")
    check(
        '"$APPDIR/regolith.desktop"' in appimage,
        "appimage.sh puts the desktop entry at the AppDir root for appimagetool",
    )
    check(
        '"$APPDIR/regolith.png"' in appimage,
        "appimage.sh puts the Icon= PNG at the AppDir root for appimagetool",
    )
    check(
        "REGOLITH_DATA_DIR" in appimage and 'Data"' in appimage,
        "AppRun points REGOLITH_DATA_DIR at the Data folder beside the AppImage",
    )
    check(
        'XDG_DATA_HOME' in appimage
        and 'applications' in appimage
        and 'regolith.desktop' in appimage
        and 'Icon=regolith' in appimage
        and '"$HERE/usr/share/applications/regolith.desktop"' in appimage,
        "AppRun registers the shipped usr/share/applications/regolith.desktop with Icon=regolith under XDG_DATA_HOME/applications",
    )
    check(
        'icons/hicolor' in appimage
        and '${size}x${size}/apps/regolith.png' in appimage
        and 'scalable/apps/regolith.svg' in appimage,
        "AppRun installs the hicolor PNGs and scalable icon under XDG_DATA_HOME/icons/hicolor",
    )
    check(
        'appimage_desktop_exec_quote' in appimage
        and 'Exec=%s %%F' in appimage
        and '%%' in appimage,
        "AppRun rewrites Exec= with the quoted absolute AppImage path and %F",
    )
    check(
        'cmp -s' in appimage and 'tmp.$$' in appimage and 'mv -f' in appimage,
        "AppRun writes the desktop entry and icons atomically and skips unchanged files",
    )
    window_rs = read(ROOT / "crates" / "app-ui" / "src" / "window.rs")
    check(
        (LINUX / "regolith.desktop").name == generator.NAME + ".desktop"
        and re.search(r'app_id:\s*Some\("' + re.escape(generator.NAME) + r'"\.to_string\(\)\)', window_rs) is not None,
        "the window app_id matches the desktop entry basename regolith.desktop",
    )
    check(
        "APPIMAGETOOL_RUNTIME_FILE" in appimage and "--runtime-file" in appimage,
        "appimage.sh passes the pinned runtime file to appimagetool with --runtime-file",
    )
    check(
        'OUT="${3:-$PWD/Regolith.AppImage}"' in appimage,
        "appimage.sh defaults to ./Regolith.AppImage",
    )
    appimage_release = read(LINUX / "appimage_release.sh")
    check(
        "appimage.sh" in appimage_release
        and 'PKG="Regolith-${VERSION}-${ARCH}-AppImage"' in appimage_release
        and 'APPIMG="Regolith.AppImage"' in appimage_release
        and "$PKG/Data/Logs" in appimage_release
        and "settings.toml" in appimage_release,
        "appimage_release.sh packages the AppImage with Data/ and the docs beside it",
    )
    check(
        'releases/AppImage/$VERSION' in appimage_release and '.zip}"' in appimage_release,
        "appimage_release.sh defaults to releases/AppImage/<version>/ and a .zip archive",
    )
    tarball = read(LINUX / "tarball.sh")
    check(
        'PKG="Regolith-${VERSION}-${ARCH}-Tarball"' in tarball
        and 'releases/Tarball/$VERSION' in tarball,
        "tarball.sh defaults to releases/Tarball/<version>/ and names the folder and archive -Tarball",
    )
    ci_release = read(LINUX / "ci_release.sh")
    for needle in (
        "set -euo pipefail",
        'VERSION_ID:-}" == "22.04"',
        "REGOLITH_RUSTUP_SHA256",
        "REGOLITH_PDFIUM_TGZ_SHA256",
        "REGOLITH_APPIMAGETOOL_URL",
        "REGOLITH_APPIMAGETOOL_SHA256",
        "REGOLITH_APPIMAGE_RUNTIME_URL",
        "REGOLITH_APPIMAGE_RUNTIME_SHA256",
        "APPIMAGETOOL_RUNTIME_FILE",
        "GLIBC_",
        "scripts/gen_icons.py",
        "FORMAT",
        "tarball|appimage",
        "RELEASE_VERSION",
        "packaging/linux/tarball.sh",
        "packaging/linux/appimage_release.sh",
        '[[ "$FORMAT" == "appimage" ]]',
        '[[ "$FORMAT" == "tarball" ]]',
    ):
        check(needle in ci_release, f"ci_release.sh contains {needle!r}")
    check(
        "scripts/release_smoke.py" not in ci_release
        and "APPIMAGE_EXTRACT_AND_RUN" not in ci_release,
        "ci_release.sh builds one channel only; artifact smokes run in the per-channel test jobs",
    )
    linux_readme = read(LINUX / "README.md")
    for needle in (
        "tarball_build",
        "tarball_tests",
        "appimage_build",
        "appimage_tests",
        "windows_tests",
        "five concurrent artifact-test shard jobs",
        "scripts/artifact_suite.py",
        "--shards 5 --shard",
        "scripts/appimage_smoke.py",
        "scripts/windows_runtime_smoke.py",
    ):
        check(needle in linux_readme, f"packaging/linux/README.md documents {needle!r}")

    # The version is written once, in Cargo.toml; the recipes that repeat it must agree.
    version = re.search(r'^version = "([^"]+)"', read(ROOT / "Cargo.toml"), re.MULTILINE)
    version = version.group(1) if version else "?"
    for name, pattern in {
        "flake.nix": r'version = "(\d+\.\d+\.\d+)"',
        "regolith.spec": r"^Version:\s+(\S+)",
        "README.md": r"[Rr]egolith[-_](\d+\.\d+\.\d+)",
    }.items():
        named = set(re.findall(pattern, read(LINUX / name), re.MULTILINE))
        check(named == {version}, f"{name} names version {version} (found {sorted(named)})")

    for name in SCRIPTS:
        text = read(LINUX / name)
        check("Cargo.lock sha256" in text, f"{name} refuses notices made for another Cargo.lock")
    for name in ("build_deb.sh", "tarball.sh", "appimage.sh"):
        check("pdfium.sha256" in read(LINUX / name), f"{name} checks PDFium against pdfium.sha256")
    pinned = [line.split() for line in read(LINUX / "pdfium.sha256").splitlines() if line and line[0] != "#"]
    check(
        len(pinned) == 1 and len(pinned[0][0]) == 64 and pinned[0][1] == "libpdfium.so",
        "pdfium.sha256 pins one library",
    )
    check(os.access(LINUX / "build_deb.sh", os.X_OK), "build_deb.sh is executable")
    check(os.access(LINUX / "appimage.sh", os.X_OK), "appimage.sh is executable")
    check(os.access(LINUX / "appimage_release.sh", os.X_OK), "appimage_release.sh is executable")
    check(os.access(LINUX / "ci_release.sh", os.X_OK), "ci_release.sh is executable")
    check(os.access(LINUX / "tarball.sh", os.X_OK), "tarball.sh is executable")

    # Licences and the PDFium library have to be named by the packaging files, not assumed.
    all_text = "\n".join(read(LINUX / name) for name in ALL_FILES)
    for name in LICENSE_NAMES:
        check(name in all_text, f"packaging files name {name}")
    for name, path in LICENSE_SOURCES.items():
        check(path.is_file(), f"licence source {path.relative_to(ROOT)} exists")
    notices_script = read(ROOT / "scripts" / "gen_notices.py")
    check(
        "LICENSE.md" in notices_script and "Cargo.lock sha256" in notices_script,
        "scripts/gen_notices.py writes the notices and Cargo.lock stamp into LICENSE.md",
    )
    pdfium_backend = read(ROOT / "crates" / "pdf-core" / "src" / "pdfium_backend.rs")
    check("REGOLITH_PDFIUM" in pdfium_backend and "libpdfium.so" in pdfium_backend,
          "the loader uses REGOLITH_PDFIUM and libpdfium.so as documented")
    check("REGOLITH_PDFIUM" in read(LINUX / "appimage.sh"), "AppRun exports REGOLITH_PDFIUM")
    check("REGOLITH_PDFIUM" in read(LINUX / "flake.nix"), "the flake documents REGOLITH_PDFIUM")

    windows_check = ROOT / "packaging" / "windows" / "check_packages.py"
    if windows_check.is_file():
        windows_run = subprocess.run(
            [sys.executable, str(windows_check)],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        check(
            windows_run.returncode == 0,
            "packaging/windows/check_packages.py passes (Windows packaging and release workflow)",
        )
        if windows_run.returncode != 0:
            print(windows_run.stdout)
            print(windows_run.stderr, file=sys.stderr)
    else:
        check(False, "packaging/windows/check_packages.py exists")

    return finish()


def finish() -> int:
    passed = sum(ok for ok, _ in results)
    failed = len(results) - passed
    print(f"\n{passed} checks passed, {failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
