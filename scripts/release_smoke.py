#!/usr/bin/env python3
"""Exercise the shipped layout outside the repository (owner bug fix, 2026-12-24).

The 0.5.2 release could not open the test vault from File -> Open test vault or from `--test-vault`:
both looked for a fixture folder beside the launch folder, which a shipped install does not
have, and the test suites only drove the source tree's copy. This smoke stages the portable layout
(`Regolith`, `README.md`, `LICENSE.md`, `DEPENDENCIES.md`, `Bin/`, `Data/`) in a fresh folder outside
the repository whose install path is longer than the 107-byte AF_UNIX pathname limit (the owner's host
path is that long), runs the release binary from an empty working folder with isolated HOME/XDG/TMPDIR,
and checks:

  * `--version` answers with the workspace version;
  * `--test-vault` opens the embedded fixture as a byte-identical temporary copy under
    `Data/Cache/test-vaults`, logs to `Data/Logs`, deletes the copy when the vault closes, and exits
    0 on Quit;
  * deleting `Data/` before a launch leaves a valid install: the next launch recreates the fresh
    `Cache/`, `Logs/`, `Models/`, `State/` and empty `settings.toml` skeleton and works like a fresh
    extraction;
  * the real window's File -> Open test vault and Close test vault rows work from an empty working
    folder (`scripts/x11_capture.py --scenario menu-rows --app-cwd ...`), delete the copy, and leave
    no copy behind;
  * neither run writes anywhere outside the install folder, and nothing is left in the empty working
    folder or the isolated HOME/XDG/TMPDIR folders.

Run standalone against a built binary:

    python3 scripts/release_smoke.py --app target/release/regolith --pdfium /path/to/libpdfium.so

Or against an extracted release install directory (the CI release script uses this so the smoke
runs the shipped archive layout itself):

    python3 scripts/release_smoke.py --install /path/to/Regolith-0.6.5-x86_64-Tarball

It is also run by `cargo xtask verify --release` after the release binary is built.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import select
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

try:
    import tomllib
except ModuleNotFoundError:  # Python 3.10 (the Ubuntu 22.04 CI container) uses tomli.
    import tomli as tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
IGNORED_FIXTURE_NAMES = {".regolith", ".git"}
COPY_NAME = re.compile(r"^test-vault-[0-9a-f]{16}$")

# Developer overrides that would make the smoke test something other than the staged release.
REMOVED_ENV = (
    "REGOLITH_LOG_DIR",
    "REGOLITH_DATA_DIR",
    "REGOLITH_PDFIUM",
    "REGOLITH_APP_BIN",
    "REGOLITH_FAKE_UNIX",
    "REGOLITH_FRAME_STRESS",
    "REGOLITH_SHAPE_DEBUG",
    "REGOLITH_UPDATE_BASELINE",
    "REGOLITH_UPDATE_GOLDEN",
    "REGOLITH_UPDATE_GOLDENS",
    "REGOLITH_VAULTS",
    "REGOLITH_OCR_DET",
    "REGOLITH_OCR_REC",
    "REGOLITH_REQUIRE_PDFIUM",
    "REGOLITH_TMP",
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "SWAYSOCK",
    "DISPLAY",
)

STAGE_TOP_ENTRIES = ["Bin", "DEPENDENCIES.md", "Data", "LICENSE.md", "README.md", "Regolith"]
STAGE_BIN_ENTRIES = {"libpdfium.so", "share"}
STAGE_DATA_ENTRIES = {
    "Cache",
    "Logs",
    "Models",
    "State",
    "settings.toml",
}


def stage_root(scratch: pathlib.Path) -> pathlib.Path:
    """A staging parent whose install paths exceed the 107-byte AF_UNIX pathname limit.

    Owner bug, 2026-12-25: the release binary extracted under the long host path exited before
    opening its log because `<install>/Data/State/run/regolith-<hash>.sock` was longer than
    `sun_path`. Staging under a long path in the smoke keeps that release-only failure covered.
    """
    root = scratch / ("portable-install-path-" + "p" * 60) / ("nested-host-folder-" + "h" * 20)
    root.mkdir(parents=True, exist_ok=True)
    return root


def fixture_tree(root: pathlib.Path) -> tuple[list[str], dict[str, bytes]]:
    """Folders and file bytes under a test-vault tree, skipping local `.regolith`/`.git` state."""
    dirs: list[str] = []
    files: dict[str, bytes] = {}

    def walk(directory: pathlib.Path) -> None:
        for entry in sorted(directory.iterdir(), key=lambda path: path.name):
            if entry.name in IGNORED_FIXTURE_NAMES:
                continue
            rel = entry.relative_to(root).as_posix()
            if entry.is_dir():
                dirs.append(rel)
                walk(entry)
            elif entry.is_file():
                files[rel] = entry.read_bytes()
            else:
                raise RuntimeError(f"the test vault holds a non-file entry: {entry}")

    walk(root)
    return sorted(dirs), files


def assert_same_fixture(copy: pathlib.Path, repository: pathlib.Path) -> None:
    """Fail unless the temporary copy matches the committed test vault file for file."""
    if not copy.is_dir():
        raise RuntimeError(f"the temporary test-vault folder is missing: {copy}")
    want_dirs, want_files = fixture_tree(repository)
    got_dirs, got_files = fixture_tree(copy)
    if got_dirs != want_dirs:
        raise RuntimeError(
            f"the temporary test-vault folders differ from {repository}: "
            f"missing {sorted(set(want_dirs) - set(got_dirs))}, "
            f"extra {sorted(set(got_dirs) - set(want_dirs))}"
        )
    if sorted(got_files) != sorted(want_files):
        raise RuntimeError(
            f"the temporary test-vault files differ from {repository}: "
            f"missing {sorted(set(want_files) - set(got_files))}, "
            f"extra {sorted(set(got_files) - set(want_files))}"
        )
    for rel, expected in want_files.items():
        if got_files[rel] != expected:
            raise RuntimeError(f"the temporary test-vault copy of {rel} differs from {repository}")


def workspace_version(root: pathlib.Path = ROOT) -> str:
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["workspace"]["package"]["version"]


def stage_install(
    dest: pathlib.Path,
    app: pathlib.Path,
    pdfium: pathlib.Path,
    license_path: pathlib.Path | None = None,
    icons_dir: pathlib.Path | None = None,
    readme_path: pathlib.Path | None = None,
    dependencies_path: pathlib.Path | None = None,
) -> pathlib.Path:
    """Create a portable install directory with the six pinned top-level entries."""
    if dest.exists():
        raise RuntimeError(f"the install staging folder already exists: {dest}")
    license_path = ROOT / "LICENSE.md" if license_path is None else license_path
    icons_dir = ROOT / "packaging" / "linux" / "icons" if icons_dir is None else icons_dir
    readme_path = ROOT / "README.md" if readme_path is None else readme_path
    dependencies_path = ROOT / "DEPENDENCIES.md" if dependencies_path is None else dependencies_path
    dest.mkdir(parents=True)
    shutil.copy2(app, dest / "Regolith")
    (dest / "Regolith").chmod(0o755)
    shutil.copy2(readme_path, dest / "README.md")
    shutil.copy2(license_path, dest / "LICENSE.md")
    shutil.copy2(dependencies_path, dest / "DEPENDENCIES.md")
    payload = dest / "Bin"
    payload.mkdir()
    shutil.copy2(pdfium, payload / "libpdfium.so")
    hicolor = payload / "share" / "icons" / "hicolor"
    source_icons = icons_dir / "hicolor"
    if source_icons.is_dir():
        shutil.copytree(source_icons, hicolor)
    else:
        hicolor.mkdir(parents=True)
    data = dest / "Data"
    for name in ("Logs", "Models", "Cache", "State"):
        (data / name).mkdir(parents=True, exist_ok=True)
    (data / "settings.toml").write_text("", encoding="utf-8")
    return dest


def stage_install_from(source: pathlib.Path, dest: pathlib.Path) -> pathlib.Path:
    """Copy an extracted release install directory into a fresh long-path staging folder."""
    if dest.exists():
        raise RuntimeError(f"the install staging folder already exists: {dest}")
    if not source.is_dir():
        raise RuntimeError(f"the extracted release install is missing: {source}")
    problems = stage_problems(source)
    if problems:
        raise RuntimeError(f"the extracted release install is wrong: {problems}")
    shutil.copytree(source, dest, symlinks=True)
    return dest


def stage_problems(stage: pathlib.Path) -> list[str]:
    """Everything about the install directory that is not the pinned portable layout."""
    if not stage.is_dir():
        return [f"{stage} is not a directory"]
    problems: list[str] = []
    top = sorted(entry.name for entry in stage.iterdir())
    if top != STAGE_TOP_ENTRIES:
        problems.append(f"top level is {top}, expected {STAGE_TOP_ENTRIES}")
    binary = stage / "Regolith"
    if not binary.is_file():
        problems.append("Regolith is missing or not a file")
    elif not os.access(binary, os.X_OK):
        problems.append("Regolith is not executable")
    payload = stage / "Bin"
    if payload.is_dir():
        present = {entry.name for entry in payload.iterdir()}
        if present != STAGE_BIN_ENTRIES:
            problems.append(
                f"Bin/ entries are {sorted(present)}, expected {sorted(STAGE_BIN_ENTRIES)}"
            )
        else:
            if not (payload / "libpdfium.so").is_file():
                problems.append("Bin/libpdfium.so is not a file")
            if not (payload / "share").is_dir():
                problems.append("Bin/share is not a directory")
    else:
        problems.append("Bin/ is missing")
    data = stage / "Data"
    if data.is_dir():
        present = {entry.name for entry in data.iterdir()}
        if present != STAGE_DATA_ENTRIES:
            problems.append(
                f"Data/ entries are {sorted(present)}, expected {sorted(STAGE_DATA_ENTRIES)}"
            )
        else:
            for name in ("Cache", "Logs", "Models", "State"):
                if not (data / name).is_dir():
                    problems.append(f"Data/{name} is not a directory")
            if not (data / "settings.toml").is_file():
                problems.append("Data/settings.toml is not a file")
    else:
        problems.append("Data/ is missing")
    return problems


def test_vault_entries(stage: pathlib.Path) -> list[str]:
    """Anything still under Data/Cache/test-vaults; a closed test vault must leave none."""
    base = stage / "Data" / "Cache" / "test-vaults"
    if not base.exists():
        return []
    return sorted(str(entry.relative_to(base)) for entry in base.rglob("*"))


def make_guards(root: pathlib.Path) -> dict[str, pathlib.Path]:
    guards = {
        name: root / name
        for name in ("home", "config", "state", "cache", "data", "runtime", "tmp", "cwd")
    }
    for path in guards.values():
        path.mkdir(parents=True, exist_ok=True)
    guards["runtime"].chmod(0o700)
    return guards


def app_env(
    base_env: dict[str, str],
    guards: dict[str, pathlib.Path],
    display: str | None = None,
) -> dict[str, str]:
    """An environment with no developer paths: isolated HOME/XDG/TMPDIR and no Wayland display."""
    env = dict(base_env)
    for key in REMOVED_ENV:
        env.pop(key, None)
    env.update(
        HOME=str(guards["home"]),
        XDG_CONFIG_HOME=str(guards["config"]),
        XDG_STATE_HOME=str(guards["state"]),
        XDG_CACHE_HOME=str(guards["cache"]),
        XDG_DATA_HOME=str(guards["data"]),
        XDG_RUNTIME_DIR=str(guards["runtime"]),
        TMPDIR=str(guards["tmp"]),
        TMP=str(guards["tmp"]),
        TEMP=str(guards["tmp"]),
        LIBGL_ALWAYS_SOFTWARE="1",
        REGOLITH_NO_REVEAL="1",
        REGOLITH_NO_OPEN_URL="1",
        USER="release-smoke",
        LOGNAME="release-smoke",
    )
    if display is not None:
        env["DISPLAY"] = display
    return env


def outside_entries(guards: dict[str, pathlib.Path]) -> list[str]:
    """Files or folders that appeared in the empty folders outside the install directory."""
    found: list[str] = []
    for name, root in sorted(guards.items()):
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*")):
            found.append(f"{name}/{path.relative_to(root).as_posix()}")
    return found


def log_text(directory: pathlib.Path) -> str:
    if not directory.is_dir():
        return ""
    return "".join(
        path.read_text(encoding="utf-8", errors="replace")
        for path in sorted(directory.glob("*.log"))
    )


def wait_for(predicate, timeout: float, what: str) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.1)
    raise RuntimeError(f"timed out waiting for {what}")


def parse_copy_path(text: str, marker: str, stage: pathlib.Path) -> pathlib.Path:
    matches = re.findall(re.escape(marker) + r"(.+)", text)
    if not matches:
        raise RuntimeError(f"the app log has no {marker!r} line")
    path = pathlib.Path(matches[-1].strip())
    expected = (stage / "Data" / "Cache" / "test-vaults").resolve()
    if path.parent.resolve() != expected or not COPY_NAME.match(path.name):
        raise RuntimeError(
            f"{marker!r} named {path}, not a test-vault-<16 hex> folder under {expected}"
        )
    return path


def tail(text: str, limit: int = 80) -> str:
    lines = text.splitlines()
    return "\n".join(lines[-limit:])


def resolve_tool(
    base_env: dict[str, str], env_key: str, name: str, local: pathlib.Path | None = None
) -> str | None:
    override = base_env.get(env_key)
    if override:
        return override if pathlib.Path(override).is_file() else None
    found = shutil.which(name, path=base_env.get("PATH"))
    if found:
        return found
    if local is not None and local.is_file():
        return str(local)
    return None


class Xvfb:
    """A private X server for the CLI smoke; no owner display is ever touched."""

    def __init__(self, binary: str, log_path: pathlib.Path):
        self.binary = binary
        self.log_path = log_path
        self.log = None
        self.process = None

    def __enter__(self):
        self.log = self.log_path.open("w", encoding="utf-8")
        self.process = subprocess.Popen(
            [
                self.binary,
                "-screen",
                "0",
                "1920x1080x24",
                "-nolisten",
                "tcp",
                "-ac",
                "-displayfd",
                "1",
            ],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            start_new_session=True,
        )
        ready, _, _ = select.select([self.process.stdout], [], [], 15)
        if not ready:
            self._stop()
            raise RuntimeError(f"Xvfb did not report a display; see {self.log_path}")
        line = self.process.stdout.readline().strip()
        if not line.isdigit():
            self._stop()
            raise RuntimeError(f"Xvfb did not report a display number ({line!r}); see {self.log_path}")
        self.display = f":{line}"
        return self

    def _stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        if self.process and self.process.stdout:
            self.process.stdout.close()
        if self.log:
            self.log.close()

    def __exit__(self, *_exc):
        self._stop()
        return False


def run_xdotool(
    binary: str, args: list[str], env: dict[str, str], timeout: float = 15
) -> subprocess.CompletedProcess:
    return subprocess.run(
        [binary, *args],
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )


def process_tree(pid: int, proc_root: pathlib.Path = pathlib.Path("/proc")) -> list[int]:
    """Return `pid` and every live descendant, parent first.

    The AppImage type2 runtime forks the real application and waits for it, so the window belongs
    to a child when an AppImage is launched with `APPIMAGE_EXTRACT_AND_RUN=1`. Linux exposes the
    children under `/proc/<pid>/task/<pid>/children`; elsewhere only `pid` itself is returned.
    """
    found = [pid]
    index = 0
    while index < len(found):
        current = found[index]
        index += 1
        try:
            raw = (proc_root / str(current) / "task" / str(current) / "children").read_text(
                encoding="ascii"
            )
        except OSError:
            continue
        for token in raw.split():
            if token.isdigit():
                child = int(token)
                if child not in found:
                    found.append(child)
    return found


def window_ids(xdotool: str, pid: int, env: dict[str, str]) -> list[str]:
    """Visible X11 window ids owned by the launched app or an AppImage runtime child."""
    windows: list[str] = []
    for candidate in process_tree(pid):
        found = run_xdotool(
            xdotool, ["search", "--onlyvisible", "--pid", str(candidate)], env
        )
        windows.extend(found.stdout.split())
    return windows


def send_key(
    xdotool: str,
    pid: int,
    chord: str,
    log_dir: pathlib.Path,
    env: dict[str, str],
    marker: str,
    timeout: float,
) -> None:
    """Focus the app window, send one chord, and wait for its action marker."""
    def focus() -> None:
        windows = window_ids(xdotool, pid, env)
        if windows:
            run_xdotool(xdotool, ["windowfocus", "--sync", windows[-1]], env)
            time.sleep(0.2)

    seen = log_text(log_dir).count("resolved ")
    focus()
    run_xdotool(xdotool, ["key", "--clearmodifiers", chord], env)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if log_text(log_dir).count("resolved ") > seen:
            break
        time.sleep(0.1)
    else:
        focus()
        run_xdotool(xdotool, ["key", "--clearmodifiers", chord], env)
    wait_for(lambda: marker in log_text(log_dir), timeout, f"{marker!r} after {chord}")


def run_cli_smoke(
    stage: pathlib.Path,
    scratch: pathlib.Path,
    base_env: dict[str, str],
    xdotool: str,
    xvfb: str,
    expected_version: str,
    fresh_data: bool = False,
) -> None:
    guards = make_guards(scratch / ("cli-fresh-outside" if fresh_data else "cli-outside"))
    log_dir = stage / "Data" / "Logs"
    with Xvfb(xvfb, scratch / "cli-xvfb.log") as display:
        env = app_env(base_env, guards, display.display)
        version = subprocess.run(
            [str(stage / "Regolith"), "--version"],
            cwd=guards["cwd"],
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        expected = f"Regolith {expected_version}"
        if version.returncode != 0 or version.stdout.strip() != expected:
            raise RuntimeError(
                f"--version exited {version.returncode} with {version.stdout!r} "
                f"(stderr {version.stderr!r}), expected {expected!r}"
            )
        output_path = scratch / "cli-app.log"
        with output_path.open("w", encoding="utf-8") as output:
            process = subprocess.Popen(
                [str(stage / "Regolith"), "--test-vault"],
                cwd=guards["cwd"],
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
            try:
                wait_for(
                    lambda: "opened a copy of the test vault at" in log_text(log_dir)
                    and "vault    opened," in log_text(log_dir),
                    40,
                    "the embedded test vault to open from --test-vault",
                )
                text = log_text(log_dir)
                copy = parse_copy_path(text, "opened a copy of the test vault at ", stage)
                assert_same_fixture(copy, ROOT / "test_vaults" / "test_vault_primary")
                wait_for(
                    lambda: bool(window_ids(xdotool, process.pid, env)),
                    20,
                    "the --test-vault window",
                )
                time.sleep(1.0)
                send_key(
                    xdotool,
                    process.pid,
                    "ctrl+alt+q",
                    log_dir,
                    env,
                    "vault    closed",
                    20,
                )
                wait_for(
                    lambda: "deleted temporary test vault copy at" in log_text(log_dir),
                    20,
                    "the temporary test-vault copy to be deleted on close",
                )
                deleted = parse_copy_path(
                    log_text(log_dir), "deleted temporary test vault copy at ", stage
                )
                if deleted != copy:
                    raise RuntimeError(f"closed {deleted}, but the opened copy was {copy}")
                wait_for(lambda: not copy.exists(), 10, "the deleted test-vault folder to vanish")
                if test_vault_entries(stage):
                    raise RuntimeError(
                        f"the closed test vault left {test_vault_entries(stage)} under test-vaults"
                    )
                send_key(xdotool, process.pid, "ctrl+q", log_dir, env, "command  quit", 15)
                try:
                    code = process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    raise RuntimeError("the app did not quit after Ctrl+Q") from None
                if code != 0:
                    raise RuntimeError(f"the app exited {code} after Quit; see {output_path}")
                wait_for(
                    lambda: "exit     code 0" in log_text(log_dir),
                    5,
                    "the exit line in Data/Logs",
                )
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
    label = "CLI --test-vault after deleting Data/" if fresh_data else "CLI --test-vault"
    check_clean(stage, guards, label)
    if fresh_data:
        settings = stage / "Data" / "settings.toml"
        if settings.read_text(encoding="utf-8") != "":
            raise RuntimeError("the recreated Data/settings.toml is not empty")
        for name in ("Cache", "Logs", "Models", "State"):
            if not (stage / "Data" / name).is_dir():
                raise RuntimeError(f"the recreated Data/{name} folder is missing")
    print(
        (
            "release smoke: deleting Data/ and launching recreated the fresh skeleton and "
            "opened the embedded test-vault copy"
            if fresh_data
            else "release smoke: CLI --test-vault opened the embedded fixture copy and deleted it on close"
        ),
        flush=True,
    )


def write_app_wrapper(path: pathlib.Path, app: pathlib.Path, guards: dict[str, pathlib.Path]) -> None:
    """A launcher that gives the app its isolated environment without isolating sway/x11_capture.

    The harness and its compositor write their own temporary and Mesa shader caches; they must not
    pollute the guards, and the guards must not be reported as app writes. The wrapper keeps the
    harness's DISPLAY and replaces HOME/XDG/TMPDIR with the guards before execing the staged binary."""
    isolated = app_env({}, guards)
    lines = [
        "#!/bin/sh",
        "# Generated by scripts/release_smoke.py: isolate the app from the harness environment.",
        "set -eu",
        "unset " + " ".join(key for key in REMOVED_ENV if key != "DISPLAY"),
    ]
    for key in (
        "HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_RUNTIME_DIR",
        "TMPDIR",
        "TMP",
        "TEMP",
        "USER",
        "LOGNAME",
        "LIBGL_ALWAYS_SOFTWARE",
        "REGOLITH_NO_REVEAL",
        "REGOLITH_NO_OPEN_URL",
    ):
        if key in isolated:
            lines.append(f"export {key}={shlex.quote(isolated[key])}")
    lines.append(f'exec {shlex.quote(str(app))} "$@"')
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    path.chmod(0o755)


def run_menu_smoke(
    stage: pathlib.Path,
    scratch: pathlib.Path,
    base_env: dict[str, str],
    tools: dict[str, str],
) -> None:
    guards = make_guards(scratch / "menu-outside")
    wrapper = scratch / "menu-app-wrapper.sh"
    write_app_wrapper(wrapper, stage / "Regolith", guards)
    # Sway and x11_capture keep a harness environment of their own. Sway's IPC socket lives
    # under `<REGOLITH_TMP>/regolith-x11-batch-.../runtime/sway-ipc.<uid>.<pid>.sock`, so the
    # harness temp must stay short: the artifact suite points REGOLITH_TMP at its long log
    # folder to keep failed smoke output, which would push the socket past the 107-byte
    # AF_UNIX sun_path limit.
    harness_guards = make_guards(scratch / "menu-harness-env")
    env = app_env(base_env, harness_guards)
    out = scratch / "menu-out"
    command = [
        sys.executable,
        str(ROOT / "scripts" / "x11_capture.py"),
        "--scenario",
        "menu-rows",
        "--out",
        str(out),
        "--app",
        str(wrapper),
        "--vault",
        str(ROOT / "test_vaults" / "test_vault_primary"),
        "--app-cwd",
        str(guards["cwd"]),
    ]
    harness_base = pathlib.Path(tempfile.gettempdir())
    if len(str(harness_base)) > 40:
        harness_base = pathlib.Path("/tmp")
    harness_base.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="rs-", dir=harness_base) as harness_tmp:
        for key in ("TMPDIR", "TMP", "TEMP", "REGOLITH_TMP"):
            env[key] = harness_tmp
        for key, value in tools.items():
            env[key] = value
        result = subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=600,
            check=False,
        )
    (scratch / "menu-harness.log").write_text(
        result.stdout + ("\n--- stderr ---\n" + result.stderr if result.stderr else ""),
        encoding="utf-8",
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"x11_capture menu-rows exited {result.returncode}; see {scratch / 'menu-harness.log'}:\n"
            + tail(result.stdout + "\n" + result.stderr)
        )
    log_dir = out / "app-log"
    text = log_text(log_dir)
    if f"exe {stage / 'Regolith'}" not in text or f"cwd {guards['cwd']}" not in text:
        raise RuntimeError(
            "the menu-rows app log does not show the staged binary running from the empty working folder"
        )
    opened = parse_copy_path(text, "opened a copy of the test vault at ", stage)
    deleted = parse_copy_path(text, "deleted temporary test vault copy at ", stage)
    if opened != deleted:
        raise RuntimeError(f"File -> Open test vault opened {opened} but closed {deleted}")
    if opened.exists():
        raise RuntimeError(f"File -> Close test vault left its temporary copy behind: {opened}")
    if "test vault opens" not in text or "test vault closes" not in text:
        raise RuntimeError("the menu-rows log is missing the test-vault open/close markers")
    if test_vault_entries(stage):
        raise RuntimeError(
            f"the closed test vault left {test_vault_entries(stage)} under test-vaults"
        )
    check_clean(stage, guards, "File -> Open test vault")
    print(
        "release smoke: File -> Open test vault opened the embedded fixture copy and deleted it on close",
        flush=True,
    )


def check_clean(stage: pathlib.Path, guards: dict[str, pathlib.Path], label: str) -> None:
    problems = stage_problems(stage)
    if problems:
        raise RuntimeError(f"{label}: {problems}")
    entries = outside_entries(guards)
    if entries:
        raise RuntimeError(
            f"{label}: the app wrote outside its Data folder: {entries[:20]}"
            + (f" (+{len(entries) - 20} more)" if len(entries) > 20 else "")
        )


def find_pdfium(app: pathlib.Path, explicit: str | None) -> pathlib.Path | None:
    """The library to stage: explicit --pdfium, then REGOLITH_PDFIUM, then the repo conventions."""
    if explicit:
        path = pathlib.Path(explicit)
        return path if path.is_file() else None
    env = os.environ.get("REGOLITH_PDFIUM")
    if env:
        path = pathlib.Path(env)
        return path if path.is_file() else None
    candidates = [
        app.parent / "Bin" / "libpdfium.so",
        app.parent / "libpdfium.so",
        ROOT / "libpdfium.so",
        ROOT / "target" / "debug" / "libpdfium.so",
        ROOT.parent / "tmp" / "lib" / "libpdfium.so",
        ROOT.parent / "tmp" / "libpdfium.so",
    ]
    for path in candidates:
        if path.is_file():
            return path
    return None


def resolve_tools(base_env: dict[str, str]) -> tuple[dict[str, str], str, str]:
    home = pathlib.Path(base_env.get("HOME") or pathlib.Path.home())
    local_sway = home / ".local" / "share" / "regolith-sway" / "usr" / "bin"
    wanted = [
        ("sway", "SWAY_BIN", "sway", local_sway / "sway"),
        ("swaymsg", "SWAYMSG_BIN", "swaymsg", local_sway / "swaymsg"),
        ("xdotool", "XDOTOOL_BIN", "xdotool", None),
        ("grim", "GRIM_BIN", "grim", None),
        ("identify", "IDENTIFY_BIN", "identify", None),
        ("gm", "GM_BIN", "gm", None),
        ("xclip", "XCLIP_BIN", "xclip", None),
    ]
    tools: dict[str, str] = {}
    missing: list[str] = []
    for name, env_key, binary, local in wanted:
        found = resolve_tool(base_env, env_key, binary, local)
        if found:
            tools[env_key] = found
        elif name in ("sway", "swaymsg", "xdotool", "grim"):
            missing.append(name)
    xdotool = tools.get("XDOTOOL_BIN", "")
    xvfb = resolve_tool(base_env, "XVFB_BIN", "Xvfb")
    if not xvfb:
        missing.append("Xvfb")
    if missing:
        raise RuntimeError(
            "missing required release-smoke tools: "
            + ", ".join(missing)
            + " (scripts/install_headless_sway.sh; dnf install xdotool grim xorg-x11-server-Xvfb)"
        )
    return tools, xdotool, xvfb


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--app", default=None, help="release binary to stage and run")
    parser.add_argument(
        "--install",
        default=None,
        help="extracted release install directory to stage and smoke instead of --app/--pdfium",
    )
    parser.add_argument("--pdfium", default=None, help="libpdfium.so to stage in Bin/")
    parser.add_argument("--keep", action="store_true",
                        help="keep the temporary staging and guard folders for inspection")
    args = parser.parse_args()
    if bool(args.app) == bool(args.install):
        parser.error("give exactly one of --app or --install")

    app = None
    pdfium = None
    if args.app:
        app = pathlib.Path(args.app).resolve()
        if not app.is_file():
            print(f"release smoke: the app binary is missing: {app}", file=sys.stderr)
            return 1
        found_pdfium = find_pdfium(app, args.pdfium)
        if found_pdfium is None:
            named = (
                args.pdfium
                or os.environ.get("REGOLITH_PDFIUM")
                or str(app.parent / "Bin" / "libpdfium.so")
            )
            print(
                f"release smoke: libpdfium.so is missing ({named}); pass --pdfium PATH or set REGOLITH_PDFIUM",
                file=sys.stderr,
            )
            return 1
        pdfium = found_pdfium.resolve()
    install_source = pathlib.Path(args.install).resolve() if args.install else None
    if install_source is not None and not install_source.is_dir():
        print(f"release smoke: the extracted install is missing: {install_source}", file=sys.stderr)
        return 1
    base_env = dict(os.environ)
    try:
        tools, xdotool, xvfb = resolve_tools(base_env)
    except RuntimeError as error:
        print(f"release smoke: {error}", file=sys.stderr)
        return 1

    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    scratch = pathlib.Path(
        tempfile.mkdtemp(prefix="regolith-release-smoke-", dir=TMP_ROOT)
    ).resolve()
    succeeded = False
    try:
        version = workspace_version()
        staged = stage_root(scratch)
        if install_source is not None:
            cli_stage = stage_install_from(install_source, staged / "cli-install")
            menu_stage = stage_install_from(install_source, staged / "menu-install")
        else:
            cli_stage = stage_install(staged / "cli-install", app, pdfium)
            menu_stage = stage_install(staged / "menu-install", app, pdfium)
        for stage in (cli_stage, menu_stage):
            problems = stage_problems(stage)
            if problems:
                raise RuntimeError(f"staged install is wrong: {problems}")
            probe = stage / "Data" / "State" / "run" / "regolith-0123456789abcdef.sock"
            if len(str(probe)) <= 107:
                raise RuntimeError(f"the smoke install path is not long enough: {probe}")
        print(f"release smoke: staged portable layout for Regolith {version} under {staged}", flush=True)
        run_cli_smoke(cli_stage, scratch, base_env, xdotool, xvfb, version)
        shutil.rmtree(cli_stage / "Data")
        if (cli_stage / "Data").exists():
            raise RuntimeError("could not delete Data/ before the fresh-start launch")
        run_cli_smoke(cli_stage, scratch, base_env, xdotool, xvfb, version, fresh_data=True)
        run_menu_smoke(menu_stage, scratch, base_env, tools)
        succeeded = True
        print(
            "release smoke: PASS (portable layout, fresh Data/ start, embedded test vault, "
            "no writes outside Data/)",
            flush=True,
        )
        return 0
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        print(f"release smoke: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if args.keep or not succeeded:
            print(f"release smoke: scratch kept at {scratch}", file=sys.stderr)
        else:
            shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
