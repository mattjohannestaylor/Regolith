#!/usr/bin/env python3
"""Exercise the portable AppImage release package as a user runs it.

The AppImage release zip unpacks to `Regolith-<version>-<arch>-AppImage/` with the self-contained
`Regolith.AppImage`, its `.sha256`, the three documents and a fresh `Data/` folder. The AppImage mounts
read-only, so `AppRun` points the application's data root at that `Data/` folder beside it. This
smoke checks that layout and checksum, stages a copy under a long path outside the repository, and
runs the shipped AppImage under a private Xvfb with isolated HOME/XDG/TMPDIR guards:

  * `--version` answers with the workspace version;
  * `--test-vault` opens the embedded fixture as a byte-identical temporary copy under
    `Data/Cache/test-vaults`, writes its log under `Data/Logs`, deletes the copy on Close vault and
    exits 0 on Quit;
  * deleting `Data/` before the second launch recreates the fresh `Cache/`, `Logs/`, `Models/`,
    `State/` and empty `settings.toml` skeleton;
  * `AppRun` registers `regolith.desktop` (matching the Wayland `app_id` `regolith`) and the
    hicolor Regolith icons under the isolated `XDG_DATA_HOME`, with a quoted absolute `Exec=` for
    the launched AppImage path (the staging path contains spaces), `Icon=regolith`, and every
    expected icon present and valid; relaunching leaves unchanged files untouched;
  * the extracted AppImage payload carries the shipped desktop entry (the AppDir root copy may add
    only appimagetool's `X-AppImage-Version=<version>` key) and the eight PNG sizes plus the
    scalable SVG;
  * the AppImage writes nothing outside `Data/` and that user-level desktop registration, and its
    fixed package files are unchanged.

Usage:

    python3 scripts/appimage_smoke.py --package /path/to/Regolith-0.6.5-x86_64-AppImage

The pure layout checks are tested by `scripts/test_appimage_smoke.py`.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_icons  # noqa: E402
import release_smoke as rs  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
EXPECTED_DATA = ["Cache", "Logs", "Models", "State", "settings.toml"]
DESKTOP_ID = gen_icons.NAME
DESKTOP_BASENAME = f"{DESKTOP_ID}.desktop"
ROOT_ICON_SIZE = 256
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def _desktop_string_unescape(value: str) -> str:
    """Decode the Desktop Entry string-value escapes before Exec quoting is parsed."""
    out: list[str] = []
    index = 0
    escapes = {"s": " ", "n": "\n", "t": "\t", "r": "\r", "\\": "\\"}
    while index < len(value):
        char = value[index]
        if char == "\\" and index + 1 < len(value):
            nxt = value[index + 1]
            if nxt in escapes:
                out.append(escapes[nxt])
                index += 2
                continue
        out.append(char)
        index += 1
    return "".join(out)


def desktop_exec_argv(value: str) -> list[str]:
    """Split one desktop entry Exec= value into arguments the way the spec defines it."""
    text = _desktop_string_unescape(value)
    args: list[str] = []
    current: list[str] = []
    in_quotes = False
    token = False
    index = 0
    while index < len(text):
        char = text[index]
        if char == '"':
            in_quotes = not in_quotes
            token = True
            index += 1
            continue
        if (
            in_quotes
            and char == "\\"
            and index + 1 < len(text)
            and text[index + 1] in ('"', "`", "$", "\\")
        ):
            current.append(text[index + 1])
            token = True
            index += 2
            continue
        if not in_quotes and char in " \t":
            if token or current:
                args.append("".join(current))
                current = []
                token = False
            index += 1
            continue
        if char == "%":
            nxt = text[index + 1] if index + 1 < len(text) else ""
            if nxt == "%":
                current.append("%")
                token = True
                index += 2
                continue
            if nxt in "fFuUdDnNickvm":
                current.append("%" + nxt)
                token = True
                index += 2
                continue
        current.append(char)
        token = True
        index += 1
    if in_quotes:
        raise ValueError("unterminated double quote in Exec")
    if token or current:
        args.append("".join(current))
    return args


def parse_desktop_entry(text: str) -> dict[str, str]:
    """Fields of the `[Desktop Entry]` group, without interpreting their values."""
    fields: dict[str, str] = {}
    in_entry = False
    for raw in text.splitlines():
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped.startswith("[") and stripped.endswith("]"):
            in_entry = stripped == "[Desktop Entry]"
            continue
        if in_entry and "=" in raw:
            key, value = raw.split("=", 1)
            fields[key.strip()] = value
    return fields


def runtime_data_files() -> list[str]:
    """The files AppRun registers under XDG_DATA_HOME, relative to that folder."""
    files = [f"applications/{DESKTOP_BASENAME}"]
    for size in gen_icons.SIZES:
        files.append(f"icons/hicolor/{size}x{size}/apps/{DESKTOP_ID}.png")
    files.append(f"icons/hicolor/scalable/apps/{DESKTOP_ID}.svg")
    return files


def expected_runtime_data_entries() -> set[str]:
    """Every file and directory AppRun may create under XDG_DATA_HOME, relative to it."""
    entries: set[str] = set()
    for rel in runtime_data_files():
        entries.add(rel)
        parts = rel.split("/")
        for length in range(1, len(parts)):
            entries.add("/".join(parts[:length]))
    return entries


def unexpected_outside_entries(found: list[str], allowed: set[str]) -> list[str]:
    """Entries reported outside the install/Data tree that the AppImage did not register itself."""
    return [entry for entry in found if entry not in allowed]


def png_dimensions(header: bytes) -> tuple[int, int] | None:
    """Width and height from a PNG's IHDR chunk, or None when the header is not a PNG."""
    if len(header) < 24 or not header.startswith(PNG_SIGNATURE):
        return None
    if header[8:12] != struct.pack(">I", 13) or header[12:16] != b"IHDR":
        return None
    return struct.unpack(">II", header[16:24])


def _png_problems(path: pathlib.Path, size: int, label: str) -> list[str]:
    if not path.is_file():
        return [f"{label} is missing"]
    try:
        with path.open("rb") as handle:
            header = handle.read(24)
    except OSError as error:
        return [f"{label} cannot be read: {error}"]
    dimensions = png_dimensions(header)
    if dimensions is None:
        return [f"{label} is not a PNG"]
    if dimensions != (size, size):
        return [f"{label} is {dimensions[0]}x{dimensions[1]}, expected {size}x{size}"]
    return []


def _svg_problems(path: pathlib.Path, label: str) -> list[str]:
    if not path.is_file():
        return [f"{label} is missing"]
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError as error:
        return [f"{label} cannot be read: {error}"]
    if "<svg" not in text:
        return [f"{label} is not an SVG"]
    return []


def desktop_registration_problems(
    data_root: pathlib.Path,
    expected_app: pathlib.Path,
    repo_desktop: pathlib.Path | None = None,
) -> list[str]:
    """Everything wrong with the user desktop entry and icons AppRun registers in XDG_DATA_HOME."""
    problems: list[str] = []
    desktop = data_root / "applications" / DESKTOP_BASENAME
    if not desktop.is_file():
        return [f"the registered desktop entry is missing: {desktop}"]
    if desktop.name != DESKTOP_BASENAME:
        problems.append(f"desktop entry is named {desktop.name}, expected {DESKTOP_BASENAME}")
    try:
        text = desktop.read_text(encoding="utf-8")
    except OSError as error:
        return [f"the registered desktop entry cannot be read: {error}"]
    fields = parse_desktop_entry(text)
    if not fields:
        problems.append("desktop entry has no [Desktop Entry] fields")
    if fields.get("Type") != "Application":
        problems.append(f"desktop entry Type is {fields.get('Type')!r}, expected 'Application'")
    if fields.get("Icon") != DESKTOP_ID:
        problems.append(f"desktop entry Icon is {fields.get('Icon')!r}, expected {DESKTOP_ID!r}")
    exec_value = fields.get("Exec")
    if not exec_value:
        problems.append("desktop entry has no Exec= line")
    else:
        try:
            argv = desktop_exec_argv(exec_value)
        except ValueError as error:
            problems.append(f"desktop entry Exec is malformed: {error}")
        else:
            if not argv:
                problems.append("desktop entry Exec is empty")
            else:
                if argv[0] != str(expected_app):
                    problems.append(
                        f"desktop entry Exec launches {argv[0]!r}, expected {str(expected_app)!r} "
                        f"(Exec={exec_value!r})"
                    )
                if "%F" not in argv[1:]:
                    problems.append(f"desktop entry Exec has no %F field code (Exec={exec_value!r})")
    if repo_desktop is not None:
        expected_fields = parse_desktop_entry(repo_desktop.read_text(encoding="utf-8"))
        for key, value in expected_fields.items():
            if key == "Exec":
                continue
            if fields.get(key) != value:
                problems.append(
                    f"desktop entry {key} is {fields.get(key)!r}, expected {value!r} from "
                    f"{repo_desktop.name}"
                )
        extra = sorted(set(fields) - set(expected_fields))
        if extra:
            problems.append(f"desktop entry has unexpected keys {extra}")
    icons = data_root / "icons" / "hicolor"
    for size in gen_icons.SIZES:
        path = icons / f"{size}x{size}" / "apps" / f"{DESKTOP_ID}.png"
        problems.extend(_png_problems(path, size, f"{size}x{size} registered icon"))
    svg = icons / "scalable" / "apps" / f"{DESKTOP_ID}.svg"
    problems.extend(_svg_problems(svg, "scalable registered icon"))
    return problems


def extracted_appdir_problems(
    appdir: pathlib.Path,
    repo_desktop: pathlib.Path | None = None,
    version: str | None = None,
) -> list[str]:
    """Everything wrong with the desktop entry and icons embedded in an extracted AppDir."""
    problems: list[str] = []
    expected_desktop = None
    if repo_desktop is not None:
        expected_desktop = repo_desktop.read_bytes()
    for rel in (DESKTOP_BASENAME, f"usr/share/applications/{DESKTOP_BASENAME}"):
        path = appdir / rel
        if not path.is_file():
            problems.append(f"the embedded desktop entry is missing: {rel}")
        elif expected_desktop is not None:
            actual = path.read_bytes()
            allowed = [expected_desktop]
            if rel == DESKTOP_BASENAME and version is not None:
                # appimagetool stamps the AppDir root copy with the AppImage version; the installed
                # usr/share/applications copy must stay byte-identical to the shipped entry.
                allowed.append(expected_desktop + f"X-AppImage-Version={version}\n".encode())
            if actual not in allowed:
                problems.append(f"the embedded desktop entry {rel} differs from {repo_desktop.name}")
    problems.extend(_png_problems(appdir / "regolith.png", ROOT_ICON_SIZE, "AppDir root regolith.png"))
    dir_icon = appdir / ".DirIcon"
    if not dir_icon.exists():
        problems.append("the AppDir .DirIcon is missing or broken")
    else:
        try:
            resolved = dir_icon.resolve(strict=True)
        except OSError as error:
            problems.append(f"the AppDir .DirIcon cannot be resolved: {error}")
        else:
            problems.extend(_png_problems(resolved, ROOT_ICON_SIZE, "AppDir .DirIcon target"))
    for size in gen_icons.SIZES:
        rel = f"usr/share/icons/hicolor/{size}x{size}/apps/{DESKTOP_ID}.png"
        problems.extend(_png_problems(appdir / rel, size, rel))
    svg_rel = f"usr/share/icons/hicolor/scalable/apps/{DESKTOP_ID}.svg"
    problems.extend(_svg_problems(appdir / svg_rel, svg_rel))
    apprun = appdir / "AppRun"
    if not apprun.is_file() or not os.access(apprun, os.X_OK):
        problems.append("the AppDir AppRun is missing or not executable")
    binary = appdir / "usr/bin/regolith"
    if not binary.is_file() or not os.access(binary, os.X_OK):
        problems.append("the AppDir usr/bin/regolith is missing or not executable")
    return problems


def verify_extracted_appdir(
    app: pathlib.Path,
    scratch: pathlib.Path,
    env: dict[str, str],
    repo_desktop: pathlib.Path,
) -> None:
    """Extract the AppImage payload with the runtime and check its desktop entry and icons."""
    extract_dir = scratch / "appimage-extract-cwd"
    extract_tmp = scratch / "appimage-extract-tmp"
    if extract_dir.exists():
        shutil.rmtree(extract_dir)
    extract_dir.mkdir(parents=True)
    extract_tmp.mkdir(parents=True, exist_ok=True)
    extract_env = dict(env)
    extract_env.pop("APPIMAGE_EXTRACT_AND_RUN", None)
    extract_env.update(TMPDIR=str(extract_tmp), TMP=str(extract_tmp), TEMP=str(extract_tmp))
    result = subprocess.run(
        [str(app), "--appimage-extract"],
        cwd=extract_dir,
        env=extract_env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"the AppImage did not extract its payload (exit {result.returncode}): "
            f"{result.stderr.strip()}"
        )
    problems = extracted_appdir_problems(
        extract_dir / "squashfs-root", repo_desktop, rs.workspace_version()
    )
    if problems:
        raise RuntimeError("the AppImage payload desktop entry/icons are wrong: " + "; ".join(problems))


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_layout_problems(
    package: pathlib.Path, version: str, arch: str | None = None
) -> tuple[pathlib.Path, list[str]]:
    """Return the expected AppImage path and every way the package differs from its layout."""
    arch = os.uname().machine if arch is None else arch
    expected_name = f"Regolith-{version}-{arch}-AppImage"
    app = package / "Regolith.AppImage"
    problems: list[str] = []
    if package.name != expected_name:
        problems.append(f"package folder is {package.name}, expected {expected_name}")
    if not package.is_dir():
        problems.append(f"{package} is not a directory")
        return app, problems
    expected_top = sorted(
        [app.name, f"{app.name}.sha256", "README.md", "LICENSE.md", "DEPENDENCIES.md", "Data"]
    )
    actual_top = sorted(entry.name for entry in package.iterdir())
    if actual_top != expected_top:
        problems.append(f"top level is {actual_top}, expected {expected_top}")
    if not app.is_file():
        problems.append(f"{app.name} is missing")
    elif not os.access(app, os.X_OK):
        problems.append(f"{app.name} is not executable")
    for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
        if not (package / name).is_file():
            problems.append(f"{name} is missing")
    checksum = package / f"{app.name}.sha256"
    if app.is_file() and checksum.is_file():
        checksum_line = checksum.read_text(encoding="utf-8").strip()
        expected_digest = sha256_file(app)
        if checksum_line.split() != [expected_digest, app.name]:
            problems.append(
                f"checksum file {checksum_line!r} does not match {expected_digest}  {app.name}"
            )
    elif not checksum.is_file():
        problems.append(f"{checksum.name} is missing")
    data = package / "Data"
    actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
    if actual_data != EXPECTED_DATA:
        problems.append(f"Data/ entries are {actual_data}, expected {EXPECTED_DATA}")
    else:
        for name in ("Cache", "Logs", "Models", "State"):
            if not (data / name).is_dir():
                problems.append(f"Data/{name} is not a folder")
        settings = data / "settings.toml"
        if not settings.is_file():
            problems.append("Data/settings.toml is not a file")
        elif settings.read_text(encoding="utf-8") != "":
            problems.append("Data/settings.toml is not empty")
    return app, problems


def verify_package(package: pathlib.Path, version: str, arch: str | None = None) -> pathlib.Path:
    """Verify every fixed item of an AppImage package and return its `Regolith.AppImage` path."""
    app, problems = package_layout_problems(package, version, arch)
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    return app


def stage_package(
    source: pathlib.Path,
    dest: pathlib.Path,
    version: str | None = None,
    arch: str | None = None,
) -> pathlib.Path:
    """Copy a verified AppImage package to a fresh staging directory, preserving modes."""
    version = rs.workspace_version() if version is None else version
    problems = package_layout_problems(source, version, arch)[1]
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    if dest.exists():
        raise RuntimeError(f"the AppImage staging folder already exists: {dest}")
    shutil.copytree(source, dest, symlinks=True)
    return dest


def unexpected_tmp_entries(tmp_dir: pathlib.Path) -> list[str]:
    """AppImage extract-and-run scratch is expected; anything else in the guard temp is not."""
    if not tmp_dir.is_dir():
        return []
    return sorted(
        entry.name
        for entry in tmp_dir.iterdir()
        if not entry.name.startswith("appimage_extracted_")
    )


def run_smoke(package: pathlib.Path, base_env: dict[str, str], scratch: pathlib.Path) -> None:
    version = rs.workspace_version()
    app, problems = package_layout_problems(package, version)
    if problems:
        raise RuntimeError("AppImage package layout is wrong: " + "; ".join(problems))
    staged_root = rs.stage_root(scratch) / "appimage-install"
    (staged_root / "AppImage install with spaces").mkdir(parents=True, exist_ok=True)
    staged = stage_package(package, staged_root / "AppImage install with spaces" / package.name)
    staged_app, problems = package_layout_problems(staged, version)
    if problems:
        raise RuntimeError("staged AppImage package is wrong: " + "; ".join(problems))
    data = staged / "Data"
    guards = rs.make_guards(scratch / "guards")
    env_base = dict(base_env)
    env_base["APPIMAGE_EXTRACT_AND_RUN"] = "1"
    xvfb = rs.resolve_tool(base_env, "XVFB_BIN", "Xvfb") or "/usr/sbin/Xvfb"
    xdotool = rs.resolve_tool(base_env, "XDOTOOL_BIN", "xdotool")
    if not xdotool:
        raise RuntimeError("xdotool is missing")

    def run_test_vault(label: str, env: dict[str, str]) -> None:
        log_dir = data / "Logs"
        output_path = scratch / f"appimage-app-{label}.log"
        launch_tmp = pathlib.Path(
            tempfile.mkdtemp(prefix="appimage_extracted_", dir=guards["tmp"])
        )
        launch_env = dict(env)
        launch_env.update(TMPDIR=str(launch_tmp), TMP=str(launch_tmp), TEMP=str(launch_tmp))
        with output_path.open("w", encoding="utf-8") as output:
            process = subprocess.Popen(
                [str(staged_app), "--test-vault"],
                cwd=guards["cwd"],
                env=launch_env,
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
            try:
                rs.wait_for(
                    lambda: "opened a copy of the test vault at" in rs.log_text(log_dir)
                    and "vault    opened," in rs.log_text(log_dir),
                    40,
                    f"the embedded test vault to open from --test-vault ({label})",
                )
                text = rs.log_text(log_dir)
                copy = rs.parse_copy_path(text, "opened a copy of the test vault at ", staged)
                rs.assert_same_fixture(copy, ROOT / "test_vaults" / "test_vault_primary")
                rs.wait_for(
                    lambda: bool(rs.window_ids(xdotool, process.pid, launch_env)),
                    20,
                    f"the --test-vault window ({label})",
                )
                time.sleep(1.0)
                rs.send_key(
                    xdotool,
                    process.pid,
                    "ctrl+alt+q",
                    log_dir,
                    launch_env,
                    "vault    closed",
                    20,
                )
                rs.wait_for(
                    lambda: "deleted temporary test vault copy at" in rs.log_text(log_dir),
                    20,
                    f"the temporary test-vault copy to be deleted on close ({label})",
                )
                deleted = rs.parse_copy_path(
                    rs.log_text(log_dir), "deleted temporary test vault copy at ", staged
                )
                if deleted != copy:
                    raise RuntimeError(f"closed {deleted}, but the opened copy was {copy}")
                rs.wait_for(lambda: not copy.exists(), 10, "the deleted test-vault folder to vanish")
                if rs.test_vault_entries(staged):
                    raise RuntimeError(
                        f"the closed test vault left {rs.test_vault_entries(staged)} under test-vaults"
                    )
                rs.send_key(
                    xdotool, process.pid, "ctrl+q", log_dir, launch_env, "command  quit", 15
                )
                try:
                    code = process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    raise RuntimeError(
                        f"the AppImage did not quit after Ctrl+Q ({label})"
                    ) from None
                if code != 0:
                    raise RuntimeError(
                        f"the AppImage exited {code} after Quit ({label}); see {output_path}"
                    )
                rs.wait_for(
                    lambda: "exit     code 0" in rs.log_text(log_dir),
                    5,
                    f"the exit line in Data/Logs ({label})",
                )
            finally:
                if process.poll() is None:
                    try:
                        os.killpg(process.pid, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        try:
                            os.killpg(process.pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                        process.wait(timeout=5)
                shutil.rmtree(launch_tmp, ignore_errors=True)

    repo_desktop = ROOT / "packaging" / "linux" / "regolith.desktop"
    verify_extracted_appdir(staged_app, scratch, rs.app_env(env_base, guards), repo_desktop)

    with rs.Xvfb(xvfb, scratch / "xvfb.log") as display:
        env = rs.app_env(env_base, guards, display.display)
        expected = f"Regolith {version}"
        version_run = subprocess.run(
            [str(staged_app), "--version"],
            cwd=guards["cwd"],
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        if version_run.returncode != 0 or version_run.stdout.strip() != expected:
            raise RuntimeError(
                f"AppImage --version exited {version_run.returncode} with {version_run.stdout!r} "
                f"(stderr {version_run.stderr!r}), expected {expected!r}"
            )
        print(f"appimage smoke: --version -> {version_run.stdout.strip()}", flush=True)
        registered = desktop_registration_problems(guards["data"], staged_app, repo_desktop)
        if registered:
            raise RuntimeError(
                "AppRun desktop/icon registration under XDG_DATA_HOME is wrong: "
                + "; ".join(registered)
            )
        registration_mtimes = {
            rel: (guards["data"] / rel).stat().st_mtime_ns for rel in runtime_data_files()
        }
        print(
            "appimage smoke: registered regolith.desktop and hicolor icons under isolated "
            "XDG_DATA_HOME",
            flush=True,
        )

        run_test_vault("first", env)
        shutil.rmtree(data)
        if data.exists():
            raise RuntimeError("could not delete Data/ before the fresh-start AppImage launch")
        run_test_vault("fresh-data", env)
        actual_data = sorted(entry.name for entry in data.iterdir()) if data.is_dir() else []
        if actual_data != EXPECTED_DATA:
            raise RuntimeError(
                f"after deleting Data/ and launching again, Data/ entries are {actual_data}, "
                f"expected {EXPECTED_DATA}"
            )
        for name in ("Cache", "Logs", "Models", "State"):
            if not (data / name).is_dir():
                raise RuntimeError(f"the recreated Data/{name} folder is missing")
        if (data / "settings.toml").read_text(encoding="utf-8") != "":
            raise RuntimeError("the recreated Data/settings.toml is not empty")
        registered = desktop_registration_problems(guards["data"], staged_app, repo_desktop)
        if registered:
            raise RuntimeError(
                "AppRun registration after relaunch is wrong: " + "; ".join(registered)
            )
        relaunch_mtimes = {
            rel: (guards["data"] / rel).stat().st_mtime_ns for rel in runtime_data_files()
        }
        if relaunch_mtimes != registration_mtimes:
            raise RuntimeError(
                "relaunching the AppImage rewrote its unchanged desktop entry/icons: "
                f"{sorted(rel for rel in registration_mtimes)}"
            )

    other_guards = {key: value for key, value in guards.items() if key != "tmp"}
    allowed = {f"data/{rel}" for rel in expected_runtime_data_entries()}
    outside = unexpected_outside_entries(rs.outside_entries(other_guards), allowed)
    if outside:
        raise RuntimeError(f"the AppImage wrote outside its Data folder: {outside[:20]}")
    unexpected_tmp = unexpected_tmp_entries(guards["tmp"])
    if unexpected_tmp:
        raise RuntimeError(
            f"the AppImage left unexpected temporary files: {unexpected_tmp[:20]}"
        )
    staged_app, problems = package_layout_problems(staged, version)
    if problems:
        raise RuntimeError(
            "the AppImage package changed while it ran: " + "; ".join(problems)
        )
    print(
        "appimage smoke: PASS (self-contained AppImage, desktop entry/icon registration under "
        "isolated XDG_DATA_HOME, fresh Data beside it, deleting Data/ and launching recreates "
        "the fresh skeleton, embedded test vault open/close, no writes outside Data and that "
        "registration)",
        flush=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--package",
        required=True,
        help="unpacked Regolith-<version>-<arch>-AppImage release folder",
    )
    parser.add_argument("--keep", action="store_true", help="keep scratch folders for inspection")
    args = parser.parse_args()
    package = pathlib.Path(args.package).resolve()
    if not package.is_dir():
        print(f"appimage smoke: the package folder is missing: {package}", file=sys.stderr)
        return 1
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    scratch = pathlib.Path(
        tempfile.mkdtemp(prefix="regolith-appimage-smoke-", dir=TMP_ROOT)
    ).resolve()
    succeeded = False
    try:
        run_smoke(package, dict(os.environ), scratch)
        succeeded = True
        return 0
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"appimage smoke: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if args.keep or not succeeded:
            print(f"appimage smoke: scratch kept at {scratch}", file=sys.stderr)
        else:
            shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
