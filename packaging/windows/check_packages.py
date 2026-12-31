#!/usr/bin/env python3
"""Static checks for the Windows release packaging and workflow (no Rust or Windows needed).

    python3 packaging/windows/check_packages.py
    python3 packaging/windows/check_packages.py --print-version

Standard library only. `--print-version` runs the same checks, prints only the validated workspace
version on stdout (diagnostics go to stderr), and is what the Windows release job calls. The script
reads every text file with a BOM- and CRLF-tolerant decoder and never rewrites the repository.
"""

from __future__ import annotations

import hashlib
import importlib.util
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
WINDOWS = Path(__file__).resolve().parent
RELEASE_WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"
CI_WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"

# The pinned inputs the Windows release job downloads. These were verified against the
# pdfium-binaries chromium/8193 release: the archive SHA-256 and the extracted bin/pdfium.dll
# SHA-256 (the latter is also packaging/windows/pdfium.sha256).
EXPECTED_PDFIUM_URL = (
    "https://github.com/bblanchon/pdfium-binaries/releases/download/"
    "chromium/8193/pdfium-win-x64.tgz"
)
EXPECTED_PDFIUM_TGZ_SHA256 = "7af887b8d1644395b5b2f536c67e58c8901e6cd5d3ae78b6d1aa94e6cb92017f"
EXPECTED_PDFIUM_DLL_SHA256 = "c77f05e64e9f096bf2f1259cb0223510463c895232e4aa4eca210a4f5c972341"

PINNED_ACTIONS = {
    "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    "dtolnay/rust-toolchain@be52e43a62bf64eb2a436df752ae83cd2f34e88b",
    "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
    "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
    "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333",
    "softprops/action-gh-release@4b16ca36ffa01f3b44351ceb81325d21f48602d5",
}

LICENSE_TEXTS = (
    "The GNU Affero General Public License",
    "PDFium (BSD-3-Clause and Apache-2.0)",
    "CommitMono (SIL Open Font License 1.1)",
    "Third-party notices",
)

PRINT_VERSION_ONLY = "--print-version" in sys.argv[1:]
results: list[tuple[bool, str]] = []


def check(ok: bool, message: str) -> None:
    results.append((bool(ok), message))
    if not ok:
        stream = sys.stderr if PRINT_VERSION_ONLY else sys.stdout
        print(f"FAIL: {message}", file=stream)
    elif not PRINT_VERSION_ONLY:
        print(f"PASS: {message}")


def read_text(path: Path) -> str:
    try:
        return (
            path.read_text(encoding="utf-8-sig")
            .replace("\r\n", "\n")
            .replace("\r", "\n")
        )
    except OSError:
        return ""


def load_module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        return None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def job_block(workflow: str, job_id: str) -> str:
    match = re.search(rf"(?m)^  {re.escape(job_id)}:\s*$", workflow)
    if not match:
        return ""
    rest = workflow[match.end() :]
    next_job = re.search(r"(?m)^  [A-Za-z0-9_-]+:\s*$", rest)
    end = match.end() + (next_job.start() if next_job else len(rest))
    return workflow[match.start() : end]


def validate_workspace_version() -> str | None:
    cargo = read_text(ROOT / "Cargo.toml")
    match = re.search(r'^version = "([^"]+)"', cargo, re.MULTILINE)
    if not match:
        check(False, "Cargo.toml has a workspace version")
        return None
    version = match.group(1)
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        check(False, f"Cargo.toml workspace version {version!r} is MAJOR.MINOR.PATCH")
        return None
    check(True, f"Cargo.toml workspace version is {version}")

    lock = read_text(ROOT / "Cargo.lock")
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
    check(
        bool(workspace) and not mismatches,
        f"every Cargo.lock workspace entry is version {version} "
        f"(found {len(workspace)}, mismatched {mismatches[:5]})",
    )

    stamp = hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest()
    license_text = read_text(ROOT / "LICENSE.md")
    check(
        f"Cargo.lock sha256: {stamp}" in license_text,
        "LICENSE.md third-party notices carry the current Cargo.lock sha256 stamp",
    )
    return version


def check_docs() -> None:
    license_text = read_text(ROOT / "LICENSE.md")
    for needle in LICENSE_TEXTS:
        check(needle in license_text, f"LICENSE.md contains {needle!r}")
    for relative in (
        "README.md",
        "LICENSE.md",
        "DEPENDENCIES.md",
        "fixtures/pdf-corpus/PDFIUM-LICENSE.txt",
        "crates/app-ui/assets/fonts/LICENSE-CommitMono.txt",
    ):
        check((ROOT / relative).is_file(), f"required release input {relative} exists")


def check_icons() -> tuple[set[int], object | None]:
    generator = load_module("regolith_gen_icons_check", ROOT / "scripts" / "gen_icons.py")
    if generator is None:
        check(False, "scripts/gen_icons.py can be imported")
        return set(), None
    sizes = set(generator.SIZES)
    check(
        bool(sizes) and len(sizes) == len(generator.SIZES),
        "scripts/gen_icons.py declares unique icon sizes",
    )
    outputs = generator.outputs(WINDOWS.parent / "linux" / "icons")
    check(
        sizes == {size for size, _ in outputs},
        "scripts/gen_icons.py outputs cover its declared sizes",
    )
    check(
        all(
            path.name == generator.NAME + ".png"
            and path.parent.name == "apps"
            and path.parent.parent.name == f"{size}x{size}"
            and path.parent.parent.parent.name == "hicolor"
            for size, path in outputs
        ),
        "generated PNG paths are hicolor/<size>x<size>/apps/regolith.png",
    )
    scalable = generator.scalable_path(WINDOWS.parent / "linux" / "icons")
    check(
        scalable.name == generator.NAME + ".svg"
        and scalable.parent.name == "apps"
        and scalable.parent.parent.name == "scalable"
        and scalable.parent.parent.parent.name == "hicolor",
        "generated scalable icon is hicolor/scalable/apps/regolith.svg",
    )
    check((ROOT / generator.SOURCE).is_file(), f"icon source {generator.SOURCE} exists")
    return sizes, generator


def check_package_script(sizes: set[int]) -> None:
    path = WINDOWS / "package_release.py"
    if not path.is_file():
        check(False, "packaging/windows/package_release.py exists")
        return
    package = load_module("regolith_windows_package_release_check", path)
    if package is None:
        check(False, "packaging/windows/package_release.py can be imported")
        return
    check(package.ARCH == "x86_64", "the Windows package architecture is x86_64")
    check(package.BINARY_NAME == "Regolith.exe", "the Windows binary is named Regolith.exe")
    check(
        package.PDFIUM_NAME == "pdfium.dll",
        "the Windows PDFium library is named pdfium.dll (the libloading name)",
    )
    check(
        set(package.TOP_LEVEL)
        == {"Bin", "DEPENDENCIES.md", "Data", "LICENSE.md", "README.md", "Regolith.exe"},
        "the package top level is exactly the six portable items with Regolith.exe",
    )
    check(
        set(package.BIN_ENTRIES) == {"pdfium.dll", "share"},
        "Bin/ holds exactly pdfium.dll and share/",
    )
    check(
        set(package.DATA_ENTRIES) == {"Cache", "Logs", "Models", "State", "settings.toml"},
        "Data/ holds exactly Cache, Logs, Models, State and settings.toml",
    )
    version_match = re.search(r'^version = "([^"]+)"', read_text(ROOT / "Cargo.toml"), re.MULTILINE)
    version = version_match.group(1) if version_match else "0.0.0"
    check(
        package.package_name(version) == f"Regolith-{version}-x86_64-Windows",
        "the staged folder is Regolith-<version>-x86_64-Windows/",
    )
    check(
        package.archive_name(version) == f"Regolith-{version}-x86_64-Windows.zip",
        "the archive is Regolith-<version>-x86_64-Windows.zip",
    )
    check(
        package.default_output(version)
        == ROOT / "releases" / "Windows" / version / f"Regolith-{version}-x86_64-Windows.zip",
        "the default output is releases/Windows/<version>/Regolith-<version>-x86_64-Windows.zip",
    )
    expected_files = package.expected_relative_files()
    check(
        {"Regolith.exe", "README.md", "LICENSE.md", "DEPENDENCIES.md", "Bin/pdfium.dll",
         "Data/settings.toml"} <= expected_files,
        "the expected file set contains the executable, docs, PDFium and settings.toml",
    )
    check(
        all(
            f"Bin/share/icons/hicolor/{size}x{size}/apps/regolith.png" in expected_files
            for size in sizes
        ),
        "the expected file set contains every generated PNG size under Bin/share/icons",
    )
    check(
        "Bin/share/icons/hicolor/scalable/apps/regolith.svg" in expected_files,
        "the expected file set contains the scalable icon under Bin/share/icons",
    )
    expected_dirs = package.expected_relative_dirs()
    check(
        all(f"Data/{name}" in expected_dirs for name in ("Cache", "Logs", "Models", "State")),
        "the expected folder set contains the fresh Data/ skeleton",
    )
    for function in (
        "stage_package",
        "write_zip",
        "verify_layout",
        "verify_archive",
        "parse_pdfium_pin",
        "validate_version",
        "validate_documents",
    ):
        check(callable(getattr(package, function, None)), f"package_release.py defines {function}()")

    text = read_text(path)
    for needle in (
        "utf-8-sig",
        "zipfile.ZipInfo",
        "FIXED_ZIP_TIME",
        "create_system",
        "Cargo.lock sha256:",
        "settings.toml",
        "sha256_file",
        ".sha256",
        "REGOLITH_PDFIUM_UNTESTED",
        "REGOLITH_PDFIUM_LICENSE",
        "REGOLITH_WINDOWS_KEEP",
        "releases",
        "Windows",
    ):
        check(needle in text, f"package_release.py contains {needle!r}")

    try:
        pin = package.parse_pdfium_pin()
    except Exception as error:  # noqa: BLE001 - report the static check failure plainly
        check(False, f"packaging/windows/pdfium.sha256 parses: {error}")
        pin = None
    check(
        pin == EXPECTED_PDFIUM_DLL_SHA256,
        f"packaging/windows/pdfium.sha256 pins pdfium.dll at {EXPECTED_PDFIUM_DLL_SHA256}",
    )
    pin_lines = [
        line.strip()
        for line in read_text(WINDOWS / "pdfium.sha256").splitlines()
        if line.strip() and not line.strip().startswith("#")
    ]
    check(
        len(pin_lines) == 1
        and len(pin_lines[0].split()) == 2
        and pin_lines[0].split()[1] == "pdfium.dll"
        and bool(re.fullmatch(r"[0-9a-f]{64}", pin_lines[0].split()[0])),
        "pdfium.sha256 has one '<64 lowercase hex>  pdfium.dll' line",
    )


def check_windows_readme(version: str | None) -> None:
    path = WINDOWS / "README.md"
    text = read_text(path)
    check(bool(text), "packaging/windows/README.md exists and is not empty")
    for needle in (
        "Regolith-<version>-x86_64-Windows.zip",
        "releases/Windows/<version>/",
        "Regolith.exe",
        "Bin/pdfium.dll",
        "Bin/share/icons/hicolor",
        "Data/",
        "settings.toml",
        "package_release.py",
        "scripts/gen_icons.py",
        "ImageMagick",
        "windows-latest",
        "windows-<version>",
        "publish_release",
        "platforms",
        "BOM",
        "CRLF",
        "pdfium.sha256",
        "windows_build",
        "windows_tests",
        "shard: [0, 1, 2, 3, 4]",
        "scripts/windows_runtime_smoke.py",
        "--shards 5 --shard",
        "Logs/windows-runtime",
        "real-window",
    ):
        check(needle in text, f"packaging/windows/README.md documents {needle!r}")
    if version:
        named = set(re.findall(r"Regolith-(\d+\.\d+\.\d+)", text))
        check(
            named == {version},
            f"packaging/windows/README.md example versions match {version} (found {sorted(named)})",
        )


def check_release_workflow() -> None:
    path = RELEASE_WORKFLOW
    check(path.is_file(), ".github/workflows/release.yml exists")
    workflow = read_text(path)
    if not workflow:
        return

    on_match = re.search(r"(?m)^on:\s*$", workflow)
    on_block = ""
    if on_match:
        lines = []
        for line in workflow[on_match.end() :].splitlines():
            if line and not line[0].isspace():
                break
            lines.append(line)
        on_block = "\n".join(lines)
    triggers = re.findall(r"(?m)^  ([A-Za-z_][A-Za-z0-9_-]*):", on_block)
    check(triggers == ["workflow_dispatch"], "release.yml is manual workflow_dispatch only")
    check(
        "publish_release:" in on_block and "default: false" in on_block,
        "release.yml keeps the publish_release boolean input defaulting to false",
    )
    check(
        "platforms:" in on_block
        and "default: both" in on_block
        and all(
            f"- {target}" in on_block
            for target in ("both", "linux", "windows", "tarball", "appimage")
        ),
        "release.yml offers both/linux/windows and single-channel tarball/appimage selection defaulting to both",
    )
    check(
        bool(re.search(r"(?m)^permissions:\s*\n  contents: read\s*$", workflow)),
        "release.yml keeps least-privilege top-level contents: read",
    )

    uses = re.findall(r"(?m)^\s*(?:-\s*)?uses:\s*(\S+)", workflow)
    check(
        bool(uses) and all(re.fullmatch(r"[^@\s]+@[0-9a-f]{40}", use) for use in uses),
        "every action in release.yml is pinned to a full 40-hex commit SHA",
    )
    check(
        set(uses) <= PINNED_ACTIONS,
        f"release.yml uses only the verified action pins (found {sorted(set(uses) - PINNED_ACTIONS)})",
    )
    check(
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1" in workflow
        and "dtolnay/rust-toolchain@be52e43a62bf64eb2a436df752ae83cd2f34e88b" in workflow
        and "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0" in workflow
        and "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9" in workflow
        and "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333" in workflow
        and "softprops/action-gh-release@4b16ca36ffa01f3b44351ceb81325d21f48602d5" in workflow,
        "release.yml carries the exact pinned action commit SHAs",
    )

    url = re.search(r"(?m)^  REGOLITH_PDFIUM_WIN_URL:\s*(\S+)\s*$", workflow)
    check(
        bool(url) and url.group(1) == EXPECTED_PDFIUM_URL,
        f"release.yml pins the Windows PDFium URL at {EXPECTED_PDFIUM_URL}",
    )
    tgz_sha = re.search(
        r"(?m)^  REGOLITH_PDFIUM_WIN_TGZ_SHA256:\s*([0-9a-f]{64})\s*$", workflow
    )
    check(
        bool(tgz_sha) and tgz_sha.group(1) == EXPECTED_PDFIUM_TGZ_SHA256,
        f"release.yml pins the Windows PDFium archive SHA-256 at {EXPECTED_PDFIUM_TGZ_SHA256}",
    )

    for legacy in ("build", "windows"):
        check(
            not job_block(workflow, legacy),
            f"release.yml has no combined legacy {legacy!r} job",
        )
    for job in (
        "tarball_build",
        "tarball_tests",
        "appimage_build",
        "appimage_tests",
        "windows_build",
        "windows_tests",
        "publish",
    ):
        check(bool(job_block(workflow, job)), f"release.yml has a {job} job")

    tarball_build = job_block(workflow, "tarball_build")
    if tarball_build:
        check("name: Linux tarball build" in tarball_build, "the tarball build job is named")
        check(
            "if: ${{ inputs.platforms != 'windows' && inputs.platforms != 'appimage' }}"
            in tarball_build,
            "the tarball build skips when Windows only or the AppImage channel is selected",
        )
        check("runs-on: ubuntu-24.04" in tarball_build, "the tarball build runs on ubuntu-24.04")
        check("timeout-minutes: 90" in tarball_build, "the tarball build has a bounded timeout")
        check(
            "version: ${{ steps.version.outputs.version }}" in tarball_build,
            "the tarball build exposes the validated version",
        )
        check(
            "python3 packaging/windows/check_packages.py --print-version" in tarball_build,
            "the tarball build validates the manifest version",
        )
        check(
            "python3 packaging/linux/check_packages.py" in tarball_build,
            "the tarball build validates the Linux packaging files",
        )
        check(
            "Restrict publishing to main" in tarball_build
            and "refs/heads/main" in tarball_build,
            "release.yml keeps the main-only publish guard in the tarball build job",
        )
        check("FORMAT: tarball" in tarball_build, "the tarball build selects FORMAT=tarball")
        check(
            "bash packaging/linux/ci_release.sh" in tarball_build,
            "the tarball build runs ci_release.sh",
        )
        check(
            "Regolith-${VERSION}-${arch}-Tarball.tar.gz.sha256" in tarball_build,
            "the tarball build verifies the tarball checksum",
        )
        check(
            "name: tarball-${{ steps.version.outputs.version }}" in tarball_build
            and "path: releases/Tarball/${{ steps.version.outputs.version }}" in tarball_build,
            "the tarball build uploads only its own tarball artifact",
        )
        check(
            "releases/AppImage" not in tarball_build
            and "FORMAT: appimage" not in tarball_build,
            "the tarball build never builds the AppImage channel",
        )

    tarball_tests = job_block(workflow, "tarball_tests")
    if tarball_tests:
        check(
            "name: Linux tarball artifact tests" in tarball_tests,
            "the tarball artifact test job is named",
        )
        check("needs: tarball_build" in tarball_tests, "tarball tests need the tarball build")
        check(
            "if: ${{ needs.tarball_build.result == 'success' && inputs.platforms != 'windows' && inputs.platforms != 'appimage' }}"
            in tarball_tests,
            "tarball tests run only after a successful tarball build on tarball selections",
        )
        check(
            "runs-on: ubuntu-24.04" in tarball_tests
            and "timeout-minutes: 120" in tarball_tests,
            "tarball tests run on a separate ubuntu-24.04 runner with a bounded timeout",
        )
        for needle in (
            "name: Linux tarball artifact tests (shard ${{ matrix.shard }})",
            "strategy:",
            "fail-fast: false",
            "shard: [0, 1, 2, 3, 4]",
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "dtolnay/rust-toolchain@be52e43a62bf64eb2a436df752ae83cd2f34e88b",
            "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
            "sudo apt-get install -y",
            "scripts/fetch_ocr_models.py --dest \"$RUNNER_TEMP/ocr-models\"",
            "name: tarball-${{ needs.tarball_build.outputs.version }}",
            "path: dist/tarball",
            "python3 scripts/artifact_suite.py --kind tarball",
            "--artifact \"dist/tarball/Regolith-${VERSION}-x86_64-Tarball.tar.gz\"",
            "--log-dir \"Logs/artifact-tarball-${SHARD}\"",
            "--ocr-models \"$RUNNER_TEMP/ocr-models\"",
            "--shards 5 --shard \"$SHARD\"",
            "name: tarball-tests-logs-${{ needs.tarball_build.outputs.version }}-${{ matrix.shard }}",
            "path: Logs/artifact-tarball-${{ matrix.shard }}",
        ):
            check(needle in tarball_tests, f"the tarball test job contains {needle!r}")
        check(
            "REGOLITH_X11_SHARDS" not in tarball_tests,
            "the tarball test shards run on separate runners, not inside one runner",
        )
        check(
            "ci_release.sh" not in tarball_tests
            and "docker run" not in tarball_tests
            and "--kind appimage" not in tarball_tests,
            "the tarball test job never compiles or tests the AppImage channel",
        )

    appimage_build = job_block(workflow, "appimage_build")
    if appimage_build:
        check("name: Linux AppImage build" in appimage_build, "the AppImage build job is named")
        check(
            "if: ${{ inputs.platforms != 'windows' && inputs.platforms != 'tarball' }}"
            in appimage_build,
            "the AppImage build skips when Windows only or the tarball channel is selected",
        )
        check("runs-on: ubuntu-24.04" in appimage_build, "the AppImage build runs on ubuntu-24.04")
        check("timeout-minutes: 90" in appimage_build, "the AppImage build has a bounded timeout")
        check(
            "version: ${{ steps.version.outputs.version }}" in appimage_build,
            "the AppImage build exposes the validated version",
        )
        check(
            "python3 packaging/windows/check_packages.py --print-version" in appimage_build
            and "python3 packaging/linux/check_packages.py" in appimage_build,
            "the AppImage build validates the manifest version and packaging files",
        )
        check(
            "Restrict publishing to main" in appimage_build
            and "refs/heads/main" in appimage_build,
            "release.yml keeps the main-only publish guard in the AppImage build job",
        )
        check("FORMAT: appimage" in appimage_build, "the AppImage build selects FORMAT=appimage")
        check(
            "-e REGOLITH_APPIMAGETOOL_URL" in appimage_build
            and "-e REGOLITH_APPIMAGETOOL_SHA256" in appimage_build,
            "the AppImage build passes the pinned appimagetool inputs to the container",
        )
        check(
            "bash packaging/linux/ci_release.sh" in appimage_build,
            "the AppImage build runs ci_release.sh",
        )
        check(
            "Regolith-${VERSION}-${arch}-AppImage.zip.sha256" in appimage_build,
            "the AppImage build verifies the AppImage zip checksum",
        )
        check(
            "name: appimage-${{ steps.version.outputs.version }}" in appimage_build
            and "path: releases/AppImage/${{ steps.version.outputs.version }}" in appimage_build,
            "the AppImage build uploads only its own AppImage artifact",
        )
        check(
            "releases/Tarball" not in appimage_build
            and "FORMAT: tarball" not in appimage_build,
            "the AppImage build never builds the tarball channel",
        )

    appimage_tests = job_block(workflow, "appimage_tests")
    if appimage_tests:
        check(
            "name: Linux AppImage artifact tests" in appimage_tests,
            "the AppImage artifact test job is named",
        )
        check(
            "needs: appimage_build" in appimage_tests,
            "AppImage tests need the AppImage build",
        )
        check(
            "if: ${{ needs.appimage_build.result == 'success' && inputs.platforms != 'windows' && inputs.platforms != 'tarball' }}"
            in appimage_tests,
            "AppImage tests run only after a successful AppImage build on AppImage selections",
        )
        check(
            "runs-on: ubuntu-24.04" in appimage_tests
            and "timeout-minutes: 120" in appimage_tests,
            "AppImage tests run on a separate ubuntu-24.04 runner with a bounded timeout",
        )
        for needle in (
            "name: Linux AppImage artifact tests (shard ${{ matrix.shard }})",
            "strategy:",
            "fail-fast: false",
            "shard: [0, 1, 2, 3, 4]",
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "dtolnay/rust-toolchain@be52e43a62bf64eb2a436df752ae83cd2f34e88b",
            "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
            "sudo apt-get install -y",
            "scripts/fetch_ocr_models.py --dest \"$RUNNER_TEMP/ocr-models\"",
            "name: appimage-${{ needs.appimage_build.outputs.version }}",
            "path: dist/appimage",
            "python3 scripts/artifact_suite.py --kind appimage",
            "--artifact \"dist/appimage/Regolith-${VERSION}-x86_64-AppImage.zip\"",
            "--log-dir \"Logs/artifact-appimage-${SHARD}\"",
            "--ocr-models \"$RUNNER_TEMP/ocr-models\"",
            "--shards 5 --shard \"$SHARD\"",
            "name: appimage-tests-logs-${{ needs.appimage_build.outputs.version }}-${{ matrix.shard }}",
            "path: Logs/artifact-appimage-${{ matrix.shard }}",
        ):
            check(needle in appimage_tests, f"the AppImage test job contains {needle!r}")
        check(
            "REGOLITH_X11_SHARDS" not in appimage_tests,
            "the AppImage test shards run on separate runners, not inside one runner",
        )
        check(
            "ci_release.sh" not in appimage_tests
            and "docker run" not in appimage_tests
            and "--kind tarball" not in appimage_tests,
            "the AppImage test job never compiles or tests the tarball channel",
        )

    windows_build = job_block(workflow, "windows_build")
    if windows_build:
        check(
            "name: Windows portable zip build" in windows_build,
            "the Windows build job is named Windows portable zip build",
        )
        check(
            "if: ${{ inputs.platforms == 'both' || inputs.platforms == 'windows' }}"
            in windows_build,
            "the Windows build runs only for both or Windows selections",
        )
        check("runs-on: windows-latest" in windows_build, "the Windows build runs on windows-latest")
        check("timeout-minutes: 120" in windows_build, "the Windows build has a bounded timeout")
        check(
            "version: ${{ steps.version.outputs.version }}" in windows_build,
            "the Windows build exposes the validated version",
        )
        for needle in (
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "dtolnay/rust-toolchain@be52e43a62bf64eb2a436df752ae83cd2f34e88b",
            "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0",
            "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
            "shared-key: regolith-windows",
            "python packaging/windows/check_packages.py --print-version",
            "Restrict publishing to main",
            "refs/heads/main",
            "curl.exe",
            "REGOLITH_PDFIUM_WIN_URL",
            "REGOLITH_PDFIUM_WIN_TGZ_SHA256",
            "Get-FileHash",
            "packaging/windows/pdfium.sha256",
            "Verify SVG renderer",
            "python scripts/gen_icons.py",
            "cargo check --workspace --all-targets --all-features --locked",
            "cargo test -p regolith-markdown-platform --test acceptance --locked",
            "cargo test -p regolith-markdown-vault-core --test offline_path --lib --locked",
            "cargo test -p regolith-markdown-pdf-core --features pdfium --lib --locked",
            "cargo test -p regolith-markdown-app-ui --features window --lib --locked",
            "cargo build --release --bin regolith --features window --locked",
            "python packaging/windows/package_release.py target/release",
            "package_release.py --verify",
            "name: windows-${{ steps.version.outputs.version }}",
            "path: releases/Windows/${{ steps.version.outputs.version }}",
            "if-no-files-found: error",
            "retention-days: 30",
            "overwrite: true",
        ):
            check(needle in windows_build, f"the Windows build job contains {needle!r}")
        check(
            "windows_runtime_smoke.py" not in windows_build,
            "the Windows build job does not run the artifact runtime suite in the compile job",
        )

    windows_tests = job_block(workflow, "windows_tests")
    if windows_tests:
        check(
            "name: Windows portable artifact tests" in windows_tests,
            "the Windows artifact test job is named Windows portable artifact tests",
        )
        check(
            "needs: windows_build" in windows_tests,
            "the Windows artifact tests need the Windows build",
        )
        check(
            "if: ${{ needs.windows_build.result == 'success' && (inputs.platforms == 'both' || inputs.platforms == 'windows') }}"
            in windows_tests,
            "the Windows artifact tests run after a successful build on Windows selections",
        )
        check(
            "runs-on: windows-latest" in windows_tests
            and "timeout-minutes: 60" in windows_tests,
            "the Windows artifact tests run on a separate windows-latest runner",
        )
        check("contents: read" in windows_tests, "the Windows test job keeps contents: read")
        for needle in (
            "name: Windows portable artifact tests (shard ${{ matrix.shard }})",
            "strategy:",
            "fail-fast: false",
            "shard: [0, 1, 2, 3, 4]",
            "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
            "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333",
            "name: windows-${{ needs.windows_build.outputs.version }}",
            "path: dist/windows",
            "python packaging/windows/package_release.py --verify $zip --version $env:VERSION",
            "python scripts/windows_runtime_smoke.py --zip $zip --log-dir \"Logs/windows-runtime-$env:SHARD\" --shards 5 --shard $env:SHARD",
            "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9",
            "name: windows-tests-logs-${{ needs.windows_build.outputs.version }}-${{ matrix.shard }}",
            "path: Logs/windows-runtime-${{ matrix.shard }}",
        ):
            check(needle in windows_tests, f"the Windows test job contains {needle!r}")
        check(
            "cargo build" not in windows_tests
            and "cargo test" not in windows_tests
            and "ci_release.sh" not in windows_tests,
            "the Windows test job does not compile the release",
        )

    publish = job_block(workflow, "publish")
    if publish:
        check(
            bool(
                re.search(
                    r"(?m)^    needs:\s*\[tarball_build,\s*tarball_tests,\s*appimage_build,\s*"
                    r"appimage_tests,\s*windows_build,\s*windows_tests\]\s*$",
                    publish,
                )
            ),
            "publish needs both build and test jobs for every channel",
        )
        check(
            "inputs.publish_release == true" in publish
            and all(
                f"needs.{job}.result == 'success'" in publish
                for job in (
                    "tarball_build",
                    "tarball_tests",
                    "appimage_build",
                    "appimage_tests",
                    "windows_build",
                    "windows_tests",
                )
            ),
            "publish only runs when publish_release is true and all selected build/test jobs succeed",
        )
        check(
            "inputs.platforms == 'windows'" in publish
            and "inputs.platforms == 'linux'" in publish
            and "inputs.platforms == 'tarball'" in publish
            and "inputs.platforms == 'appimage'" in publish
            and "inputs.platforms != 'windows'" in publish
            and "inputs.platforms != 'appimage'" in publish
            and "inputs.platforms != 'tarball'" in publish,
            "publish gates and downloads only the selected platform artifacts",
        )
        check("contents: write" in publish, "publish has contents: write only in its job")
        for needle in (
            "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333",
            "name: tarball-${{ needs.tarball_build.outputs.version }}",
            "path: dist/tarball",
            "name: appimage-${{ needs.appimage_build.outputs.version }}",
            "path: dist/appimage",
            "name: windows-${{ needs.windows_build.outputs.version }}",
            "path: dist/windows",
            "Regolith-${VERSION}-${arch}-Tarball.tar.gz.sha256",
            "Regolith-${VERSION}-${arch}-AppImage.zip.sha256",
            "Regolith-${VERSION}-x86_64-Windows.zip.sha256",
            "dist/release/*",
            "softprops/action-gh-release@4b16ca36ffa01f3b44351ceb81325d21f48602d5",
        ):
            check(needle in publish, f"the publish job contains {needle!r}")

    ci_workflow = read_text(CI_WORKFLOW)
    windows_ci = job_block(ci_workflow, "windows")
    check(bool(windows_ci), ".github/workflows/ci.yml has a windows job")
    if windows_ci:
        check(
            "python scripts/windows_runtime_smoke.py --app target/debug/regolith.exe "
            "--log-dir Logs/windows-runtime" in windows_ci,
            "the Tests Windows job drives the compiled debug executable through its real window",
        )
        check(
            "name: windows-runtime-logs" in windows_ci
            and "path: Logs/windows-runtime" in windows_ci,
            "the Tests Windows job uploads the runtime smoke logs",
        )

def main() -> int:
    for name in ("package_release.py", "check_packages.py", "README.md", "pdfium.sha256"):
        check((WINDOWS / name).is_file(), f"packaging/windows/{name} exists")

    version = (
        validate_workspace_version()
        if (ROOT / "Cargo.toml").is_file()
        else None
    )
    check_docs()
    sizes, _generator = check_icons()
    check_package_script(sizes)
    check_windows_readme(version)
    check_release_workflow()

    passed = sum(ok for ok, _ in results)
    failed = len(results) - passed
    if PRINT_VERSION_ONLY:
        print(f"{passed} checks passed, {failed} failed", file=sys.stderr)
        if failed == 0 and version:
            print(version)
        return 1 if failed or version is None else 0
    print(f"\n{passed} checks passed, {failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
