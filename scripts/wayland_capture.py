#!/usr/bin/env python3
"""Headless sway (Wayland) screen capture of the real Regolith window.

    python3 scripts/wayland_capture.py --out Logs/<run>/screenshots --vault test_vaults/test_vault_primary
    python3 scripts/wayland_capture.py --app target/debug/regolith --out /tmp/shots --keys-only

No root, no X server and no DRM device are needed: sway's wlroots headless backend makes a virtual
output, the app runs in it, grim reads that output with wlr-screencopy and wtype sends keys through
sway's virtual keyboard. A private XDG_RUNTIME_DIR and a copy of the vault keep the run isolated, so
an accidental edit while exercising the UI cannot touch the repository's vault.

Prerequisites: sway (see scripts/install_headless_sway.sh), grim, wtype, ImageMagick's `identify`
(optional, for the colour counts). Each can be overridden by SWAY_BIN, GRIM_BIN, WTYPE_BIN. The app
binary must be built with `cargo build -p regolith-markdown-app --features window`.

The manifest written to <out>/manifest.json lists every picture with its colour count, so a test can
assert that the window actually drew and that a key changed what was on screen. The pictures are for
a person to look at; the headless GPUI harness in tests/screenshots.rs stays in the normal test suite.
"""

import argparse
import glob
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Scratch files stay in the shared temporary folder, never /tmp (AGENTS.md rule 12).
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
LOCAL_SWAY = pathlib.Path.home() / ".local" / "share" / "regolith-sway" / "usr" / "bin" / "sway"
OUTPUT = "HEADLESS-1"
RESOLUTION = "1920x1080"
# wtype treats a bare string as text: "Escape" would type six letters. These are sent as named keys.
NAMED_KEYS = {"Escape", "Return", "Tab", "BackSpace", "Delete", "space", "Up", "Down", "Left", "Right", "F2"}
# wtype's plain "Return" is not recognised by this GPUI build, but its keypad Enter is (D137).
KEYMAP = {"Enter": "KP_Enter", "Return": "KP_Enter", "f2": "F2"}


def find_tool(env_name: str, name: str, local: pathlib.Path | None = None) -> str | None:
    """The tool to run: an environment override, then PATH, then a locally installed copy."""
    override = os.environ.get(env_name)
    if override:
        return override if pathlib.Path(override).is_file() else None
    found = shutil.which(name)
    if found:
        return found
    if local is not None and local.is_file():
        return str(local)
    return None


def sway_config() -> str:
    """A minimal config: no Xwayland, no bar and no status command. The virtual output is black until
    the app maps its window, which is useful: a solid-colour capture means nothing drew."""
    return f"xwayland disable\noutput {OUTPUT} mode {RESOLUTION}\n"


def wtype_args(chord: str, delay_ms: int = 150) -> list[str]:
    """The wtype arguments for a key chord such as `ctrl+alt+t` or `shift+f`.

    wtype sends press and release events with no gap by default; GPUI saw no modifier state when the
    key arrived and ignored the chord. A delay after each modifier and after the key makes the
    compositor deliver them as separate events (confirmed in a headless sway session, 2026-11-22).
    """
    parts = chord.split("+")
    modifiers, key = parts[:-1], parts[-1]
    args: list[str] = []
    for modifier in modifiers:
        args += ["-M", modifier, "-s", str(delay_ms)]
    args += [key]
    if modifiers:
        args += ["-s", str(delay_ms)]
    for modifier in reversed(modifiers):
        args += ["-m", modifier]
    return args


def window_pids(tree: str) -> set[int]:
    """The pids of mapped toplevels in a `swaymsg -t get_tree` reply. Pure, so it has a unit test."""
    try:
        data = json.loads(tree)
    except (ValueError, TypeError):
        return set()

    def walk(node):
        if not isinstance(node, dict):
            return
        if node.get("shell") == "xdg_shell" and isinstance(node.get("pid"), int):
            yield node["pid"]
        for kind in ("nodes", "floating_nodes"):
            for child in node.get(kind, []) or []:
                yield from walk(child)

    return set(walk(data))


def colour_count(path: pathlib.Path, identify: str | None,
                 graphicsmagick: str | None = None) -> int:
    """How many colours a PNG has; -1 when no tool is installed. A blank output is 1.
    GraphicsMagick counts the same pixels in about a tenth of ImageMagick's time, so it is used
    when it is present (D222)."""
    if graphicsmagick:
        command = [graphicsmagick, "identify", "-format", "%k", str(path)]
    elif identify:
        command = [identify, "-format", "%k", str(path)]
    else:
        return -1
    try:
        result = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        return int(result.stdout.strip()) if result.returncode == 0 else -1
    except (OSError, ValueError):
        return -1


def wait_for(predicate, timeout: float, what: str) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.2)
    print(f"timed out waiting for {what}", file=sys.stderr)
    return False


class HeadlessSway:
    """A private headless sway compositor and its output, started and stopped with the context."""

    def __init__(self, sway_bin: str, runtime: pathlib.Path, log_dir: pathlib.Path,
                 log_name: str = "sway.log"):
        self.sway_bin = sway_bin
        self.runtime = runtime
        # Parallel shards each write their own compositor log (D221); the single-session
        # harness keeps the name the rest of the suite asserts on.
        self.log = (log_dir / log_name).open("w", encoding="utf-8")
        self.config = runtime / "config"
        self.process = None

    def __enter__(self):
        self.runtime.mkdir(parents=True, exist_ok=True)
        os.chmod(self.runtime, 0o700)
        self.config.write_text(sway_config(), encoding="utf-8")
        env = dict(os.environ)
        env.update(
            XDG_RUNTIME_DIR=str(self.runtime),
            XDG_SESSION_TYPE="wayland",
            WLR_BACKENDS="headless",
            WLR_HEADLESS_OUTPUTS="1",
            WAYLAND_DISPLAY="wayland-1",
        )
        env.pop("SWAYSOCK", None)
        self.process = subprocess.Popen(
            [self.sway_bin, "-c", str(self.config)],
            stdin=subprocess.DEVNULL,
            stdout=self.log,
            stderr=subprocess.STDOUT,
            env=env,
            start_new_session=True,
        )
        if not wait_for(lambda: (self.runtime / "wayland-1").exists(), 10, "the sway socket"):
            raise RuntimeError(f"sway did not start; see {self.log.name}")
        sockets = sorted(glob.glob(str(self.runtime / f"sway-ipc.{os.getuid()}.*.sock")))
        if not sockets:
            raise RuntimeError("sway started but left no IPC socket")
        self.env = dict(env, SWAYSOCK=sockets[0])
        return self

    def __exit__(self, *_exc):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        self.log.close()
        return False

    def run(self, args: list[str], timeout: int = 30, env: dict | None = None):
        return subprocess.run(args, env=env or self.env, capture_output=True, text=True, timeout=timeout)

    def windows(self) -> set[int]:
        result = self.run([SWAYMSG, "-t", "get_tree"])
        return window_pids(result.stdout) if result.returncode == 0 else set()

    def capture(self, path: pathlib.Path) -> None:
        result = self.run([GRIM, "-o", OUTPUT, str(path)])
        if result.returncode != 0 or not path.is_file():
            raise RuntimeError(f"grim could not capture {OUTPUT}: {result.stderr.strip()}")

    def key(self, chord_or_text: str, delay_ms: int = 300) -> None:
        if "+" in chord_or_text:
            args = wtype_args(chord_or_text, delay_ms)
        else:
            name = KEYMAP.get(chord_or_text, chord_or_text)
            if name in NAMED_KEYS or name == "KP_Enter":
                # No -s here: wtype's press/release delay makes GPUI treat named keys as held. Named keys
                # are occasionally lost by the virtual keyboard; callers that need one to land retry.
                args = ["-P", name, "-p", name]
            else:
                args = [chord_or_text]
        result = self.run([WTYPE, *args])
        if result.returncode != 0:
            raise RuntimeError(f"wtype failed for {chord_or_text!r}: {result.stderr.strip()}")


# Filled in by main() after the tools are found; the helpers above take no globals so they can be tested.
SWAYMSG = GRIM = WTYPE = ""


def scenario(
    sway: HeadlessSway,
    out: pathlib.Path,
    identify: str | None,
    settle: float,
    app_log_dir: pathlib.Path,
    graphicsmagick: str | None = None,
) -> list[dict]:
    """Note -> formatting -> search -> palette -> slash menu -> graph. Each step is captured
    after a settle because blocks draw on a later frame (REQ-BLK-17). Key delivery is checked against
    the app's own log and retried: an occasional chord is lost by the virtual keyboard (D137)."""
    captures = []

    def logged_since(offsets: dict) -> str:
        text = ""
        for path in sorted(app_log_dir.glob("*.log")):
            with path.open(encoding="utf-8", errors="replace") as handle:
                handle.seek(offsets.get(path, 0))
                text += handle.read()
                offsets[path] = handle.tell()
        return text

    def press(key: str, marker: str | None = None):
        offsets = {p: p.stat().st_size for p in app_log_dir.glob("*.log")}
        for attempt in range(3):
            sway.key(key)
            # GPUI moves focus on the frame after a new control appears; sending the next key too soon
            # loses chords (they resolve to "no action" in the app log).
            time.sleep(0.7 if attempt == 0 else 1.2)
            if not marker or marker in logged_since(offsets):
                return
        print(f"WARNING: {key!r} never logged {marker!r}; the capture may not show that screen", file=sys.stderr)

    def shot(name: str):
        path = out / f"{name}.png"
        time.sleep(settle)
        sway.capture(path)
        captures.append(
            {"name": name, "path": str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path),
             "colours": colour_count(path, identify, graphicsmagick),
             "bytes": path.stat().st_size}
        )
        print(f"captured {path.name} ({captures[-1]['colours']} colours, {captures[-1]['bytes']} bytes)")

    shot("01-note")
    # D213 makes the app dark only, so there is no theme toggle to drive. The formatting bar is the
    # first key that visibly changes the note; the rest of the keys open the text-box screens.
    press("ctrl+alt+b", "ToggleFormatting")
    shot("02-formatting")
    # The text-box screens work while a note is focused. The graph is last: it has no Escape binding
    # and is closed with its own button, which a keyboard-only harness cannot press.
    # Opening another screen replaces the current overlay, so no Escape is needed between them.
    # Escape via a virtual keyboard is occasionally lost; relying on it made captures flaky.
    press("ctrl+shift+f", "OpenSearch")
    sway.key("chart")
    shot("03-search")
    press("ctrl+shift+p", "CommandPalette")
    sway.key("print")
    shot("04-palette")
    press("ctrl+alt+i", "OpenSlashMenu")
    shot("05-slash-menu")
    press("ctrl+alt+g", "ShowLocalGraph")
    shot("06-graph")
    return captures


def run_capture(args) -> dict:
    global SWAYMSG, GRIM, WTYPE
    sway_bin = find_tool("SWAY_BIN", "sway", LOCAL_SWAY)
    SWAYMSG = find_tool("SWAYMSG_BIN", "swaymsg", LOCAL_SWAY.with_name("swaymsg"))
    GRIM = find_tool("GRIM_BIN", "grim")
    WTYPE = find_tool("WTYPE_BIN", "wtype")
    identify = find_tool("IDENTIFY_BIN", "identify")
    graphicsmagick = find_tool("GM_BIN", "gm")
    missing = [name for name, path in [("sway", sway_bin), ("swaymsg", SWAYMSG),
                                       ("grim", GRIM), ("wtype", WTYPE)] if not path]
    if missing:
        raise RuntimeError(
            f"missing {', '.join(missing)}; install sway with scripts/install_headless_sway.sh "
            "and install grim and wtype from the distribution"
        )

    app = pathlib.Path(args.app).resolve()
    if not app.is_file():
        raise RuntimeError(f"the app binary is missing: {app}; build it with "
                           "`cargo build -p regolith-markdown-app --features window`")
    vault = pathlib.Path(args.vault).resolve()
    if not vault.is_dir():
        raise RuntimeError(f"the vault is missing: {vault}")

    out = pathlib.Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="regolith-wayland-", dir=TMP_ROOT) as scratch:
        scratch_dir = pathlib.Path(scratch)
        runtime = scratch_dir / "runtime"
        work_vault = scratch_dir / "vault"
        shutil.copytree(vault, work_vault)
        # Keep settings in the scratch state dir so the capture never writes the developer's real
        # preferences (D137). D213 is dark only, so no theme value is written.
        settings = scratch_dir / "state" / "regolith" / "settings.toml"
        settings.parent.mkdir(parents=True, exist_ok=True)
        # Underlines depend on the dictionaries of the machine (E23).
        settings.write_text('spelling = "off"\n', encoding="utf-8")
        app_log = out / "app-log"
        app_log.mkdir(parents=True, exist_ok=True)
        with HeadlessSway(sway_bin, runtime, out) as sway:
            env = dict(sway.env)
            env["LIBGL_ALWAYS_SOFTWARE"] = "1"
            # Keep settings, the recent list and the index in the scratch dir too: this harness must
            # not write into the developer's real state folder (D137).
            env["XDG_STATE_HOME"] = str(scratch_dir / "state")
            # D336: a clicked web/mail link asks the OS opener; in the harness it must only log.
            env["REGOLITH_NO_OPEN_URL"] = "1"
            env.pop("WAYLAND_DISPLAY", None)
            process = subprocess.Popen(
                [str(app), str(work_vault), "--log-dir", str(app_log)],
                stdin=subprocess.DEVNULL,
                stdout=(out / "app.log").open("w", encoding="utf-8"),
                stderr=subprocess.STDOUT,
                env=dict(env, WAYLAND_DISPLAY="wayland-1"),
                start_new_session=True,
            )
            try:
                if not wait_for(lambda: process.pid in sway.windows(), 30, "the app window"):
                    raise RuntimeError(f"the app did not map a window; see {out / 'app.log'}")
                captures = scenario(sway, out, identify, args.settle, app_log, graphicsmagick)
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
    manifest = {
        "app": str(app), "vault": str(vault), "output": OUTPUT, "resolution": RESOLUTION,
        "steps": captures, "app_log": str(app_log),
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", default="Logs/unlogged/screenshots", help="folder for PNGs, logs and manifest.json")
    parser.add_argument("--vault", default="test_vaults/test_vault_primary", help="vault to open in the app")
    parser.add_argument("--app", default="target/debug/regolith", help="window-enabled app binary")
    parser.add_argument("--settle", type=float, default=1.0, help="seconds to wait before each capture")
    args = parser.parse_args(argv)
    try:
        manifest = run_capture(args)
    except (RuntimeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"wayland capture failed: {error}", file=sys.stderr)
        return 1
    print(f"wrote {len(manifest['steps'])} pictures to {pathlib.Path(args.out).resolve()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
