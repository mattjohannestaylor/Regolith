#!/usr/bin/env python3
"""Drive the real Regolith window with a mouse in a Podman container (D137, D138).

A container gets no host pointer: Podman has to be given `/dev/input/*` or `/dev/uinput`
explicitly, and no Wayland protocol lets one compositor inject input into another
compositor's seat. The portable route inside a nested session is X11's XTEST extension:
sway's Xwayland maps XTEST events onto its seat, and GPUI's X11 backend listens for XI2
events on all device groups, so `xdotool` clicks and keys reach the actual window.

Run sway with Xwayland **enabled** (unlike `wayland_capture.py`, which disables it), launch
the app with `DISPLAY` set and `WAYLAND_DISPLAY` removed so GPUI picks its X11 backend, and
capture the sway output with grim. Scratch files live under the system temp directory (or
`$REGOLITH_TMP`): the harness vaults are deleted after each scenario, and the app's synced
writes must not stall on the shared-folder filesystem (D317, owner decision superseding
AGENTS.md rule 12 for harness scratch; inspectable outputs still go to `Logs/` via `--out`).
Nothing is installed system-wide and the repository's vault is copied.

Prerequisites: the locally unpacked sway (`scripts/install_headless_sway.sh`), grim,
xdotool, and ImageMagick's `identify` (optional). Override the tools with SWAY_BIN,
GRIM_BIN, XDOTOOL_BIN and IDENTIFY_BIN.

Usage:
    python3 scripts/x11_capture.py --out Logs/<run>/x11-screenshots [--scenario NAME]
    XDOTOOL_BIN=/path/to/xdotool python3 scripts/x11_capture.py --out DIR --scenario appearance-all

`--all` runs every scenario in one sway session. To shorten the wall-clock time it takes, split the
same suite across parallel processes with `--all --shards N --shard I`: each shard starts its own
sway and Xwayland, claims its own display under a short lock, and runs a disjoint slice of the
scenarios (`index::N`), so every scenario still runs exactly once (D221). A scenario that stops
making progress fails by name when it passes `--scenario-budget` seconds.
"""

import argparse
import contextlib
import copy
import fcntl
import hashlib
import json
import os
import re
import select
import shlex
import signal
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
from contextlib import nullcontext

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from menu_rows import row_heights
import release_smoke
import wayland_capture as wayland

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP") or tempfile.gettempdir())
OUTPUT = "HEADLESS-1"
# Owner, 2026-12-25: 1920x1080 is the size that counts, so it is the one to test and look at.
SIZE = "1920 1080"
# The portal chooser's bottom-right Select button. It is greyed in Recent view and enabled once a
# real folder is open, so its pixels are the delivery receipt for Home/Return (D360). The region
# includes the label for both the folder chooser ("Select"/"Choose a folder...") and file chooser
# ("Select"), whose button sits a few pixels lower for the read-only checkbox.
# All regions use grim's `X,Y WxH` geometry so `-g` captures them directly.
PORTAL_BUTTON_REGION = "1295,912 210x52"
# The top of the chooser where ctrl+l opens the location entry, away from the pointer over the
# sidebar (whose tooltip changes pixels without any keyboard action taking effect).
PORTAL_LOCATION_REGION = "600,135 900x90"
# A point inside the empty location entry (the entry spans x=600..1475, y=143..175 at 1920x1080).
# The harness clicks it before typing a portal destination: the entry changes pixels as soon as
# ctrl+l opens it, but under heavy load GTK may not have given it keyboard focus yet, and the typed
# path would otherwise vanish (context-print failed this way in the 4d54bd2 Tests XTEST run).
PORTAL_LOCATION_ENTRY_POINT = (700, 160)
# The folder listing under the Home folder (config and data), to the right of the sidebar tooltip.
# Navigating to the typed destination (an empty folder in every portal scenario) clears these rows;
# the caret is above this region.
PORTAL_LIST_REGION = "600,205 240x80"
# Scenarios about a window with too little room. Their points are measured at this size.
SMALL_SIZE = "900 720"
SMALL_WINDOW = frozenset({"toolbar-overflow"})


def window_size(scenario: str | None) -> str:
    """The size of the harness window for a scenario, as `WIDTH HEIGHT`."""
    return SMALL_SIZE if scenario in SMALL_WINDOW else SIZE


# Every scenario starts on the same note. The source vault's layout file is mutable test state,
# so it must not decide what the capture opens (D193).
STARTUP_LAYOUT = (
    "# Regolith window layout. Written by the application.\n\n"
    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n'
    '[[node]]\nkind = "leaf"\nactive = 0\n\n'
    '[[tab]]\npath = "blocks/Rich blocks.md"\nmode = "live"\n'
    'selections = "0:0"\nscroll = 0.0\nfolds = ""\n'
)

# In --all mode one sway/Xwayland session is shared by every scenario; each scenario still gets its
# own app process, vault copy and state directory, so no scenario can see another's changes.
BATCH = None
PACE = 1.0
# D266: the scenarios the harness hands the repository's own vault, so the application's own guard
# (not this harness) makes the copy they edit. Every other scenario gets a disposable copy up front.
IN_PLACE_VAULTS = {"fixture-vault"}
# A scenario that stops making progress must fail by name instead of leaving the batch silent for
# as long as the caller waits: that silence is indistinguishable from a hung gate (D221).
SCENARIO_BUDGET = 240.0
CURRENT_SCENARIO = None
SCENARIO_DEADLINE = None
# D222: every scenario records where its wall time went, so a slow run names its cost instead of
# being a single number. `None` outside a scenario (the tests import this module for its helpers).
TIMINGS = None


def timing(name: str, seconds: float) -> None:
    """Add `seconds` to a named phase of the current scenario (D222)."""
    if TIMINGS is not None:
        TIMINGS["phases"][name] = round(TIMINGS["phases"].get(name, 0.0) + seconds, 4)


def count_process(name: str) -> None:
    """Count one child process, by executable name, for the current scenario (D222)."""
    if TIMINGS is not None:
        TIMINGS["processes"][name] = TIMINGS["processes"].get(name, 0) + 1


def record_action(verb: str, name: str, seconds: float, shot_seconds: float) -> None:
    """Record one action's wall time and the capture that followed it (D222)."""
    if TIMINGS is not None:
        TIMINGS["actions"].append({
            "verb": verb,
            "name": name,
            "seconds": round(seconds, 4),
            "shot_seconds": round(shot_seconds, 4),
        })


def count_children(sway) -> None:
    """Count and time every child a `HeadlessSway` starts, once per session (D222). A batch shares
    one sway between scenarios, so wrapping twice would count each child twice."""
    if getattr(sway, "_regolith_counted", False):
        return
    raw = sway.run

    def counted(args_, **kwargs):
        count_process(pathlib.Path(args_[0]).name)
        started = time.perf_counter()
        try:
            return raw(args_, **kwargs)
        finally:
            timing("child", time.perf_counter() - started)

    sway.run = counted
    sway._regolith_counted = True


def check_deadline() -> None:
    if SCENARIO_DEADLINE is not None and time.monotonic() > SCENARIO_DEADLINE:
        raise RuntimeError(
            f"scenario {CURRENT_SCENARIO!r} ran past its {SCENARIO_BUDGET:.0f} s budget; pass a "
            "larger --scenario-budget if it is only slow on this machine, otherwise its pictures "
            "and app log are in its output folder")


def pause(seconds: float) -> None:
    """Short mechanical waits (pointer motion, click edges) that must not be removed."""
    check_deadline()
    time.sleep(seconds * PACE)


def settle_app(app_log: pathlib.Path, timeout: float = 1.2, quiet: float = 0.1) -> None:
    """Wait until the app's log stops changing instead of sleeping a fixed second after every
    action. Actions that log return in about `quiet`; an action with no log line costs `timeout`
    at most. This is both faster and more reliable than a blanket delay (D187)."""
    deadline = time.monotonic() + timeout
    last, changed = -1, time.monotonic()
    while time.monotonic() < deadline:
        check_deadline()
        size = sum(entry.stat().st_size for entry in app_log.glob("*.log")) if app_log.is_dir() else 0
        if size != last:
            last, changed = size, time.monotonic()
        elif time.monotonic() - changed >= quiet:
            return
        time.sleep(0.05)


def log_size(app_log: pathlib.Path) -> int:
    return sum(entry.stat().st_size for entry in app_log.glob("*.log")) if app_log.is_dir() else 0


def log_count(app_log: pathlib.Path, needle: str) -> int:
    """How many times the app has written `needle`. Every key the app resolves is logged as
    `resolved <chord> -> <action>` (D234), so this is the delivery receipt a key waits for."""
    total = 0
    if app_log.is_dir():
        for entry in app_log.glob("*.log"):
            try:
                total += entry.read_text(encoding="utf-8", errors="replace").count(needle)
            except OSError:
                pass
    return total


def wait_effect(
    app_log: pathlib.Path,
    before_bytes: int,
    probe_before: pathlib.Path,
    probe,
    probe_after: pathlib.Path,
    timeout: float,
) -> bool:
    """Wait until the app has written anything new or the pixels around the pointer changed. A
    click the app received but does not log (a caret move) shows as a pixel change; one it logs
    shows as a line. Polling both for longer than the worst measured dispatch gap stops a late
    click from being repeated, which toggles a menu shut (D234)."""
    deadline = time.monotonic() + timeout
    next_probe = time.monotonic() + 0.1
    while time.monotonic() < deadline:
        check_deadline()
        if log_size(app_log) != before_bytes:
            return True
        if probe_before.is_file() and time.monotonic() >= next_probe:
            if probe(probe_after) and pixels_differ(probe_before, probe_after):
                probe_after.unlink(missing_ok=True)
                return True
            probe_after.unlink(missing_ok=True)
            next_probe = time.monotonic() + 0.75
        time.sleep(0.05)
    return log_size(app_log) != before_bytes


def wait_input(app_log: pathlib.Path, needle: str, seen: int, timeout: float) -> bool:
    """Wait until the app has logged one more `needle` than `seen`, within `timeout`. A busy event
    loop can dispatch a press seconds after XTEST sent it; repeating the press before the app has
    acknowledged it toggles a menu shut (D233 ran into this under four parallel shards)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        check_deadline()
        if log_count(app_log, needle) > seen:
            return True
        time.sleep(0.1)
    return log_count(app_log, needle) > seen


def app_ready(app_log: pathlib.Path, scenario: str = "") -> bool:
    """The app has opened a note and can answer clicks. Xwayland maps a window before GPUI paints
    its first frame; clicks and captures in that gap are swallowed and leave a black PNG (D193)."""
    if not app_log.is_dir():
        return False
    for entry in app_log.glob("*.log"):
        try:
            text = entry.read_text(encoding="utf-8", errors="replace")
            # A window without a vault opens no note: the picker's own line is its readiness (D251).
            if "mode     " in text or "vault picker shown" in text:
                return True
            # D266: an in-place scenario is handed a vault with no seeded layout, so no note opens;
            # the vault line is readiness and the colour probe below still waits for the frame.
            if scenario in IN_PLACE_VAULTS and "vault    opened," in text:
                return True
        except OSError:
            pass
    return False


def app_windows(run, xdotool: str, pid: int) -> list[str]:
    """X11 windows owned by the launched app or an AppImage runtime child process."""
    found: list[str] = []
    for candidate in release_smoke.process_tree(pid):
        found.extend(run([xdotool, "search", "--pid", str(candidate)]).stdout.split())
    return found


def focus_app(run, xdotool: str, pid: int) -> None:
    """A previous scenario's window can still own the X focus when the next app maps. Give the
    fresh app's window focus explicitly before sending any clicks or keys (D187)."""
    found = app_windows(run, xdotool, pid)
    if found:
        run([xdotool, "windowactivate", "--sync", found[-1]])
        run([xdotool, "windowfocus", "--sync", found[-1]])
        # Xwayland reports the focus before GPUI has handled it; a key sent in that gap is lost.
        time.sleep(0.15 * PACE)


def wait_window_gone(run, xdotool: str, pid: int, timeout: float = 3.0) -> None:
    """Do not start the next scenario while the previous app's window is still mapped."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not app_windows(run, xdotool, pid):
            return
        time.sleep(0.1)


def out_for(scenario: str, base: str, many: bool) -> pathlib.Path:
    """Where a scenario's PNGs and app log go. Keep the historical single-run layout, and the
    `x11-screenshots-<scenario>` siblings the Rust assertions already read in batch mode."""
    base = pathlib.Path(base)
    if not many:
        return base
    return base.with_name(f"x11-screenshots-{scenario}")


def resolve_app_cwd(value: str | None) -> pathlib.Path | None:
    """The folder the app and a second launch run in, or None for the harness's own folder. A
    non-existent folder is refused before anything starts: the release smoke uses an empty folder
    outside the repository and install directory to prove neither is needed."""
    if not value:
        return None
    cwd = pathlib.Path(value).resolve()
    if not cwd.is_dir():
        raise ValueError(f"the app working folder does not exist: {cwd}")
    return cwd


def click_probe_region(x: int, y: int, width: int, height: int, side: int = 360) -> str:
    """A grim geometry around the pointer, clamped to the screen. A click that opens a menu or
    changes a control visibly changes this region; a swallowed click leaves it identical."""
    left = max(0, min(x - 20, width - side))
    top = max(0, min(y - 20, height - side))
    return f"{left},{top} {side}x{side}"


def pixels_differ(before: pathlib.Path, after: pathlib.Path) -> bool:
    """True when the two captures differ. A failed capture counts as different, so a click the
    harness could not observe is never repeated blindly."""
    try:
        return before.read_bytes() != after.read_bytes()
    except OSError:
        return True


def sway_config() -> str:
    """Xwayland must stay on: XTEST is an X11 extension. The virtual output is black until the
    window maps, so a solid-colour capture means nothing drew.

    The app window carries no sway decoration. Sway's own title bar is sized from its font, so
    sway 1.12 (Fedora) and 1.9 (Ubuntu CI) drew different heights (20 and 23 px) and shifted the
    whole app by 3 px, breaking every measured click and reference image. Borderless tiling with
    fixed outer gaps keeps the client at the historical (2, 22) origin and 1920x1080-output size
    (1916x1056) on every sway version. Other windows, such as the portal dialog, keep normal
    decoration. The title rule alone was unreliable on sway 1.9's Xwayland map, so the app's
    stable desktop identity matches as well: `app_id` for Wayland and `class`/`instance` (WM_CLASS)
    for Xwayland, both set by GPUI from the WindowOptions app id."""
    return (
        f"xwayland enable\noutput {OUTPUT} mode {SIZE.replace(' ', 'x')}\n"
        f"output {OUTPUT} bg #000000 solid_color\n"
        "default_border normal\n"
        'for_window [title=".*Regolith.*"] border none\n'
        'for_window [app_id="regolith"] border none\n'
        'for_window [class="regolith"] border none\n'
        'for_window [instance="regolith"] border none\n'
        "gaps left 2\n"
        "gaps right 2\n"
        "gaps top 22\n"
        "gaps bottom 2\n"
    )


# D249: `@NAME`, `@NAME~DX,DY` or (for drag) `@A>@B`. The name is looked up in ANCHORS at parse
# time, so an unknown anchor fails before any window starts.
ANCHOR_SPEC = re.compile(r"@([a-z0-9_.-]+)(?:~(-?\d+),(-?\d+))?")


def anchor_point(spec: str) -> tuple[int, int]:
    """Resolve `@NAME` or `@NAME~DX,DY` to a screen point."""
    match = ANCHOR_SPEC.fullmatch(spec)
    if not match:
        raise ValueError(f"malformed anchor {spec!r}")
    name, dx, dy = match.group(1), match.group(2), match.group(3)
    try:
        x, y = ANCHORS[name]
    except KeyError:
        raise ValueError(f"unknown anchor {name!r}") from None
    return x + int(dx or 0), y + int(dy or 0)


def holds_text(text: str) -> tuple[bool, str]:
    """Whether a `holds:` step wants its text in the file, and the text."""
    if text.startswith("\\!"):
        return True, text[1:]
    return not text.startswith("!"), text.removeprefix("!")


def vault_files(root: pathlib.Path) -> dict[str, tuple]:
    """Every file, link and folder of a vault with its bytes' digest, time and permissions, except the app's own
    `.regolith` folder (REQ-VLT-17). A folder's time is left out: it changes when a file in it is saved."""
    found = {}
    for path in root.rglob("*"):
        name = path.relative_to(root).as_posix()
        if name.split("/")[0] == ".regolith":
            continue
        stat = path.lstat()
        if path.is_symlink():
            found[name] = ("link", os.readlink(path))
        elif path.is_dir():
            found[name] = ("folder", stat.st_mode)
        else:
            found[name] = (hashlib.sha256(path.read_bytes()).hexdigest(), stat.st_mtime_ns, stat.st_mode)
    return found


def changed_files(before: dict[str, tuple], after: dict[str, tuple]) -> list[str]:
    """What was added, removed or changed between the two."""
    return sorted(name for name in before.keys() | after.keys() if before.get(name) != after.get(name))


def parse_action(action: str) -> tuple:
    """Parse `click:X,Y`, `clickright:X,Y`, `drag:X1,Y1,X2,Y2`, `wheel:X,Y,N`, `key:CHORD`,
    `type:TEXT`, `wait:SECONDS`, `waitlog:MARKER|TIMEOUT`, `waitwin:NAME|TIMEOUT`,
    `write:PATH|TEXT`, `move:X,Y` (the pointer only, no press: a hover), `doubleclick:X,Y`,
    `launch:PATH[|PATH...]` (a second app process, D279), and the D249
    anchored forms `click:@NAME~DX,DY`, `drag:@A>@B` and
    `wheel:@NAME,N`, plus the slice-2 forms `drag2:@A>@B` (middle button),
    `wheelctrl:@NAME,N` (ctrl held) and `keydown:CHORD`/`keyup:CHORD` (a chord's edges).

    The part after the first colon is the name of the capture, so a scenario can give a
    screenshot a readable name: `click:1070,44=appearance-open`. `waitlog` waits for a marker to
    appear in the app log instead of guessing a sleep: `waitlog:read 17 characters|90=ocr-result`.
    `waitwin` waits for the portal chooser's own window.
    """
    verb, _, rest = action.partition(":")
    if verb == "waitwin":
        # `waitwin:NAME|TIMEOUT=CAPTURE`: NAME is the portal window's readable name; the capture
        # name defaults to it.
        payload, sep, capture = rest.rpartition("=")
        if not sep:
            payload, capture = rest, ""
        if "|" in payload:
            label, _, seconds = payload.rpartition("|")
        else:
            label, seconds = payload, "15"
        return ("waitwin", capture or label, float(seconds))
    if verb == "write":
        # `write:PATH|TEXT=NAME`: the text may contain `=` and newlines written as `\n`; the capture
        # name is after the last `=`. The harness writes the file into the running scenario's vault.
        payload, _, name = rest.rpartition("=")
        path, _, text = payload.partition("|")
        return ("write", name, path, text.replace("\\n", "\n"))
    if verb == "holds":
        # `holds:PATH|TEXT=NAME`: the vault file must contain the text; `holds:PATH|!TEXT` must not (T2).
        # A text that itself starts with `!` is written `\\!TEXT`.
        payload, _, name = rest.rpartition("=")
        path, _, text = payload.partition("|")
        return ("holds", name, path, text)
    if verb == "changed":
        # `changed:PATH|PATH=NAME`: compared with the start of the scenario, exactly these files of the
        # vault differ (REQ-VLT-17); `changed:=NAME` says that nothing does.
        payload, _, name = rest.rpartition("=")
        return ("changed", name, sorted(path for path in payload.split("|") if path))
    if verb == "clip":
        # `clip:MIME|PATH=NAME`: put a file of the repository on the clipboard, its bytes for a
        # picture type and its `file://` address for `UTF8_STRING`, as file managers do (D360).
        payload, _, name = rest.rpartition("=")
        mime, _, path = payload.partition("|")
        return ("clip", name, mime, path)
    if verb == "waitlog":
        # `waitlog:MARKER|TIMEOUT=NAME`: the marker is literal text the app logged; the timeout in
        # seconds is optional and defaults to a minute.
        payload, _, name = rest.rpartition("=")
        if "|" in payload:
            marker, _, seconds = payload.rpartition("|")
        else:
            marker, seconds = payload, "60"
        return ("waitlog", name, marker, float(seconds))
    if verb == "launch":
        # `launch:PATH[|PATH...]=NAME`: start the app binary a second time with these arguments and
        # wait for it to exit. The running instance receives the request (single-instance handoff).
        payload, _, name = rest.rpartition("=")
        return ("launch", name, [path for path in payload.split("|") if path])
    payload, sep, name = rest.partition("=")
    if not sep:
        name = action.replace(":", "-").replace(",", "-")
    if verb in ("click", "clickright", "move", "doubleclick"):
        if payload.startswith("@"):
            x, y = anchor_point(payload)
        else:
            x, y = (int(v) for v in payload.split(","))
        return (verb, name, x, y)
    if verb in ("drag", "drag2"):
        # `drag2` is the middle-button form (button 2): the canvas middle-drag pan (D4).
        if payload.startswith("@"):
            start, _, end = payload.partition(">")
            if not end:
                raise ValueError(f"drag needs @START>@END: {action!r}")
            x1, y1 = anchor_point(start)
            x2, y2 = anchor_point(end)
        else:
            x1, y1, x2, y2 = (int(v) for v in payload.split(","))
        return (verb, name, x1, y1, x2, y2)
    if verb in ("wheel", "wheelctrl"):
        # `wheelctrl` holds ctrl while clicking button 5 (the ctrl+wheel zoom, D3).
        if payload.startswith("@"):
            point, _, count = payload.rpartition(",")
            x, y = anchor_point(point)
        else:
            x, y, count = (int(v) for v in payload.split(","))
        return (verb, name, x, y, int(count))
    if verb in ("keydown", "keyup"):
        # A held chord's edges (xdotool keydown/keyup): space held across a drag is the
        # canvas space-pan (D4). The chord is the whole payload, as for `key`.
        return (verb, name, payload)
    if verb in ("key", "type", "wait"):
        return (verb, name, payload)
    raise ValueError(f"unknown action {action!r}")


def stop_processes(processes: list[subprocess.Popen]) -> None:
    """Stop a forked session and its portals. They ignore plain SIGTERM sometimes, and each was
    started in its own session, so signal the whole process group and escalate to SIGKILL."""
    for process in processes:
        if process.poll() is not None:
            continue
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                pass


def scenario_actions(scenario: str, dest: pathlib.Path,
                     scratch: pathlib.Path | None = None) -> list[tuple]:
    """Build a scenario's actions, substituting the print destination into `type:{dest}/` and the
    scenario's loose-file folder into `{loose}`."""
    substitutions = {"{dest}": str(dest), "{loose}": str((scratch or pathlib.Path(".")) / "loose")}
    actions = []
    for action in SCENARIOS[scenario]:
        for placeholder, value in substitutions.items():
            action = action.replace(placeholder, value)
        actions.append(parse_action(action))
    return actions


def resize_output(sway, xdotool: str, display: str, size: str, timeout: float = 20.0) -> None:
    """Give the session's output the size a scenario needs. The session is shared, so every scenario
    asks for its own size and none depends on which one ran before it."""
    env = dict(sway.env, DISPLAY=display)
    deadline = time.monotonic() + timeout
    asked = False
    while time.monotonic() < deadline:
        if sway.run([xdotool, "getdisplaygeometry"], env=env).stdout.strip() == size:
            return
        if not asked:
            sway.run([wayland.SWAYMSG, "output", OUTPUT, "mode", size.replace(" ", "x")])
            asked = True
        time.sleep(0.1)
    raise RuntimeError(f"the harness output never became {size}")


def session_display(sway, xdotool: str, timeout: float = 20.0) -> str:
    """The X display of this session's own Xwayland, asked from its sway (D360).

    The displays used to be probed from :0 up and the first one of the right size was taken. That can
    be the desktop of whoever runs the suite, which shares the network namespace, or another shard's
    window, and the clicks and keys would go there. Sway passes its own display to what it starts."""
    answer = sway.runtime / "display"
    answer.unlink(missing_ok=True)
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        sway.run([wayland.SWAYMSG, "exec", f'printf %s "$DISPLAY" > {shlex.quote(str(answer))}'])
        time.sleep(0.2)
        display = answer.read_text(encoding="utf-8").strip() if answer.is_file() else ""
        if not display:
            continue
        try:
            size = sway.run([xdotool, "getdisplaygeometry"], env=dict(sway.env, DISPLAY=display))
        except subprocess.TimeoutExpired:
            continue
        if size.returncode == 0 and size.stdout.strip() == SIZE:
            return display
    raise RuntimeError(f"this session's own Xwayland never answered with {SIZE}")


def shard_names(names: list[str], shards: int, index: int,
                costs: dict[str, float] | None = None) -> list[str]:
    """The scenarios one shard runs (D221).

    Without `costs` the slices are `index::shards`, which keeps every scenario exactly once but
    balances only by count. With `costs` (the harness passes each scenario's action count, which
    tracks its measured time at r = 0.97) the scenarios are dealt longest-first to the shard with
    the least work, so one shard does not finish an hour before the others."""
    if shards < 1:
        raise ValueError("--shards must be at least 1")
    if not 0 <= index < shards:
        raise ValueError(f"--shard {index} is outside 0..{shards - 1}")
    if costs is None:
        return names[index::shards]
    ordered = sorted(names, key=lambda name: (-costs.get(name, 0), name))
    load = [0.0] * shards
    mine: list[str] = []
    for name in ordered:
        target = min(range(shards), key=lambda slot: (load[slot], slot))
        load[target] += costs.get(name, 0)
        if target == index:
            mine.append(name)
    return sorted(mine)


# A fixed local instant for the captures (D241): Friday 2026-12-04 12:00 UTC.
FAKE_UNIX = "1796385600"


def app_environment(sway_env: dict, display: str, state_dir: pathlib.Path, pdfium: str | None) -> dict:
    """GPUI chooses Wayland when WAYLAND_DISPLAY is set, X11 when only DISPLAY is set (verified
    in gpui-pre 0.3.9, `GraphicalEnvironment::guess_compositor`). Remove the Wayland variable."""
    env = dict(sway_env)
    env.update(DISPLAY=display, LIBGL_ALWAYS_SOFTWARE="1", XDG_STATE_HOME=str(state_dir))
    # D241: the dated-note scenarios name a fixed day, so a test asserts the exact file
    # instead of accepting any YYYY-MM-DD shape. 2026-12-04 12:00 UTC is ISO week 49.
    env["REGOLITH_FAKE_UNIX"] = FAKE_UNIX
    # VAULT-5: "Reveal in file manager" asks the desktop portal to show a folder. There is no
    # desktop here, so the app only logs the request.
    env["REGOLITH_NO_REVEAL"] = "1"
    # D336: a clicked web/mail link asks the OS opener; in the harness it must only log.
    env["REGOLITH_NO_OPEN_URL"] = "1"
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    if pdfium:
        env["REGOLITH_PDFIUM"] = pdfium
    # D172: there is no vault registry. Other vaults are reached by ordinary file links, so no
    # REGOLITH_VAULTS environment variable is passed to the app.
    return env


# A valid theme token file for the theme-portal scenario (the same values app-model's acceptance
# test calls PAPER; every required token is present, opaque and above the contrast minimums).
THEME_FILE = (
    'id = "paper"\nkind = "dark"\ncode_theme = "github"\n'
    "type_scale = [11.0, 13.0, 15.0, 18.0, 24.0]\n"
    "spacing_scale = [2.0, 4.0, 8.0, 16.0, 32.0]\n\n[colors]\n"
    'background = "#101010"\nsurface = "#181818"\ntext = "#f5f5f5"\n'
    '"text-muted" = "#c8c8c8"\naccent = "#ff2b3b"\nborder = "#8a5a62"\n'
    'selection = "#7a0f1f80"\nlink = "#ffb3b3"\nerror = "#ff8a8a"\n'
    '"focus-ring" = "#ffe0d6"\n'
)

# D250: the positional argument a scenario launches with. `None` means no argument (the app then
# reopens the newest recent vault or shows the picker); a string is a path relative to the
# scenario's copy of the vault. Scenarios not listed pass the vault folder, as before.
LAUNCH_ARG: dict[str, str | None] = {
    "picker-empty": None,
    "picker-recent": None,
    "picker-choose": None,
    "picker-portal": None,
    "file-arg": "notes/Tables.md",
    # D279: the window starts on the picker with no vault; the loose file arrives by handoff.
    "loose-file-picker": None,
}


# REQ-VLT-17: what the `vault-safety` scenario adds to the sample vault.
SAFETY_FILES = {
    ".obsidian/app.json": b'{\n  "alwaysUpdateLinks": false\n}',
    ".obsidian/workspace.json": b'{"main":{"id":"1"}}',
    ".obsidian/plugins/dataview/data.json": b'{ "a" :1 }\r\n',
    ".trash/Deleted.md": b"deleted in Obsidian\n",
    "Board.canvas": b'{\n\t"nodes":[\n\t\t{"id":"a","type":"text","text":"hi","x":0,"y":0,"width":250,'
                    b'"height":60,"mine":1}\n\t],\n\t"edges":[]\n}',
    "Bom.md": b"\xef\xbb\xbf# With a byte order mark\n\nhard break  \nno line end",
    "Flow.drawio": b'<mxfile><diagram name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
                   b'<mxCell id="2" value="Start" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" '
                   b'height="60" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>',
    "Latin1.md": b"caf\xe9 is not UTF-8\n",
    "Plan.excalidraw": b'{"type":"excalidraw","version":2,"elements":[],  "mine":true}',
    "Windows.md": b"# Windows\r\n\r\nline one\r\nline two  \r\n|a|b|\r\n|-|-|\r\n|1|2|\r\n",
}


BASE_BOARD = """filters:
  or:
    - 'file.name == "Base One.md"'
    - 'file.name == "Base Two.md"'
views:
  - type: table
    name: Table
    order: [file.name, note.status, note.rank]
  - type: cards
    name: Cards
    order: [file.name, note.status]
  - type: list
    name: List
    order: [file.name, note.status]
  - type: kanban
    name: Board
    groupBy:
      property: note.status
      direction: ASC
    order: [file.name]
"""
BASE_NOTE_ONE = """---
status: open
rank: 1
---
# Base One

First base fixture note.
"""
BASE_NOTE_TWO = """---
status: closed
rank: 2
---
# Base Two

Second base fixture note.
"""
BASE_TOOLS_BOARD = """filters:
  or:
    - 'file.name == "Tool One.md"'
    - 'file.name == "Tool Two.md"'
views:
  - type: table
    name: Table
    order: [file.name, note.status, note.done]
  - type: kanban
    name: Board
    groupBy:
      property: note.status
      direction: ASC
    order: [file.name]
"""
BASE_TOOL_ONE = """---
status: open
done: false
---
# Tool One

First base toolbar note.
"""
BASE_TOOL_TWO = """---
status: closed
done: true
---
# Tool Two

Second base toolbar note.
"""
BASE_EMBED = """# Base embed

![[Board.base#Table|480x300]]

Text below the embed.
"""
DRAWIO_INSPECT = (
    '<mxfile><diagram name="Page-1"><mxGraphModel><root>'
    '<mxCell id="0"/><mxCell id="1" value="Layer 1" parent="0"/>'
    '<mxCell id="2" value="Box" vertex="1" parent="1"><mxGeometry x="40" y="40" width="120" '
    'height="60" as="geometry"/></mxCell>'
    '<mxCell id="3" value="Target" vertex="1" parent="1"><mxGeometry x="300" y="200" width="120" '
    'height="60" as="geometry"/></mxCell>'
    '<mxCell id="4" value="Link" edge="1" parent="1" source="2" target="3"><mxGeometry '
    'relative="1" as="geometry"><Array as="points"><mxPoint x="200" y="70"/></Array>'
    '</mxGeometry></mxCell>'
    '<mxCell id="8" value="" vertex="1" parent="1" style="group;"><mxGeometry x="40" y="180" '
    'width="160" height="80" as="geometry"/></mxCell>'
    '<mxCell id="9" value="Grouped" vertex="1" parent="8"><mxGeometry x="10" y="10" width="100" '
    'height="40" as="geometry"/></mxCell>'
    '</root></mxGraphModel></diagram></mxfile>'
)

CALENDAR_NOTE = """# Calendar

- @appointment 2026-12-04 All-day review
- @appointment 2026-12-04 09:30-10:15 Standup #work
- @appointment 2026-12-18 14:00 Dentist #health
- [ ] Past task 📅 2026-12-02
- [ ] Future task 📅 2026-12-20 08:00
- [x] Finished task 📅 2026-12-03 ✅ 2026-12-02
- [ ] No date task
"""


def recent_lines(scenario: str, scratch: pathlib.Path, work_vault: pathlib.Path) -> list[str] | None:
    """The `recent.txt` a scenario starts with (D251), or None for none. Paths point into the
    scenario's scratch folder; a missing folder is never created."""
    missing = scratch / f"missing-vault-{scenario}"
    if scenario == "picker-recent":
        # The newest entry is gone, so the next one, the work vault, must reopen.
        return [f"2026-12-03T09:00:00\t{missing}", f"2026-12-02T09:00:00\t{work_vault}"]
    if scenario == "picker-choose":
        return [f"2026-11-28T10:00:00\t{missing}"]
    if scenario == "reference-picker":
        lines = []
        for name, when in (("vault-b", "2025-01-02T10:00:00"), ("vault-c", "2025-01-01T10:00:00")):
            other = scratch / name
            other.mkdir(parents=True, exist_ok=True)
            (other / "Note.md").write_text("# Note\n", encoding="utf-8")
            lines.append(f"{when}\t{other}")
        return lines
    if scenario in ("vault-recent-menu", "vault-switch", "vault-switcher"):
        other = scratch / f"vault-b-{scenario}"
        other.mkdir(parents=True, exist_ok=True)
        (other / "Other.md").write_text("# Other vault\n\nA second vault.\n", encoding="utf-8")
        return [f"2026-12-03T09:00:00\t{other}"]
    return None


_MENU_ROWS = row_heights()

# D249: every screen point the scenarios use, by name, at the harness window's size (`window_size`).
# Each point is a fixed harness constant, verified at run time by the app log marker the
# scenario waits on (the runtime control-rect manifest was declined in D247). Comment = what
# is under the point. 2026-12-31: the brand mark left the top row, so every menu title and the
# dropdown rows anchored under them moved 18 px left; the right-hand save controls are square
# icon buttons in the four slots ending at the vault folder button.
ANCHORS: dict[str, tuple[int, int]] = {
    "menu.note": (929, 41),  # menu title in the 32 px top row (D257); D357: measured, Find inserted left of Insert
    "menurow.note.history": (976, 81),  # menu row under its title
    "menurow.note.pin_version": (976, 109),  # menu row under its title
    "menu.settings": (1080, 41),  # Settings title after the six format menus, measured at 1920x1080
    "menu.pdf": (427, 41),  # PDF title right of Graph
    "menu.mermaid": (498, 41),  # Mermaid title right of PDF
    "menu.excalidraw": (601, 41),  # Excalidraw title right of Mermaid
    "menu.drawio": (704, 41),  # draw.io title right of Excalidraw
    "menu.canvas": (788, 41),  # Canvas title right of draw.io
    "menu.base": (863, 41),  # Bases title right of Canvas
    "menurow.settings.editor": (1113, 109),  # menu row under its title
    "menu.edit": (98, 40),  # menu title in the 32 px top row (D257)
    "menu.find": (160, 40),  # D357: the Find title, between Edit and Insert (measured from reference-main)
    "menurow.find.note": (205, 81),  # Find's own row, 28 px rows; +45 from the title like every menu (D357)
    "menurow.find.next": (205, 146),  # 28 px rows
    "menurow.find.previous": (205, 174),  # 28 px rows, separator below (+9)
    "menurow.find.case": (205, 239),  # first option row, after the separator (+35 from previous)
    "menurow.find.whole_word": (205, 267),  # 28 px rows
    "menurow.find.regex": (205, 295),  # 28 px rows
    "menurow.find.wrap": (205, 323),  # 28 px rows
    # D357: the find bar's buttons, measured from find-matches.png (bar centre y 160).
    "findbox.previous": (466, 122),
    "findbox.next": (533, 122),
    "findbox.case": (584, 122),
    "findbox.whole_word": (659, 122),
    "findbox.regex": (738, 122),
    "findbox.wrap": (793, 122),
    "findbox.close": (1898, 122),
    "findbox.replace": (1220, 122),
    "findbox.replace_all": (1311, 122),
    "menu.insert": (230, 41),  # MENU-3: the Insert title, between Find and View
    "menurow.insert.block": (268, 81),  # Insert's own row, above the group parents
    "menurow.insert.headings": (268, 118),  # first group parent, after the separator
    "menurow.insert.lists": (268, 146),  # 26 px rows, 9 px per separator
    "menurow.insert.blocks": (268, 174),  # 26 px rows
    "menurow.insert.dates": (268, 202),  # 26 px rows
    "menurow.insert.image": (268, 230),  # 26 px rows
    "menurow.insert.pdf": (268, 258),  # 26 px rows
    "menurow.insert.mermaid": (268, 286),  # 26 px rows
    "menurow.insert.drawio": (268, 314),  # 26 px rows
    "menurow.insert.excalidraw": (268, 342),  # 26 px rows
    "menurow.insert.canvas": (268, 370),  # 26 px rows
    "menurow.insert.table": (268, 426),  # 26 px rows after the existing-file row
    "menurow.insert.headings.paragraph": (511, 123),  # a submenu hangs beside its parent row
    "menurow.insert.lists.bullet": (511, 151),  # a submenu hangs beside its parent row
    "menurow.insert.blocks.fence": (511, 179),  # a submenu hangs beside its parent row
    "menurow.insert.dates.day": (511, 207),  # a submenu hangs beside its parent row
    "menurow.insert.dates.month": (511, 235),  # 26 px rows
    "menurow.insert.dates.year": (511, 263),  # 26 px rows
    "menurow.insert.image.existing": (511, 235),  # Insert -> Image -> existing image
    "menurow.insert.pdf.new": (511, 263),  # Insert -> PDF -> New PDF
    "menurow.insert.mermaid.new": (511, 291),  # Insert -> Mermaid -> new starter fence
    "menurow.insert.mermaid.existing": (511, 319),  # Insert -> Mermaid -> existing Mermaid file
    "menurow.insert.drawio.existing": (511, 347),  # Insert -> draw.io -> existing .drawio
    "menurow.insert.excalidraw.existing": (511, 375),  # Insert -> Excalidraw -> existing scene
    "menurow.insert.canvas.new": (511, 403),  # Insert -> Canvas -> New canvas
    "menurow.insert.table.row_above": (511, 431),  # a submenu hangs beside its parent row
    "tb.undo": (39, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.redo": (98, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.clear": (157, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.bold": (234, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.italic": (293, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.strike": (352, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.underline": (411, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.highlight": (470, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.code": (529, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.math": (588, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.link": (647, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.wikilink": (706, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.image": (765, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.footnote": (824, 89),  # fixed two-row formatting bar, row 1 (clickable at 1920x1080)
    "tb.paragraph": (901, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h1": (960, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h2": (1019, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h3": (1078, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h4": (1137, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h5": (1196, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.h6": (1255, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.bullet": (1332, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.numbered": (1391, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.task": (1450, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.quote": (1509, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.callout": (1568, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.indent": (1627, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.outdent": (1686, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.fence": (1764, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.math_block": (1823, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.divider": (1882, 89),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.table": (39, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.convert_table": (99, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.block.chart": (159, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.block.query": (219, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.block.svg": (279, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.block.html": (339, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.date": (399, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.formula": (459, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    # D360: the formula editor, a card in the middle of the window.
    "formula.inline": (1062, 304),
    "formula.block": (1186, 304),
    "formula.latex": (927, 702),
    "formula.cancel": (1141, 798),
    "formula.write": (1222, 798),
    "note.formula": (683, 207),
    "tb.in_table.row_above": (921, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.row_below": (981, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.col_left": (1041, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.col_right": (1101, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.delete_row": (1161, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.delete_col": (1221, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.move_row_up": (1281, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.move_row_down": (1341, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.move_col_left": (1401, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.move_col_right": (1461, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.align_none": (1521, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.align_left": (1581, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.align_center": (1641, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.align_right": (1701, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.sort_asc": (1761, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.sort_desc": (1821, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.in_table.format": (1881, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.overflow": (873, 203),  # fixed two-row bar overflow button, 900x720 at ui_scale 1.25 (0.6.5 top row wraps to 2 lines: 33 px shorter than 0.6.4's 3-line row)
    "tb.overflow.date": (780, 586),  # Insert today's date row of BLOCKS in the overflow menu, 900x720 at ui_scale 1.25 (old 620 shifted -34 with the 2-line top row)
    # 2026-12-31: the brand mark is gone, so the menus (and every dropdown anchored under them)
    # start 18 px further left. The right-hand group is four square Content::Icon buttons at
    # Size::Bar (32.5 px each, 8 px gap), anchored on the same right edge as the vault folder
    # button, so the three save controls sit in the slots left of it.
    "row.save": (1853, 41),  # square Save icon button (floppy disk) in the top row
    "row.autosave": (1772, 41),  # square Autosave toggle icon (clock arrow), left of Instant save
    "row.instant_save": (1813, 41),  # square Instant save toggle icon (bolt), between Autosave and Save
    "row.vault_name": (1895, 41),  # the square vault-name folder button in the top row (D257)
    "menurow.settings.appearance": (1113, 81),  # menu row under its title
    "ovl.scrim": (960, 900),  # D258: the dimming scrim below the overlay panel
    "menu.file": (37, 40),  # menu title in the 32 px top row (D257)
    "menurow.file.new_tab": (84, 146),  # menu row under its title
    "menu.view": (299, 40),  # menu title in the 32 px top row (D257)
    "menurow.view.frontmatter_index": (340, 258),  # menu row under its title
    "menurow.view.formatting": (340, 267),  # the Formatting bar toggle moved here from Edit in 0.6.0
    "menurow.view.calendar": (340, 202),  # menu row under its title
    "menurow.view.todo": (340, 230),  # menu row under its title
    "menurow.note.properties": (976, 137),  # menu row under its title
    "menurow.note.monthly": (976, 258),  # menu row under its title
    "menurow.file.save": (84, 211),  # menu row under its title
    "menurow.file.close_tab": (84, 276),  # menu row under its title
    "menurow.file.test_vault": (84, 341),  # File's last row (Open/Close test vault toggle), same 26 px step
    # 2026-12-31: the Outline's H1..H6 level row (36 px) sits above the heading rows, so the
    # outline row anchors and every context-menu row opened from them moved down 36 px.
    "side.outline.row": (1736, 288),  # first visible outline row area, under the level row
    "menurow.context.copy_link": (1609, 390),  # under the sidebar tab row and level row
    "menurow.context.reveal": (1609, 567),  # under the sidebar tab row and level row
    "menurow.context.insert_link": (1609, 418),  # under the sidebar tab row and level row
    "menurow.context.copy_heading": (1609, 362),  # under the sidebar tab row and level row
    "menurow.context.print": (1609, 623),  # row 11 of 14 in the context menu
    "menurow.context.open_tab": (1609, 455),  # under the sidebar tab row and level row
    "menurow.context.fold": (1609, 334),  # under the sidebar tab row and level row
    "menurow.context.history": (1609, 651),  # under the sidebar tab row and level row
    "side.outline.row.2": (1736, 268),  # upper outline row, under the level row
    "menurow.context.jump": (1609, 286),  # under the sidebar tab row and level row
    "menurow.context.split_right": (1609, 463),  # under the sidebar tab row and level row
    "menurow.context.split_below": (1609, 491),  # under the sidebar tab row and level row
    "menurow.context.rename": (1609, 575),  # under the sidebar tab row and level row
    "menurow.context.trash": (1609, 668),  # under the sidebar tab row and level row
    "menurow.find.search": (197, 109),  # menu row under its title
    "ovl.refocus": (914, 306),  # plain paragraph text in Rich blocks.md (the chart card starts at y 300)
    "menurow.view.split_down": (346, 388),  # menu row under its title
    "menurow.note.templates": (976, 165),
    "menurow.note.today": (976, 202),  # menu row under its title
    "menu.vault": (995, 41),  # menu title in the 32 px top row (D257)
    "menurow.vault.close": (1038, 137),  # menu row under its title
    # D251: the picker (no vault) and the Vault menu's Recent block. Measured from picker-empty,
    # picker-choose and vault-recent-menu captures.
    "picker.open": (778, 258),  # Open folder as vault...
    "picker.create": (971, 258),  # Create new vault...
    "picker.row0": (920, 358),  # first recent row
    "picker.row0.remove": (1223, 358),  # its Remove from list button
    "picker.back": (720, 203),  # Switch mode: Back to <vault>
    "settings.font.commitmono": (814, 369),  # the Appearance page's radio rows (SET-6)
    "settings.font.serif": (814, 447),
    "settings.font.custom": (814, 486),
    "settings.font.apply": (1016, 523),  # below the Custom row, right of the name box
    "settings.vault.open_another": (806, 282),
    "settings.vault.reveal": (1002, 282),
    "settings.vault.remove_recent": (1196, 282),
    "settings.vault.reveal_log": (1342, 314),
    "menurow.vault.recent0": (1038, 192),  # menu row under its title
    "menurow.vault.switch": (1038, 229),  # menu row under its title
    "menurow.edit.rename": (144, 304),  # menu row under its title
    "menurow.view.backlinks": (340, 295),  # menu row under its title
    "menurow.view.tags": (340, 323),  # menu row under its title
    "menurow.view.tasks": (340, 230),  # menu row under its title
    "menurow.note.previous_daily": (976, 286),
    "menurow.note.next_daily": (976, 314),
    "menurow.note.trash_move": (976, 379),  # menu row under its title
    "menurow.note.trash": (976, 351),  # menu row under its title
    "menurow.note.weekly": (976, 230),  # menu row under its title
    "tab.title": (339, 171),  # tab strip under the toolbar on a note (D257)
    "tab.other": (327, 160),  # the unfocused pane's tab in a split (two-panes.png)
    "tab.new": (433, 160),  # the + icon button after the first tab (D255)
    "tab.close": (505, 160),  # the new Untitled tab's close icon on a note (D257)
    # MENU-2 item 1 put the "Open PDF…" picker at the top of the submenu, so every leaf below it
    # moved down by one 26 px row.
    "menurow.view.pdf.open": (483, 81),  # the filtered in-vault picker; D357: +55, the View dropdown moved right with Find inserted
    "menurow.view.pdf.new": (483, 109),  # "New PDF" beside the picker
    "menurow.view.pdf.find": (483, 109),  # 26 px rows
    "menurow.view.pdf.page_next": (483, 193),  # 26 px rows
    "menurow.view.pdf.zoom_in": (483, 249),  # 26 px rows
    "menurow.view.pdf.close": (483, 417),  # 26 px rows
    "menurow.view.mermaid_open": (535, 81),  # the Mermaid submenu's first leaf: "Open Mermaid diagram…"
    "menurow.view.mermaid_new": (535, 109),  # "New Mermaid diagram"
    "menurow.view.mermaid_editor": (535, 137),  # the existing Mermaid editor row
    # MENU-2 item 1: the in-vault picker is the first leaf, and the editor row follows Open and New.
    "menurow.view.excalidraw_pick": (624, 81),  # "Open Excalidraw drawing…"
    "menurow.view.excalidraw_new": (624, 109),  # "New Excalidraw drawing"
    "menurow.view.excalidraw_editor": (624, 137),  # the "new example drawing" row
    "menurow.view.drawio_pick": (741, 81),  # "Open Draw.io drawing…"
    "menurow.view.drawio_new": (741, 109),  # "New draw.io drawing"
    "menurow.view.drawio_editor": (741, 137),  # the "new example drawing" row
    # MENU-2 item 7: the Graph menu has its own title and its rows hang under it, not beside View.
    # Its title is the old Note title's slot (+55 px for the "Graph" title); the rows are title + 45,
    # the first at y 70, one 26 px row each, with a separator after the filter toggles.
    "menu.graph": (366, 41),  # menu title between View and Note
    "menurow.graph": (410, 81),  # menu.graph, the first row: opens or closes the graph tab
    "menurow.graph_local": (410, 109),  # 26 px rows
    "menurow.graph_whole_vault": (404, 137),  # 26 px rows
    "menurow.graph_filters": (404, 165),  # 26 px rows
    "menurow.graph_filter_name": (404, 193),  # 26 px rows
    "menurow.graph_filter_tag": (404, 221),  # 26 px rows
    "menurow.view.canvas_open": (830, 198),  # the Canvas submenu's first leaf: "Open canvas…"
    "menurow.view.canvas_new": (830, 226),  # "New canvas"
    "menurow.view.canvas_add": (830, 226),  # 26 px rows
    # Canvas C4: "Add file card…" joins the submenu second, pushing every leaf below it down
    # one 26 px row; the zoom rows (reserved catalog keys) follow Delete. D247 anchor, derived
    # from the proven 26 px pitch above; measure from fn-canvas-add-file.png before trusting.
    "menurow.view.canvas_add_file": (830, 254),  # 26 px rows
    "menurow.view.canvas_link": (830, 338),  # 26 px rows (was 230 before C4)
    "menurow.view.canvas_delete": (830, 459),  # 26 px rows (was 256 before C4)
    "menurow.view.canvas_zoom_in": (830, 645),  # 26 px rows
    "menurow.view.canvas_zoom_out": (830, 673),  # 26 px rows
    "menurow.view.canvas_zoom_fit": (830, 701),  # 26 px rows
    "menurow.view.split_right": (340, 360),  # menu row under its title
    "tab.other_pane": (327, 154),  # tab strip under the toolbar on a note (D257)
    "tab.tear_off.from": (328, 160),  # tab strip under the toolbar on a note (D257)
    "tab.tear_off.to": (1025, 603),  # tear-off-tab drag end (drag 300,169,700,500)
    "start.open_note": (848, 597),
    "start.today": (848, 636),
    "start.search": (844, 676),
    "start.new_note": (848, 557),  # the start surface's New note button, centred in the centre column
    "tree.spaces": (90, 462),  # "Spaces in a name.md" in the tree, note view
    "tree.readme.note": (60, 432),  # README.md in the tree, note view
    "tree.folder.notes": (60, 312),  # the notes folder, note view
    "treemenu.file.open_tab": (130, 479),  # rows of a right-click menu, from the click on README
    "treemenu.file.rename": (130, 637),
    "treemenu.file.copy_link": (130, 721),
    "treemenu.folder.collapse": (130, 401),
    "treemenu.folder.trash": (130, 517),  # from the click on the notes folder
    # The folder menu's New parent row and its filetype submenu, derived from the 238 px menu
    # width and 28 px rows: parent row 1 centre y 312 + 4 + 28 + 14 = 358; the flyout starts at
    # the menu's right edge (x 294) with 4 px padding and the same 28 px rows, first centre y 362.
    "treemenu.folder.new": (130, 358),
    "treemenu.new.base": (410, 362),
    "treemenu.new.mermaid": (410, 390),
    "treemenu.new.drawio": (410, 418),
    "treemenu.new.excalidraw": (410, 446),
    "treemenu.new.canvas": (410, 474),
    "treemenu.new.pdf": (410, 502),
    "treemenu.new.json": (410, 530),
    "treemenu.new.txt": (410, 558),
    "files.sort": (161, 160),
    "sortmenu.down": (227, 207),  # rows of the order menu, from the click on files.sort
    "sortmenu.newest": (227, 235),
    "files.new_note": (187, 160),
    "files.new_folder": (213, 160),
    "files.empty": (143, 625),
    "tab.first": (306, 161),
    "folderbar.go": (1545, 194),
    "folderbar.cancel": (1616, 194),
    "renamebar.go": (1545, 194),
    "renamebar.cancel": (1616, 194),
    "saveas.go": (1545, 194),
    "saveas.cancel": (1616, 194),
    "completion.last": (630, 989),  # the row over the caret line at the end of Welcome
    # The folder trash prompt's danger button, measured from tree-menu's folder-asked capture with
    # the 11-file notes folder (six named rows plus "and 5 more" in the list): x 1004..1186,
    # y 711..738.
    "prompt.second": (1095, 725),
    "menurow.file.new_note": (112, 81),
    "menurow.file.new_mermaid": (84, 109),
    "menurow.file.new_drawio": (84, 137),
    "menurow.file.new_excalidraw": (84, 165),
    "menurow.file.new_pdf": (84, 193),
    "menurow.file.new_json": (84, 221),
    "menurow.file.new_txt": (84, 249),
    "menurow.file.base_create": (112, 81),
    "menurow.file.base_insert": (112, 81),
    "menurow.file.new_folder": (112, 109),
    "menurow.file.quick_open": (112, 174),
    "menurow.file.save_as": (84, 239),
    "menurow.file.reopen_tab": (112, 304),
    "menurow.file.quit": (112, 378),
    "menurow.edit.undo": (171, 81),
    "menurow.edit.redo": (171, 109),
    "menurow.edit.cut": (171, 146),
    "menurow.edit.copy": (171, 174),
    "menurow.edit.paste": (171, 202),
    "menurow.edit.select_all": (171, 230),
    "menurow.edit.palette": (171, 267),
    "menurow.view.back": (340, 453),
    "menurow.view.forward": (341, 481),
    "menurow.view.fold_all": (340, 518),
    "menurow.view.unfold_all": (340, 546),
    "menurow.find.replace": (227, 211),
    "tree.welcome": (70, 492),  # Welcome.md in the tree, note view (row 10 from y 144, 30 px pitch)
    # The Tasks view lists by urgency: four overdue tasks, then "Open the test vault" (Daily/2026-10-23.md),
    # the first task without a date.
    "side.tasks.row": (663, 411),
    "side.tasks.toggle": (285, 411),
    "side.tasks.open": (1783, 118),
    "side.tasks.done": (1834, 118),
    "side.tasks.all": (1881, 118),
    "side.tasks.filter": (1624, 126),
    "graph.zoom.out": (287, 1028),
    "graph.zoom.in": (321, 1028),
    "graph.zoom.fit": (364, 1028),
    "tree.chevron": (14, 226),  # tree row, note view (tree starts 52 px higher, D257)
    "tree.folder": (60, 223),  # tree row, note view (tree starts 52 px higher, D257)
    "side.outline.chevron": (1670, 261),  # first outline row, below the level row
    "side.outline.text": (1716, 261),  # first outline row, below the level row
    # The Outline level row: six equal H1..H6 toggles in the 260 px sidebar, y 212..248.
    "outline.level.h1": (1686, 230),
    "outline.level.h2": (1728, 230),
    "outline.level.h3": (1769, 230),
    "outline.level.h4": (1811, 230),
    "outline.level.h5": (1853, 230),
    "outline.level.h6": (1894, 230),
    "settings.spelling.off": (814, 493),  # the first choice under Spelling (E23)
    "settings.autosave.2000": (814, 298),
    "settings.autosave.15000": (814, 375),
    # SET-6: the Settings popup. Card x 190..1090, y 58..678; rail rows at x 278 with a 30 px
    # pitch from y 89, header close at the right, and the page body at x 398. Measured from the
    # 20261209-073431 capture.
    # The Folders part of the Vault page (D360).
    "settings.folder.daily": (1056, 627),
    "settings.folder.template": (1056, 688),
    "settings.folder.files": (1056, 748),
    "settings.folders.apply": (1256, 749),
    "settings.section.editor": (607, 192),
    "settings.section.vault": (607, 225),
    "settings.section.history": (607, 258),
    "settings.section.help": (607, 291),
    "settings.close": (1365, 152),
    "settings.scrim": (100, 376),  # the scrim left of the card
    "settings.text_scale.125": (966, 640),
    "settings.ui_scale.110": (856, 697),
    # The History page, its rows from the same design (re-measured after SET-6 lands).
    "settings.page_scroll": (1020, 792),  # blank part of the page body, for a wheel
    "settings.history.enabled": (814, 312),
    # D268 §7: the per-vault repository choice, two radio rows under their label.
    "settings.history.repository.0": (814, 394),
    "settings.history.repository.1": (814, 433),
    "settings.history.versions": (814, 473),
    "settings.history.saves": (814, 513),
    "settings.history.sync": (814, 553),  # D284: "Tie git history to saving", one 38 px row below
    "settings.history.interval.30": (814, 735),  # one 38 px row below before D284 added the sync row
    "settings.history.throttle.60": (814, 784),  # the History page wheeled to its end
    "settings.retention.1_week": (814, 451),  # Vault page
    "settings.retention.1_year": (814, 513),  # Vault page
    # D277: the side panes' collapse buttons and the two 6 px resize handles. The Files header has
    # no tab row above it; the Outline tab row sits above its header. The handles are at y 400,
    # inside the tree and outline bodies; the drag points move 80 px towards the centre.
    "panes.files.collapse": (240, 162),
    "panes.files.expand": (16, 161),
    "panes.files.handle": (257, 433),
    "panes.files.handle.right": (337, 493),
    "panes.sidebar.collapse": (1900, 196),
    "panes.sidebar.expand": (1904, 161),
    "panes.sidebar.handle": (1663, 433),
    "panes.sidebar.handle.left": (1583, 493),
    "tab.note": (350, 171),  # tab strip under the toolbar on a note (D257)
    "graph.view.list": (345, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.row": (324, 318),  # first list row (Welcome)
    "diagram.mermaid.select_start": (337, 227),  # the Start node
    "diagram.mermaid.select_end": (337, 328),  # the End node below Start
    "diagram.mermaid.socket_start": (337, 257),  # Start's bottom-centre connection socket
    "diagram.mermaid.export.svg": (623, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.export.png": (795, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.properties": (1825, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.label": (1300, 1048),  # the Label box, bottom row of the Mermaid pane (D260)
    "diagram.mermaid.rename": (1869, 1034),  # Rename, bottom row of the Mermaid pane (D260)
    "pdf.outline.toggle": (721, 128),  # icon toolbar (D360)
    "pdf.outline.item": (1784, 253),  # the Descendant bookmark (page 2) in the PDF outline
    "graph.filter.orphans": (495, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.filter.attachments": (591, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.filter.unresolved": (701, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.filter.folder": (810, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.filter.tags": (907, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.view.map": (294, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "graph.node.point": (1099, 562),  # the Welcome node after Orphans off, Filters and Map
    "graph.scope.local": (406, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "ovl.search.row": (960, 180),  # first result row in the 640 px overlay panel (D258)
    "ovl.palette.row": (960, 173),  # first row of the 640 px overlay panel (D258)
    "ovl.switch.row": (961, 174),  # first row of the 640 px overlay panel (D258)
    "ovl.slash.row": (960, 173),  # first row of the 640 px overlay panel (D258)
    "graph.depth.less": (989, 128),  # LOCAL group in the header row (the page has the whole width, Q9)
    "graph.depth.more": (1117, 128),  # LOCAL group in the header row (the page has the whole width, Q9)
    "graph.direction": (1195, 128),  # LOCAL group in the header row (the page has the whole width, Q9)
    "graph.pin": (1268, 128),  # LOCAL group in the header row (the page has the whole width, Q9)
    "graph.scope.whole": (406, 128),  # the Local toggle again: back to the whole vault
    "graph.close": (1877, 128),  # graph header: VIEW and FILTER groups in one row (D255, SURF-5)
    "settings.reset": (976, 291),  # the Appearance page (SET-6)
    "pdf.select_text.from": (775, 558),  # at the start of 'Goodbye, world!' on page 1
    "pdf.select_text.to": (1000, 558),  # across 'Goodbye' so the drag selects text
    "pdf.highlight.add": (614, 128),  # icon toolbar (D360)
    "pdf.zoom.out": (1859, 89),  # icon toolbar (D360)
    "pdf.zoom.in": (170, 128),  # icon toolbar (D360)
    "pdf.fit_width": (277, 128),  # icon toolbar (D360)
    "pdf.fit_page": (384, 128),  # icon toolbar (D360)
    "pdf.page.box": (1636, 89),  # icon toolbar (D360)
    "pdf.page.next": (1740, 89),  # icon toolbar (D360)
    "pdf.page.prev": (1533, 89),  # icon toolbar (D360)
    "ovl.find.toggle": (507, 128),  # PDF toolbar groups PAGE/ZOOM/DOCUMENT (D255, SURF-6)
    "ovl.find.box": (404, 195),  # PDF find box under the edit row
    "ovl.find.prev": (747, 195),  # PDF find Previous after the summary shows (D358 flexing find box)
    "ovl.find.next": (825, 195),  # PDF find Next after the summary shows (D358 flexing find box)
    "pdf.highlight.remove": (1778, 351),  # Remove highlight in the PDF side column
    "pdf.close": (1042, 128),  # icon toolbar (D360)
    "menurow.base.open": (910, 81),  # Base menu Open row
    "menurow.base.close": (910, 687),  # Base menu Close row (height filled from menu_rows)
    "menurow.vault.open": (1038, 81),  # menu row under its title
    "portal.home": (467, 189),  # open-home (click 100,58)
    "portal.select": (1401, 927),  # open-select (click 1143,694)
    "menurow.vault.new": (1038, 109),  # menu row under its title
    "img.open": (959, 497),  # Edit image on hello.png, under the Open with / Reveal row (D260)
    "settings.load_theme": (792, 291),  # the Appearance page (SET-6)
    "editor.conflict": (882, 310),  # editor, note view (content starts 42 px higher, D257)
    "editor.conflict.keep_mine": (330, 223),  # conflict bar under the note tab strip (D257)
    "editor.conflict.changes": (845, 223),  # Show differences (D360)
    "editor.conflict.take_theirs": (488, 223),  # conflict bar under the note tab strip (D257)
    "editor.conflict.save_copy": (671, 223),  # conflict bar under the note tab strip (D257)
    "menurow.file.print": (84, 239),  # menu row under its title
    "side.history.oldest": (420, 318),  # the third version
    "side.history.changes": (904, 177),
    "side.history.row": (420, 222),  # first row under the two-row pane header (D268, D280)
    "side.history.restore": (736, 177),  # Restore this version under the history title
    # D268: the pane header. Re-check with the history scenario.
    "side.history.show_saves": (350, 121),
    "side.history.timeline": (313, 154),
    "side.history.pin": (416, 154),
    # D360: the turn-on notice, 360 px wide in the bottom right corner.
    "history.card.enable": (1600, 1008),
    "history.card.decline": (1687, 1008),
    # `note-clicks`: Start.md takes the row Welcome.md had.
    "tree.start": (70, 492),
    "note.link.line3": (606, 279),
    "note.word.suggestion1": (650, 301),  # in the menu that opens at that click
    "note.word.learn": (650, 336),  # under one suggestion, or under "No suggestions"
    "note.below.text": (804, 642),
    # The History pane's own turn-on button, under the empty-state line.
    "history.pane.enable": (455, 219),
    "pdf.page.rotate": (828, 128),  # icon toolbar (D360)
    "pdf.save_copy": (935, 128),  # icon toolbar (D360)
    "pdf.page.delete": (1165, 128),  # icon toolbar (D360)
    "pdf.page.more": (1238, 128),  # icon toolbar (D360)
    "pdf.page.crop": (1320, 157),  # icon toolbar (D360)
    "pdf.markup.highlight": (1395, 128),  # icon toolbar (D360)
    "pdf.markup.more": (1468, 128),  # icon toolbar (D360)
    "pdf.markup.text": (1550, 157),  # icon toolbar (D360)
    "pdf.markup.ink": (1550, 185),  # icon toolbar (D360)
    "pdf.markup.square": (1550, 213),  # icon toolbar (D360)
    "pdf.markup.underline": (1550, 241),  # icon toolbar (D360)
    "pdf.markup.popup": (1550, 269),  # icon toolbar (D360)
    "pdf.objects.more": (1698, 128),  # icon toolbar (D360)
    "pdf.objects.delete": (1790, 157),  # icon toolbar (D360)
    "pdf.objects.flatten": (1626, 128),  # icon toolbar (D360)
    "pdf.objects.detach": (1790, 213),  # icon toolbar (D360)
    "pdf.objects.form_fields": (1857, 128),  # icon toolbar (D360)
    "pdf.objects.attach": (1790, 185),  # icon toolbar (D360)
    "pdf.page.copy": (1320, 185),  # icon toolbar (D360)
    "pdf.form.input": (570, 225),  # the form field's value box
    "pdf.form.set": (733, 225),  # its Set button
    "editor.crossvault.link": (606, 218),  # editor, note view (content starts 42 px higher, D257)
    "attachment.extract_text": (959, 540),  # Extract text (OCR) on hello.png (D260)
    "img.open.2": (959, 317),  # Edit image on swatch.png, under the Open with / Reveal row (D260)
    "img.rotate.right": (314, 128),  # icon toolbar (D360)
    "img.flip.h": (344, 128),  # icon toolbar (D360)
    "img.scale.double": (434, 128),  # icon toolbar (D360)
    "img.tool.line": (479, 128),  # icon toolbar (D360)
    "img.draw.line.from": (952, 601),  # on the image, now centred near (640,453)
    "img.draw.line.to": (968, 617),  # on the image, now centred near (640,453)
    "img.tool.rectangle": (509, 128),  # icon toolbar (D360)
    "img.draw.rectangle.from": (950, 599),  # on the image, now centred near (640,453)
    "img.draw.rectangle.to": (970, 619),  # on the image, now centred near (640,453)
    "img.tool.ellipse": (539, 128),  # icon toolbar (D360)
    "img.draw.ellipse.from": (950, 601),  # on the image, now centred near (640,453)
    "img.draw.ellipse.to": (970, 619),  # on the image, now centred near (640,453)
    "img.tool.pen": (569, 128),  # icon toolbar (D360)
    "img.draw.pen.from": (952, 601),  # on the image, now centred near (640,453)
    "img.draw.pen.to": (968, 615),  # on the image, now centred near (640,453)
    "img.tool.highlighter": (599, 128),  # icon toolbar (D360)
    "img.draw.highlighter.from": (952, 615),  # on the image, now centred near (640,453)
    "img.draw.highlighter.to": (968, 619),  # on the image, now centred near (640,453)
    "img.tool.soften": (704, 128),  # icon toolbar (D360)
    "img.draw.soften.from": (954, 603),  # on the image, now centred near (640,453)
    "img.draw.soften.to": (968, 615),  # on the image, now centred near (640,453)
    "img.tool.pixelate": (734, 128),  # icon toolbar (D360)
    "img.draw.pixelate.from": (954, 611),  # on the image, now centred near (640,453)
    "img.draw.pixelate.to": (968, 619),  # on the image, now centred near (640,453)
    "img.tool.marker": (629, 128),  # icon toolbar (D360)
    "img.draw.marker.from": (958, 607),  # on the image, now centred near (640,453)
    "img.draw.marker.to": (962, 611),  # on the image, now centred near (640,453)
    "img.rotate.left": (284, 128),  # icon toolbar (D360)
    "img.flip.v": (374, 128),  # icon toolbar (D360)
    "img.scale.half": (404, 128),  # icon toolbar (D360)
    "img.undo": (779, 128),  # icon toolbar (D360)
    "img.redo": (809, 128),  # icon toolbar (D360)
    "img.save_jxl": (1023, 128),  # icon toolbar (D360)
    "img.save_copy": (894, 128),  # icon toolbar (D360)
    "img.text.tool": (659, 128),  # icon toolbar (D360)
    "img.text.place": (960, 636),  # on the image, now centred near (640,453)
    "img.text.select": (965, 628),  # on the image, now centred near (640,453)
    "img.text.drag.from": (965, 628),  # on the image, now centred near (640,453)
    "img.text.drag.to": (975, 641),  # on the image, now centred near (640,453)
    "img.text.bigger": (329, 167),  # text tool options row (D255)
    "img.text.smaller": (447, 167),  # text tool options row (D255)
    "img.text.white": (563, 167),  # text tool options row (D255)
    "img.text.yellow": (673, 167),  # text tool options row (D255)
    "img.replace": (1172, 128),  # icon toolbar (D360)
    # Canvas now uses the shared two-row formatting bar (ToolbarMode::Canvas): row 1 carries the
    # universal groups and the first three Add controls (history 3 + text 11 + add 3 = 17
    # controls; each universal button is 108 px at 1920x1080), and row 2 carries the rest (16
    # items: Add group, Edit 5, Group 5, View out/readout/in/fit, File export). The pane-local
    # canvas toolbar was removed, so the top of the canvas pane is the shared bar plus its tab
    # strip. These anchors derive from the wrapped-flow layout in `contract::toolbar_lines`.
    "canvas.add_card": (1634, 89),  # row 1, Add group first control
    "canvas.add_file_card": (1745, 89),  # row 1, Add group second control
    "canvas.zoom_out": (1377, 128),  # row 2, View group first control
    "canvas.zoom_in": (1607, 128),  # row 2, View group second control (after the readout)
    "canvas.zoom_fit": (1722, 128),  # row 2, View group third control
    # Pan/zoom slice 1: the `canvas` scenario opens an EMPTY board, whose fit is the
    # identity (scale 1, pan 0); the shared formatting bar moves the board surface down by
    # 40 px (bar 81.4 px minus the removed 41 px pane bar).
    "canvas.move_card.from": (396, 270),  # canvas card, board 66 px higher (D257)
    "canvas.move_card.to": (600, 377),  # canvas card, board 66 px higher (D257)
    "canvas.select.first": (396, 270),  # canvas card, board 66 px higher (D257)
    "canvas.link.start": (198, 128),  # row 2, Edit group Connect button
    "canvas.select.second": (605, 268),  # canvas card, board 66 px higher (D257)
    "canvas.link.finish": (198, 128),  # row 2, Edit group Connect button
    "canvas.delete": (313, 128),  # row 2, Edit group Delete button
    # Canvas toolbar controls clicked by the canvas-toolbar scenario (same shared bar layout).
    "canvas.toolbar.undo": (64, 89),  # row 1, universal Undo (routed to canvas_undo_redo)
    "canvas.toolbar.redo": (174, 89),  # row 1, universal Redo (routed to canvas_undo_redo)
    "canvas.toolbar.add_link": (1856, 89),  # row 1, Add group third control
    "canvas.toolbar.add_group": (67, 128),  # row 2, Add group continuation control
    "canvas.toolbar.node_colour": (428, 128),  # row 2, Edit group third control
    "canvas.toolbar.bring_front": (543, 128),  # row 2, Edit group fourth control
    "canvas.toolbar.send_back": (658, 128),  # row 2, Edit group fifth control
    "canvas.toolbar.group_background": (787, 128),  # row 2, Group group first control
    "canvas.toolbar.group_cover": (902, 128),  # row 2, Group group second control
    "canvas.toolbar.group_ratio": (1017, 128),  # row 2, Group group third control
    "canvas.toolbar.group_repeat": (1132, 128),  # row 2, Group group fourth control
    "canvas.toolbar.group_clear": (1247, 128),  # row 2, Group group fifth control
    "canvas.toolbar.export_png": (1853, 128),  # row 2, File group Export PNG
    "canvas.toolbar.first_card": (819, 537),  # card a centre on the shared-bar fitted board
    "canvas.toolbar.group": (740, 610),  # seeded group point off every card
    "diagram.mermaid.add_node": (966, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.source.edit": (1653, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.source.apply": (1848, 1034),  # Apply source, at the bottom of the Mermaid pane (D260)
    "diagram.mermaid.add_edge": (1138, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.delete_node": (1310, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.mermaid.direction": (1482, 128),  # Mermaid toolbar under the 32 px top row (D255/D257)
    "diagram.excalidraw.export.svg": (1384, 128),  # Excalidraw toolbar (D255/D257)
    "diagram.excalidraw.rectangle_tool": (969, 216),  # Excalidraw toolbar (D255/D257)
    "diagram.excalidraw.draw.rectangle.from": (1020, 633),  # Excalidraw toolbar (D255/D257)
    "diagram.excalidraw.draw.rectangle.to": (1220, 743),  # Excalidraw toolbar (D255/D257)
    "diagram.excalidraw.save_scene": (1806, 128),  # Excalidraw toolbar (D255/D257)
    "diagram.excalidraw.open_scene": (80, 462),  # scene.excalidraw in the tree (row 9, non-note tab)
    "diagram.excalidraw.export.png": (1595, 128),  # Excalidraw toolbar (D255/D257)
    "diagram.drawio.export.png": (570, 89),  # draw.io Export PNG, compact toolbar row 1
    # Native draw.io editing toolbar (scenario drawio-edit). The compact draw.io bar keeps the
    # shared two rows at y=89 and y=128, with label-sized buttons instead of stretched slots:
    # row 1 is History/Text + File + the first five Edit controls (split after Ungroup), row 2 is
    # the Edit continuation + View + Pages. The page tabs are in the pane's compact strip.
    "drawio.toolbar.export_svg": (462, 89),
    "drawio.toolbar.export_png": (570, 89),
    "drawio.toolbar.save": (652, 89),
    "drawio.toolbar.add_shape": (745, 89),
    "drawio.toolbar.add_edge": (840, 89),
    "drawio.toolbar.delete": (923, 89),
    "drawio.toolbar.group": (992, 89),
    "drawio.toolbar.ungroup": (1066, 89),
    "drawio.toolbar.front": (80, 128),
    "drawio.toolbar.back": (214, 128),
    "drawio.toolbar.style": (331, 128),
    "drawio.toolbar.zoom_out": (445, 128),
    "drawio.toolbar.zoom_in": (532, 128),
    "drawio.toolbar.zoom_fit": (596, 128),
    "drawio.page.add": (681, 128),
    "drawio.page.rename": (784, 128),
    "drawio.page.delete": (901, 128),
    "drawio.page.duplicate": (1031, 128),
    "drawio.page.tab0": (450, 193),  # compact page-strip tab (stays inside after renaming Overview)
    "drawio.toolbar.undo": (22, 89),
    "drawio.toolbar.redo": (49, 89),
    "drawio.shapes.toggle": (330, 193),  # Shapes dropdown in the compact pane strip
    "drawio.canvas.shape": (940, 620),  # centre of the Flow.drawio Start rectangle
    "drawio.inspect.box": (504, 352),  # centre of the Box vertex in Inspect.drawio
    "drawio.inspect.edge.selected": (772, 352),  # horizontal part of the edge in Inspect.drawio
    "drawio.inspect.group.empty": (504, 956),  # empty lower margin of the seeded group (id 8)
    # Right-hand Layers/Inspector panel: one compact button row per control (panel x 1618..1918).
    "drawio.inspect.geom_x": (1760, 435),
    "drawio.inspect.geom_y": (1760, 461),
    "drawio.inspect.geom_width": (1760, 487),
    "drawio.inspect.geom_height": (1760, 513),
    "drawio.inspect.label": (1760, 539),
    "drawio.inspect.rounded": (1760, 747),
    # Vertex property buttons (footer of the vertex inspector section).
    "drawio.inspect.prop_fill": (1760, 565),
    "drawio.inspect.prop_stroke": (1760, 591),
    "drawio.inspect.prop_stroke_width": (1760, 617),
    "drawio.inspect.prop_opacity": (1760, 643),
    "drawio.inspect.prop_rotation": (1760, 669),
    "drawio.inspect.prop_font_size": (1760, 695),
    "drawio.inspect.prop_font_color": (1760, 721),
    # Edge property buttons (edge inspector section, after the summary/bounds/source/target lines).
    "drawio.inspect.prop_edge_style": (1760, 578),  # edge inspector: summary, bounds, geometry, source, target lines, then properties
    "drawio.inspect.prop_start_arrow": (1760, 604),
    "drawio.inspect.prop_end_arrow": (1760, 630),
    "drawio.inspect.prop_exit_x": (1760, 656),
    "drawio.inspect.prop_exit_y": (1760, 682),
    "drawio.inspect.prop_entry_x": (1760, 708),
    "drawio.inspect.prop_entry_y": (1760, 734),
    "drawio.inspect.dashed": (1760, 760),
    "drawio.inspect.waypoint_add": (1760, 786),
    "drawio.inspect.waypoint_delete": (1760, 812),
    "drawio.inspect.waypoint_clear": (1760, 838),
    "drawio.inspect.disconnect_source": (1760, 864),
    "drawio.inspect.disconnect_target": (1760, 890),
    "drawio.palette.rectangle": (380, 225),  # first row of the opened Shapes dropdown
    "drawio.layer.tab0": (1760, 213),
    "drawio.layer.rename": (1760, 265),
    "drawio.layer.toggle": (1760, 317),
    "drawio.layer.add": (1760, 239),
    "drawio.layer.delete_added": (1760, 317),  # after Layer 2 shifts the panel rows down
    "drawio.layer.move_added": (1760, 369),  # Move selection to layer, shifted by Layer 2
    # Bases scenario anchors (measured from the base-edit captures).
    "base.embed.header": (650, 282),  # header row of ![[Board.base#Table|480x300]] in Base Embed.md
    "base.embed.row": (620, 318),  # first data row (Base One.md) of the same embed
    "tree.base_embed": (70, 412),  # Base Embed.md in the tree while a base fixture vault is open
    # Base row-2 toolbar button centres (measured from the Tools.base capture; the toolbar
    # geometry is the same in every Base scenario).
    "base.toolbar.save": (1725, 89),
    "base.toolbar.mode": (1849, 89),
    "base.toolbar.search": (68, 128),
    "base.toolbar.filter": (187, 128),
    "base.toolbar.sort": (306, 128),
    "base.toolbar.group": (425, 128),
    "base.toolbar.summary": (544, 128),
    "base.toolbar.view_type": (663, 128),
    "base.toolbar.add_view": (782, 128),
    "base.toolbar.row_height": (901, 128),
    "base.toolbar.markers": (1019, 128),
    "base.toolbar.image_fit": (1138, 128),
    "base.toolbar.copy": (1257, 128),
    "base.toolbar.export": (1376, 128),
    "base.toolbar.new_note": (1495, 128),
    "base.toolbar.checkbox": (1733, 128),
    "base.toolbar.kanban_next": (1852, 128),
    # Tools.base workspace controls (scenario `base-toolbar`).
    "base.tools.board_tab": (480, 195),
    "base.tools.done_cell": (540, 278),
    "base.tools.kanban_card": (700, 295),
    "base.view.cards": (485, 195),  # Cards view tab in the Base view strip
    "base.view.list": (595, 195),  # List view tab in the Base view strip
    "base.view.kanban": (712, 195),  # Board (kanban) view tab in the Base view strip
    "base.status.cell": (430, 278),  # status cell (row 0, column 1), editable property
    "base.edit_cell": (1614, 128),  # row 2 Edit cell button in Base mode
    "base.card": (375, 270),  # first card (Base One.md) in the Cards view
    "base.list.item": (340, 250),  # first list row (Base One.md) in the List view
    "base.kanban.card": (410, 295),  # first kanban card (Base Two.md) in the Board view
    # Calendar/Todo anchors (measured from the calendar-todo captures).
    "calendar.prev": (1137, 118),
    "calendar.today": (1232, 118),
    "calendar.next": (1311, 118),
    "calendar.filter": (1472, 118),
    "calendar.show_appointments": (1642, 118),
    "calendar.show_tasks": (1729, 118),
    "calendar.open": (1784, 118),
    "calendar.done": (1835, 118),
    "calendar.all": (1882, 118),
    "calendar.entry.row": (400, 244),
    "calendar.entry.check": (285, 244),
    "todo.filter": (1646, 118),
    "todo.open": (1784, 118),
    "todo.done": (1835, 118),
    "todo.all": (1882, 118),
    "todo.entry.row": (400, 198),
    "todo.entry.check": (285, 198),
    "base.undo": (67, 89),  # row 1 routed undo in Base mode
    "base.redo": (183, 89),  # row 1 routed redo in Base mode
    "editor.query.row": (611, 572),  # editor, note view (content starts 42 px higher, D257)
    "editor.query.task": (579, 351),  # editor, note view (content starts 42 px higher, D257)
    "menurow.view.close_split": (340, 416),  # menu row under its title
    "graph.filter.name": (410, 175),  # Filter by name box under the header
    "tab.split_divider.from": (963, 433),  # the 1 px divider in its 6 px hit area, centre of the panes
    "tab.split_divider.to": (1073, 493),  # 100 px to the right
    "editor.other_pane": (1135, 310),  # editor, note view (content starts 42 px higher, D257)
    "editor.own_pane": (414, 310),  # editor, note view (content starts 42 px higher, D257)
    "tab.close_split": (938, 160),  # tab strip under the toolbar on a note (D257)
    "tpl.row": (511, 162),  # first template row (D260)
    "tpl.insert": (1359, 117),  # Insert at the caret, Templates title row (D260)
    "tpl.new_note": (1546, 117),  # New note from template, Templates title row (D260)
    "tree.attachments.chevron": (23, 193),  # tree row, note view (tree starts 52 px higher, D257)
    "tree.attachments.file": (80, 226),  # tree row, note view (tree starts 52 px higher, D257)
    # Canvas C1 (D288): the seeded Board.canvas row, measured from the canvas-file capture. The
    # board is open already, so this click must focus it through the tree's own open route.
    "tree.canvas": (70, 402),
    "trash.row": (499, 162),  # first Trash row (D260)
    "trash.restore": (1738, 163),  # the first row's Restore button (D260)
    "tree.readme": (60, 350),  # README.md in the tree on a non-note tab
    "trash.empty": (1849, 117),  # Empty trash in the Trash title row (D260)
    "tree.welcome.after_purge": (60, 353),  # Welcome.md in the tree once README is gone, non-note tab
    "trash.delete": (1817, 163),  # the first row's Delete forever button (D260)
    "menurow.context.copy_path": (1609, 539),  # under the sidebar tab row and level row
    "editor.callout.header": (826, 208),  # the callout title line, first line of the note under the toolbar (D257)
    "frontmatter_index.sort.note": (300, 154),  # the frontmatter index's Note header, non-note tab (D260)
    "attachment.open": (856, 217),  # Open with default app, under the attachment's caption (D260)
    "attachment.reveal": (1059, 217),  # Reveal in file manager (D260)
    "canvas.board.empty": (1220, 863),  # empty canvas space, bottom right of the board (D260)
    # Canvas C2 (slice 3): card `a` of the seeded Board.canvas (80,80, 200x90) and the floating
    # editor's Done button, both measured/confirmed from card-editor-open.png in the
    # canvas-file run that first proved the editor (double-click opened it, Done closed it).
    # Pan/zoom slice 1 (proven by the D304 XTEST run): first open now fits Board.canvas
    # (bbox 80,80..560,330 = 480x250) into the board surface — under the shared two-row
    # toolbar it is origin (262,177), size 1396x874 — at scale 1.0 (capped), pan (378,232.5).
    # Every board-space anchor below shifts by that pan; the panel anchors shift with
    # card a (panel size stays at its 400x200 floor at scale 1.0). The shared bar moves
    # the fitted board +20 px from the old pane-bar geometry, so all tuples below carry that.
    "canvas.first_card": (819, 537),  # centre of card a at the fitted pan (shared bar shifts +20)
    "menurow.view.canvas_add_group": (830, 310),  # Canvas submenu last leaf (C6 groups, D334)
    "canvas.group_centre": (960, 614),  # centre of the created group at the fitted view (D334)
    "menurow.view.canvas_group_background": (830, 496),  # after Add group (412), +26 (D335)
    "menurow.view.canvas_group_background_clear": (830, 608),  # last leaf, +26 (D335)
    "menurow.view.canvas_link_card": (830, 282),  # after Clear group background (464), +26 (D337)
    "menurow.view.canvas_node_colour": (830, 375),  # after Add link card (490), +26 (D338)
    "menurow.view.canvas_bring_to_front": (830, 403),  # +26 (D338)
    "menurow.view.canvas_send_to_back": (830, 431),  # +26 (D338)
    "menurow.view.canvas_export_png": (830, 729),  # after Send to back (568), +26 (D339)
    "menurow.view.canvas_group_background_cover": (830, 524),  # after Export PNG (594), +26 (D344)
    "menurow.view.canvas_group_background_ratio": (830, 552),  # +26 (D344)
    "menurow.view.canvas_group_background_repeat": (830, 580),  # last leaf, +26 (D344)

    # Canvas C6 colours (D338): derivations from the canvas-file fitted geometry
    # (surface origin (262,177), pan (378,232.5), scale 1), proven by the direct canvas-colours
    # run (2026-12-12): card c centre board (330,285) -> window (650,492). The node popover
    # (284x120) centres on the node's centre: for a, board-local origin (96,143) -> window
    # (358,272); rows are 28 px with 6 px gaps after 8 px padding (swatches 280..308, hex
    # 314..342, Done 348..376 right-aligned). For c the origin shifts by (+150,+160).
    "canvas.colours_c_card": (970, 695),
    "canvas.node_colour_2_a": (795, 496),
    "canvas.node_done_a": (926, 557),
    "canvas.node_hex_box_c": (939, 690),
    "canvas.node_hex_apply_c": (1074, 690),
    "canvas.node_done_c": (1076, 717),
    "canvas.link_card_centre": (960, 614),  # centre of the created link card at the fitted view (D337, measured)
    "canvas.bg_cover_point": (670, 453),  # inside the cover group, off its card (D335, measure)
    # Canvas C5b (D333): anchors inside the fitted miniature in Embed.md, measured from the
    # canvas-embed run's embed-open.png (box ~x566-1045, y301-584; file card b centre).
    "canvas.embed_file_card": (946, 360),  # centre of card b (Welcome.md) in the miniature
    "canvas.embed_link_card": (946, 505),  # centre of link card d in the miniature, derived from card b (D337, measured)
    "canvas.embed_tree_row": (70, 462),  # Embed.md tree row, to return after the card opens Welcome.md
    "canvas.fitted_embed_row": (70, 461),  # Embed.md row in canvas-fitted, shifted by the shared bar
    "canvas.embed_centre": (806, 426),  # centre of the miniature box (wheel-zoom point)
    "canvas.embed_pan_from": (789, 438),  # inside the miniature (drag-pan start)
    "canvas.embed_pan_to": (899, 493),  # inside the miniature (drag-pan end)
    "canvas.card_close": (754, 512),  # the card editor's Done button at the fitted pan
    # Canvas C2 slice 4: the panel's formatting row. At the panel's 400 px floor the room
    # (400-16-40 = 344) sends the text, lists and blocks groups to the `»` overflow
    # (contract::overflow_groups moves blocks, then lists, then text), so Bold is a menu
    # row, not a bar button. Both anchors measured from card-overflow-menu.png: the toggle
    # is the bar's last 26 px button (bar buttons span y 270..296; toggle centre x 719 --
    # proven by the "toolbar overflow menu toggled" log line), and in the open menu (x
    # ~483..732) the Bold glyph band is y 228..237, centre (600,235). The panel floor was
    # raised from 320 to 400 px at slice-4 integration because the first run showed the
    # history+heading groups plus toggle drawing ~360 px wide, spilling the toggle outside
    # a 320 px panel where the click hit H6 instead.
    "canvas.card_overflow": (1096, 565),  # the panel's `»` overflow toggle at the fitted pan
    "canvas.card_bold": (927, 597),  # Bold row in the panel's overflow menu; the menu snaps to the window bottom
    # Pan/zoom slice 2 (derived at build time; all five anchors proven by the first canvas-wheel
    # run's screenshots and log markers — derivations in the slice-2 report). Fitted geometry as in slice 1: board surface origin
    # (262,177), size 1396x874, card a board rect (80,80,200x90) at scale 1.0 pan (378,232.5).
    # Panel wheel: panel top-left = origin + pan + card a origin = (400,286), 400x200, so its
    # editor body (below header + formatting bar) covers ~(600,430).
    "canvas.panel_wheel": (920, 634),
    # Space-pan drag ends on empty board at the fitted geometry: content bbox on screen is
    # x 400..880, y 286..536, so (900,600) -> (820,540) stays on the surface (262..1018,
    # 129..694) but off every card.
    "canvas.pan_from": (1220, 803),
    "canvas.pan_to": (1140, 743),
    # Ctrl+wheel zoom anchor: the centre of file card b (board 360,80,200x120; centre
    # (460,140) -> screen origin+pan+centre = (780,347) at the fitted view). A file card has
    # no rendered face, so the wheel zooms the board there (D3).
    "canvas.wheel_filecard": (1100, 550),
    # Middle-drag pan after the two zooms: any two surface points work (pan is a screen
    # delta; the board fills the surface at every zoom), chosen mid-surface.
    "canvas.wheelpan_from": (820, 603),
    "canvas.wheelpan_to": (940, 553),
    # Plain-wheel pan point: bottom-right of the surface, below the zoomed/panned content
    # bbox (derived bottom edge ~y271 board-local in the slice-2 report).
    "canvas.wheel_empty": (1270, 853),
    # Pan/zoom slice 3 (D247 anchor, derived at build time from the fitted geometry above —
    # surface origin (262,177), size 1396x874, fitted pan (378,232.5) at scale 1.0 — plus one
    # ctrl+equal step (x1.25 about the client centre (378,282.5) board-local), which makes the
    # pan (-22,26.25) at scale 1.25. The main session measures each from the named screenshots
    # (viewport-zoomed/card-selected for the handle, file-dragged for b's handle) before
    # trusting them. Card a (80,80,200x90) post-zoom: top-left window (340,255), size
    # (250,112.5), centre (465,312), SE corner (590,368) so its handle centre is (583,361);
    # after the (100,50) handle drag its centre is (515,336). File b (360,80,200x120)
    # post-zoom centre (815,330); after its (25,0) drag its SE corner is (965,405), handle
    # centre (958,398). The group (90,90,320x190) post-zoom sits at window (352,268) size
    # (400,237.5); (400,300) is inside it and under no card (a has moved to x>=540, b to
    # x>=715, c starts at y>=455 by then — see the scenario's step order).
    "canvas.zoomed_card_a": (785, 515),
    "canvas.card_a_handle": (903, 564),
    "canvas.card_a_centre_big": (835, 539),
    "canvas.file_b_centre": (1135, 533),
    "canvas.file_b_handle": (1278, 601),
    "canvas.group_body": (720, 503),
    # Interactive faces (canvas-face): FaceProof.canvas cards. Anchors measured from the first
    # canvas-face run's face-board-open.png glyph bands (task band y 277-288, wiki band
    # 299-308, Welcome word x 380-431; tree rows pitched 30px from the Café row):
    # Pan/zoom slice 1 (proven by the D304 XTEST run): FaceProof.canvas fits at scale 1.0
    # (bbox 80,80..720,330 = 640x250 into the same 1396x874 surface at origin (262,177)),
    # pan (298, 232.5) — every face anchor shifts by that pan, glyphs keep their size.
    "canvas.face.text": (718, 541),  # bold line of the `face` card at the fitted pan
    "canvas.face.checkbox": (655, 562),  # task checkbox glyph centre at the fitted pan
    "canvas.face.wiki": (703, 583),  # [[Welcome]] word centre at the fitted pan
    "canvas.face.web": (765, 606),  # https://example.com word centre, one line below the wiki (D336, measured)
    "canvas.face.tall": (780, 693),  # centre of the tall (30-line) card at the fitted pan
    "tree.face": (77, 432),  # FaceProof.canvas row in the tree
    # Canvas C3 (canvas-edges): fixed D247 anchors derived from the proven canvas-file fitted
    # geometry (surface origin (262,177), size 1396x874, fit pan (378,232.5) at scale 1.0; the
    # seed's bbox is the same 80,80..560,330, so the fit is the same). The created a->b edge
    # carries derived sides (a's right midpoint board (280,125), b's left (360,140)), so its
    # midpoint is board (320,132.5) -> window (640,339); e1 (a->c centres) midpoints at
    # board (255,205) -> (575,412), outside every card. The popover (284x176) centres on the
    # created edge's midpoint: board-local top-left (236,122) -> window (498,251); control
    # anchors derive from its rows (8 px padding, 6 px gaps: label 259..287, swatches
    # 293..315 starting after the Colour caption, hex 321..349, ends 355..377, Done
    # 383..405 right-aligned). Main session measures each from the named screenshots.
    "canvas.edge_new_mid": (960, 542),
    "canvas.edge_e1_mid": (895, 615),
    "canvas.edge_colour_2": (941, 507),
    "canvas.edge_hex_box": (929, 538),
    "canvas.edge_hex_apply": (1064, 538),
    "canvas.edge_from_end": (873, 570),
    "canvas.edge_to_end": (965, 570),
    "canvas.edge_done": (1066, 600),
    # Canvas C4 (canvas-create): fixed D247 anchors derived from proven geometry. The board
    # surface is the canvas-file one (origin (262,177), size 1396x874); the created board is
    # empty, so its view is the identity (scale 1, pan 0) and board points are surface-local.
    # The tree drag starts on Welcome.md's row, shifted +81 by the shared bar.
    # The drop (600,443) is board-local
    # (338,266), clear of the picker card at board centre (303,248,150x70; centre on screen
    # (640,417)) but overlapping it, and the dragged card's own centre is (675,478) -- the
    # double-click that must open Welcome.md through click_file. Measure all three from the
    # canvas-create screenshots (created-board-open, file-card-added, welcome-opened).
    "tree.drag_welcome": (70, 551),  # Welcome.md tree row after two creations, shifted +81 by the shared bar
    "canvas.drop_create": (600, 443),  # D247 anchor: board drop, picker-card overlap allowed
    "canvas.file_card_centre": (675, 478),  # D247 anchor: dragged card's centre (double-click)
    "menurow.vault.switch.after_two": (1038, 260),  # Switch vault… below two recent rows (D262); x re-measured (D357): Find's title moved Vault's dropdown to x 411-789, so the old 413 landed in its padding and never clicked
    "sidebar.tab.outline": (1677, 161),  # sidebar tab row, note view (D260)
    "sidebar.tab.backlinks": (1705, 161),  # sidebar tab row, note view (D260)
    "sidebar.tab.tags": (1733, 161),  # sidebar tab row, note view (D260)
    "sidebar.tab.properties": (1761, 161),  # sidebar tab row, note view (D260)
    "sidebar.tab.history": (1789, 161),  # sidebar tab row, note view (D260)
    "sidebar.row0": (1780, 231),  # first sidebar list row, note view (D260)
    "sidebar.property.add": (1735, 323),  # under the three properties of Welcome (D360)
    "sidebar.property.value0": (1840, 226),  # the first property's value (title), note view (D260)
    "editor.properties.chevron": (584, 217),  # the properties card's chevron, first line of Welcome (D259)
    "editor.properties.card": (1014, 217),  # the card's header right of "PROPERTIES" (not the chevron)
    "editor.broken.link": (682, 661),  # [[Does not exist yet]] after three wheel steps (dashed, muted)
    "editor.body": (914, 310),  # editor, note view (content starts 42 px higher, D257)
    # D279: a three-line loose file's text ends well above `editor.body`, and a press below the
    # last line lands on the scroll area, which takes focus from the editor. This anchor is on the
    # second text line of the loose-file scenario's note.
    "editor.loose.text": (804, 251),
    "tb.insert.pdf": (540, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.insert.mermaid": (600, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.insert.excalidraw": (660, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.insert.drawio": (720, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.insert.canvas": (780, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "tb.insert.file": (840, 128),  # fixed two-row formatting bar, row 2 (clickable at 1920x1080)
    "ovl.insert.row": (961, 181),  # first row of an Insert picker
    "settings.text_weight.400": (758, 563),  # Appearance page
    "settings.text_weight.500": (850, 563),  # Appearance page
    "settings.text_weight.700": (940, 563),  # Appearance page
    "files.vault_switcher": (132, 1034),  # foot of the Files panel
    "files.vault_outside": (980, 560),  # the note beside the switcher's list
    "files.vault_manage": (178, 993),  # Manage vaults, in the switcher's list
    "files.vault_row1": (178, 900),  # second vault of the switcher's list
    "tree.row.0": (70, 193),  # first row of the tree, note view
    "tree.row.3": (70, 283),  # fourth row of the tree, note view
    "tree.row.7": (70, 403),  # eighth row of the tree, note view
    "tree.row.10": (70, 493),  # eleventh row of the tree, note view
    "tree.row.11": (70, 523),  # twelfth row of the tree, note view
    "tree.row.12": (70, 553),  # thirteenth row of the tree, note view
    "tree.row.13": (70, 583),  # fourteenth row of the tree, note view
    "safety.caret": (700, 300),  # the end of the note's first text line
    "settings.autosave.300000": (1048, 415),  # Editor page
    "settings.retention.always": (1048, 547),  # Vault page
    "menurow.settings.vault": (1113, 137),  # menu row under its title
    "menurow.settings.history": (1113, 165),  # menu row under its title
    "menurow.settings.help": (1113, 193),  # menu row under its title
}

# Which row of `window/menus.rs` each menu anchor is. Its height above comes from the menu tables at run
# time (D360), so the second number written in ANCHORS for these is only where the row was in 0.4.4.
MENU_ROW_IDS: dict[str, str] = {
    "menurow.note.history": "menu.history",
    "menurow.note.pin_version": "menu.pin_version",
    "menurow.settings.editor": "menu.settings_editor",
    "menurow.find.note": "menu.find_note",
    "menurow.find.next": "menu.find_next",
    "menurow.find.previous": "menu.find_previous",
    "menurow.find.case": "menu.find_case",
    "menurow.find.whole_word": "menu.find_whole_word",
    "menurow.find.regex": "menu.find_regex",
    "menurow.find.wrap": "menu.find_wrap",
    "menurow.find.replace": "menu.replace_note",
    "menurow.file.new_note": "menu.new_note",
    "menurow.file.base_create": "base.create",
    "menurow.file.base_insert": "base.insert",
    "menurow.file.new_folder": "menu.new_folder",
    "menurow.file.quick_open": "menu.quick_open",
    "menurow.file.reopen_tab": "menu.reopen_tab",
    "menurow.file.quit": "menu.quit",
    "menurow.edit.undo": "menu.undo",
    "menurow.edit.redo": "menu.redo",
    "menurow.edit.cut": "menu.cut",
    "menurow.edit.copy": "menu.copy",
    "menurow.edit.paste": "menu.paste",
    "menurow.edit.select_all": "menu.select_all",
    "menurow.edit.palette": "menu.command_palette",
    "menurow.view.back": "menu.back",
    "menurow.view.forward": "menu.forward",
    "menurow.view.fold_all": "menu.fold_all",
    "menurow.view.unfold_all": "menu.unfold_all",
    "menurow.insert.block": "menu.insert_block",
    "menurow.insert.headings": "menu.insert_headings",
    "menurow.insert.lists": "menu.insert_lists",
    "menurow.insert.blocks": "menu.insert_blocks",
    "menurow.insert.dates": "menu.insert_dates",
    "menurow.insert.image": "menu.insert_image",
    "menurow.insert.pdf": "menu.insert_pdf",
    "menurow.insert.mermaid": "menu.insert_mermaid",
    "menurow.insert.drawio": "menu.insert_drawio",
    "menurow.insert.excalidraw": "menu.insert_excalidraw",
    "menurow.insert.canvas": "menu.insert_canvas",
    "menurow.insert.table": "menu.insert_table",
    "menurow.insert.headings.paragraph": "format.paragraph",
    "menurow.insert.lists.bullet": "format.bullet",
    "menurow.insert.blocks.fence": "format.fence",
    "menurow.insert.table.row_above": "format.table_row_above",
    "menurow.insert.dates.day": "insert.date_day",
    "menurow.insert.dates.month": "insert.date_month",
    "menurow.insert.dates.year": "insert.date_year",
    "menurow.insert.image.existing": "insert.image",
    "menurow.insert.pdf.new": "insert.new_pdf",
    "menurow.insert.mermaid.new": "insert.mermaid",
    "menurow.insert.mermaid.existing": "insert.existing_mermaid",
    "menurow.insert.drawio.existing": "insert.existing_drawio",
    "menurow.insert.excalidraw.existing": "insert.existing_excalidraw",
    "menurow.insert.canvas.new": "insert.new_canvas",
    "menurow.view.formatting": "menu.formatting",
    "menurow.settings.appearance": "menu.settings_appearance",
    "menurow.settings.vault": "menu.settings_vault",
    "menurow.settings.history": "menu.settings_history",
    "menurow.settings.help": "menu.settings_help",
    "menurow.file.new_tab": "menu.new_tab",
    "menurow.file.new_mermaid": "menu.new_mermaid",
    "menurow.file.new_drawio": "menu.new_drawio",
    "menurow.file.new_excalidraw": "menu.new_excalidraw",
    "menurow.file.new_pdf": "menu.new_pdf",
    "menurow.file.new_json": "menu.new_json",
    "menurow.file.new_txt": "menu.new_txt",
    "menurow.file.save_as": "menu.save_as",
    "menurow.view.calendar": "menu.calendar",
    "menurow.view.todo": "menu.todo",
    "menurow.view.frontmatter_index": "menu.frontmatter_index",
    "menurow.note.properties": "menu.properties",
    "menurow.note.monthly": "menu.monthly_note",
    "menurow.note.previous_daily": "menu.previous_daily",
    "menurow.note.next_daily": "menu.next_daily",
    "menurow.file.save": "menu.save",
    "menurow.file.close_tab": "menu.close_tab",
    "menurow.file.test_vault": "menu.open_test_vault",
    "menurow.find.search": "menu.search",
    "menurow.note.templates": "menu.templates",
    "menurow.note.today": "menu.daily_note",
    "menurow.vault.close": "menu.close_vault",
    "menurow.edit.rename": "menu.rename",
    "menurow.view.tasks": "menu.tasks",
    "menurow.note.trash_move": "menu.move_to_trash",
    "menurow.note.trash": "menu.trash",
    "menurow.note.weekly": "menu.weekly_note",
    "menurow.view.pdf.open": "menu.pdf_open",
    "menurow.view.pdf.new": "menu.pdf_new",
    "menurow.view.pdf.find": "menu.find_pdf",
    "menurow.view.pdf.page_next": "menu.pdf_page_next",
    "menurow.view.pdf.zoom_in": "menu.pdf_zoom_in",
    "menurow.view.pdf.close": "menu.pdf_close",
    "menurow.view.mermaid_open": "menu.mermaid_open",
    "menurow.view.mermaid_new": "menu.mermaid_new",
    "menurow.view.mermaid_editor": "diagram.menu_mermaid",
    "menurow.view.excalidraw_pick": "menu.excalidraw_open",
    "menurow.view.excalidraw_new": "menu.excalidraw_new",
    "menurow.view.excalidraw_editor": "diagram.menu_excalidraw",
    "menurow.view.drawio_pick": "menu.drawio_open",
    "menurow.view.drawio_new": "menu.drawio_new",
    "menurow.view.drawio_editor": "diagram.menu_drawio",
    "menurow.graph": "menu.graph",
    "menurow.graph_local": "menu.graph_local",
    "menurow.graph_whole_vault": "menu.graph_whole_vault",
    "menurow.graph_filters": "menu.graph_filters",
    "menurow.graph_filter_name": "menu.graph_filter_name",
    "menurow.graph_filter_tag": "menu.graph_filter_tag",
    "menurow.view.canvas_open": "menu.canvas_open",
    "menurow.view.canvas_new": "menu.canvas_new",
    "menurow.view.canvas_add": "menu.canvas_add",
    "menurow.view.canvas_add_file": "menu.canvas_add_file",
    "menurow.view.canvas_link": "menu.canvas_link",
    "menurow.view.canvas_delete": "menu.canvas_delete",
    "menurow.view.canvas_zoom_in": "menu.canvas_zoom_in",
    "menurow.view.canvas_zoom_out": "menu.canvas_zoom_out",
    "menurow.view.canvas_zoom_fit": "menu.canvas_zoom_fit",
    "menurow.base.open": "menu.base_open",
    "menurow.base.close": "menu.base_close",
    "menurow.vault.open": "menu.open_vault",
    "menurow.vault.new": "menu.new_vault",
    "menurow.file.print": "menu.print",
    "menurow.view.canvas_add_group": "menu.canvas_add_group",
    "menurow.view.canvas_group_background": "menu.canvas_group_background",
    "menurow.view.canvas_group_background_clear": "menu.canvas_group_background_clear",
    "menurow.view.canvas_link_card": "menu.canvas_link_card",
    "menurow.view.canvas_node_colour": "menu.canvas_node_colour",
    "menurow.view.canvas_bring_to_front": "menu.canvas_bring_to_front",
    "menurow.view.canvas_send_to_back": "menu.canvas_send_to_back",
    "menurow.view.canvas_export_png": "menu.canvas_export_png",
    "menurow.view.canvas_group_background_cover": "menu.canvas_group_background_cover",
    "menurow.view.canvas_group_background_ratio": "menu.canvas_group_background_ratio",
    "menurow.view.canvas_group_background_repeat": "menu.canvas_group_background_repeat",
    "menurow.view.backlinks": "menu.backlinks",
    "menurow.view.tags": "menu.tags",
    "menurow.view.split_right": "menu.split_right",
    "menurow.view.split_down": "menu.split_down",
    "menurow.view.close_split": "menu.close_split",
}
for _name, _row in MENU_ROW_IDS.items():
    ANCHORS[_name] = (ANCHORS[_name][0], _MENU_ROWS[_row])

SCENARIOS: dict[str, list[str]] = {
    # D192: every button on the single icon row, clicked by mouse. Each logs `click formatting <id>`.
    # The centres were measured from a real capture of the toolbar row; y=84 lands inside
    # every 26 px button there. They stay correct only while the layout in `formatting_bar` is
    # unchanged, so re-measure against a capture before moving anything in that bar.
    "formatting": [
        # D267: Tables.md with the caret on line 1, outside every table. History, text, the
        # heading buttons (Paragraph and H1-H6), lists, then blocks.
        "click:@tb.undo=format-undo",
        "click:@tb.redo=format-redo",
        "click:@tb.clear=format-clear",
        "click:@tb.bold=format-bold",
        "click:@tb.italic=format-italic",
        "click:@tb.strike=format-strike",
        "click:@tb.underline=format-underline",
        "click:@tb.highlight=format-highlight",
        "click:@tb.code=format-code",
        "click:@tb.math=format-math",
        "click:@tb.link=format-link",
        "click:@tb.wikilink=format-wikilink",
        "click:@tb.image=format-image",
        "click:@tb.footnote=format-footnote",
        "click:@tb.paragraph=format-paragraph",
        "click:@tb.h1=format-h1",
        "click:@tb.h2=format-h2",
        "click:@tb.h3=format-h3",
        "click:@tb.h4=format-h4",
        "click:@tb.h5=format-h5",
        "click:@tb.h6=format-h6",
        "click:@tb.bullet=format-bullet",
        "click:@tb.numbered=format-numbered",
        "click:@tb.task=format-task",
        "click:@tb.quote=format-quote",
        "click:@tb.callout=format-callout",
        "click:@tb.indent=format-indent",
        "click:@tb.outdent=format-outdent",
        "click:@tb.fence=format-fence",
        "click:@tb.math_block=format-math-block",
        "click:@tb.divider=format-divider",
        "click:@tb.convert_table=format-convert-table",
        "click:@tb.block.chart=block-chart",
        "click:@tb.block.query=block-query",
        "click:@tb.block.svg=block-svg",
        "click:@tb.block.html=block-html",
        "click:@tb.date=format-date",
        "click:@tb.formula=format-formula",
        "wait:1=formula-dialog",
        "key:Escape=formula-dialog-closed",
        # Insert table leaves the caret in the new table: the Table group appears and the blocks
        # and lists groups move into the overflow at 1280 px (D256). The 17 table buttons follow,
        # the destructive ones last.
        "click:@tb.table=format-table",
        "wait:1=table-group",
        "click:@tb.in_table.row_above=format-table-row-above",
        "click:@tb.in_table.row_below=format-table-row-below",
        "click:@tb.in_table.col_left=format-table-col-left",
        "click:@tb.in_table.col_right=format-table-col-right",
        "click:@tb.in_table.move_row_up=format-table-move-row-up",
        "click:@tb.in_table.move_row_down=format-table-move-row-down",
        "click:@tb.in_table.move_col_left=format-table-move-col-left",
        "click:@tb.in_table.move_col_right=format-table-move-col-right",
        "click:@tb.in_table.align_none=format-table-align-none",
        "click:@tb.in_table.align_left=format-table-align-left",
        "click:@tb.in_table.align_center=format-table-align-center",
        "click:@tb.in_table.align_right=format-table-align-right",
        "click:@tb.in_table.sort_asc=format-table-sort-asc",
        "click:@tb.in_table.sort_desc=format-table-sort-desc",
        "click:@tb.in_table.format=format-table-format",
        "click:@tb.in_table.delete_row=format-table-delete-row",
        "click:@tb.in_table.delete_col=format-table-delete-col",
        # The pointer stays on the last button; give GPUI time to show its hover label.
        "wait:8=format-tooltip",
        "wait:1=format-last",
        # D292 (F1): prove the button edits reached disk, not just the log. The copy-out
        # block below fails the scenario unless the saved file differs from the pristine vault.
        "key:ctrl+s=saved-formatting",
        "waitlog:saved Tables.md|20=formatting-saved",
    ],
    # The Insert group: three starter diagrams, and pickers over the vault's PDFs, files and canvases that put
    # in an embed. Only the open note changes on disk.
    "insert-files": [
        "wait:1=insert-start",
        "click:@tb.insert.mermaid=insert-mermaid",
        "wait:1=mermaid-drawn",
        "click:@tb.insert.excalidraw=insert-excalidraw",
        "click:@tb.insert.drawio=insert-drawio",
        "wait:1=diagrams-drawn",
        "click:@tb.insert.pdf=insert-pdf",
        "wait:1=pdf-picker",
        "click:@ovl.insert.row=pdf-chosen",
        "waitlog:insert   link to attachments/pages.pdf|20=pdf-linked",
        "click:@tb.insert.file=insert-file",
        "wait:1=file-picker",
        "type:hello=file-filtered",
        "wait:1=file-found",
        "click:@ovl.insert.row=file-chosen",
        "waitlog:insert   link to attachments/hello.png|20=file-linked",
        "click:@tb.insert.canvas=insert-canvas",
        "wait:1=canvas-picker",
        "click:@ovl.insert.row=canvas-chosen",
        "waitlog:insert   link to Board.canvas|20=canvas-linked",
        "key:ctrl+s=insert-saved",
        "holds:Welcome.md|```mermaid=holds-mermaid",
        "holds:Welcome.md|```excalidraw=holds-excalidraw",
        "holds:Welcome.md|```drawio=holds-drawio",
        "holds:Welcome.md|\\![[attachments/pages.pdf]]=holds-pdf",
        "holds:Welcome.md|\\![[attachments/hello.png]]=holds-file",
        "holds:Welcome.md|\\![[Board.canvas]]=holds-canvas",
        "holds:Welcome.md|This note links to other notes: [[Meeting notes]], [[Tables]]=holds-its-own-text",
        "changed:Welcome.md=only-the-note",
    ],
    # Each page of Settings has its own row in the Settings menu.
    "settings-menu": [
        "click:@menu.settings=settings-menu-open",
        "wait:1=settings-menu-rows",
        "click:@menurow.settings.appearance=menu-appearance",
        "wait:1=page-appearance",
        "click:@settings.close=close-appearance",
        "click:@menu.settings=settings-menu-editor",
        "click:@menurow.settings.editor=menu-editor",
        "wait:1=page-editor",
        "click:@settings.close=close-editor",
        "click:@menu.settings=settings-menu-vault",
        "click:@menurow.settings.vault=menu-vault",
        "wait:1=page-vault",
        "click:@settings.close=close-vault",
        "click:@menu.settings=settings-menu-history",
        "click:@menurow.settings.history=menu-history",
        "wait:1=page-history",
        "click:@settings.close=close-history",
        "click:@menu.settings=settings-menu-help",
        "click:@menurow.settings.help=menu-help",
        "wait:1=page-help",
    ],
    # The thickness of ordinary text: 400 and 700, then back to the default 500. The note is in each capture.
    "text-weight": [
        "wait:1=weight-start",
        "key:ctrl+alt+s=weight-settings",
        "wait:1=weight-page",
        "click:@settings.text_weight.400=weight-400",
        "click:@settings.close=weight-400-close",
        "wait:1=weight-400-note",
        "key:ctrl+alt+s=weight-settings-2",
        "click:@settings.text_weight.700=weight-700",
        "click:@settings.close=weight-700-close",
        "wait:1=weight-700-note",
        "key:ctrl+alt+s=weight-settings-3",
        "click:@settings.text_weight.500=weight-500",
        "click:@settings.close=weight-500-close",
        "wait:1=weight-500-note",
    ],
    # The vault switcher at the foot of the Files panel: a press outside closes its list, Manage vaults opens
    # Settings, and a row opens that vault in this window.
    "vault-switcher": [
        "wait:1=switcher-closed",
        "click:@files.vault_switcher=switcher-open",
        "wait:1=switcher-list",
        "click:@files.vault_outside=switcher-outside",
        "wait:1=switcher-closed-again",
        "click:@files.vault_switcher=switcher-manage-open",
        "click:@files.vault_manage=switcher-manage",
        "wait:1=switcher-settings",
        "click:@settings.close=switcher-settings-closed",
        "click:@files.vault_switcher=switcher-choose-open",
        "click:@files.vault_row1=switcher-choose",
        "wait:2=switcher-other-vault",
    ],
    # REQ-VLT-17: a vault laid out as Obsidian leaves one, with files that are easy to "repair" by accident.
    # Every surface that only looks is opened; then one note is typed in. The harness compares every byte,
    # time and permission of the vault with the start.
    "vault-safety": [
        "wait:1=safety-start",
        "click:@tree.row.7=safety-board",
        "wait:1=safety-board-open",
        "key:ctrl+p=safety-switch-1",
        "type:Bom=safety-switch-1-typed",
        "wait:1=safety-switch-1-found",
        "click:@ovl.switch.row=safety-bom",
        "wait:1=safety-bom-open",
        "click:@tree.row.10=safety-drawio",
        "wait:1=safety-drawio-open",
        "key:ctrl+p=safety-switch-2",
        "type:Windows=safety-switch-2-typed",
        "wait:1=safety-switch-2-found",
        "click:@ovl.switch.row=safety-windows",
        "wait:1=safety-windows-open",
        "click:@tree.row.11=safety-latin1",
        "wait:1=safety-latin1-open",
        "click:@tree.row.12=safety-linked",
        "wait:1=safety-linked-open",
        "click:@tree.row.13=safety-excalidraw",
        "wait:1=safety-excalidraw-open",
        "key:ctrl+p=safety-switch-3",
        "type:Welcome=safety-switch-3-typed",
        "wait:1=safety-switch-3-found",
        "click:@ovl.switch.row=safety-welcome",
        "wait:1=safety-welcome-open",
        "click:@tree.row.0=safety-attachments",
        "wait:1=safety-attachments-open",
        "click:@tree.row.3=safety-pdf",
        "wait:2=safety-pdf-open",
        "click:@menu.graph=safety-graph-menu",
        "click:@menurow.graph=safety-graph",
        "wait:2=safety-graph-open",
        "key:ctrl+shift+f=safety-search",
        "type:the=safety-search-typed",
        "wait:1=safety-search-found",
        "key:Escape=safety-search-closed",
        "key:ctrl+alt+r=safety-trash",
        "key:ctrl+alt+s=safety-settings",
        "wait:1=safety-settings-open",
        "click:@settings.close=safety-settings-closed",
        # A board chosen in the switcher opens as a board, never as text in the note editor.
        "key:ctrl+p=safety-switch-board",
        "type:Board=safety-switch-board-typed",
        "wait:1=safety-switch-board-found",
        "click:@ovl.switch.row=safety-board-again",
        "wait:1=safety-board-again-open",
        "changed:=safety-nothing-changed",
        "key:ctrl+p=safety-switch-4",
        "type:Windows=safety-switch-4-typed",
        "wait:1=safety-switch-4-found",
        "click:@ovl.switch.row=safety-windows-again",
        "wait:1=safety-windows-shown",
        "click:@safety.caret=safety-caret",
        "type:typed=safety-typed",
        "waitlog:saved Windows.md|20=safety-saved",
        "changed:Windows.md=safety-one-changed",
        "holds:Windows.md|typed=safety-holds-typed",
    ],
    # D256 / TB-4: at 125 % UI scaling the 900 px window has no room for every group. The blocks
    # group is in the `»` menu, and its rows run their commands.
    "toolbar-overflow": [
        "wait:1=overflow-start",
        "click:@tb.overflow=overflow-open",
        "wait:1=overflow-menu",
        "click:@tb.overflow.date=overflow-date",
        "wait:1=overflow-done",
    ],
    # GUI audit: the remaining visible menu rows, all driven by real mouse clicks. The Vault rows
    # raise portal folder dialogs; they are driven by the `vault-portal` scenario below.
    "menu-rows": [
        # History first: it needs the note that is open at launch, before New tab creates an empty one.
        "click:@menu.note=menu-note",
        "click:@menurow.note.history=note-history",
        "wait:1=history-tab",
        # D268: the Note menu also offers Pin this version.
        "click:@menu.note=menu-note-pin",
        "click:@menurow.note.pin_version=note-pin-version",
        "wait:1=pin-done",
        "click:@menu.note=menu-note-again",
        "click:@menurow.note.properties=note-properties",
        "wait:1=properties-tab",
        "click:@menu.settings=menu-settings",
        "click:@menurow.settings.editor=settings-page",
        "wait:1=settings-open",
        # SET-6: Settings is modal; close it before the next menu click reaches the bar.
        "click:@settings.close=settings-closed",
        "wait:1=settings-closed-shot",
        "click:@menu.view=menu-view",
        "click:@menurow.view.formatting=edit-formatting",
        "wait:1=formatting-toggled",
        "click:@menu.file=menu-file",
        "click:@menurow.file.new_tab=file-new-tab",
        "wait:1=new-tab",
        # D357: File's test-vault row opens the fixture copy, then reads Close test vault
        # and closes back to the picker — both directions in one run, at the row's end so
        # switching vaults cannot disturb the rows above.
        "click:@menu.file=menu-file-test-vault",
        "click:@menurow.file.test_vault=file-test-vault",
        "waitlog:vault    opened a copy of the test vault|30=test-vault-copy-opened",
        "wait:1=test-vault-opened",
        "click:@menu.file=menu-file-test-vault-again",
        "click:@menurow.file.test_vault=file-close-test-vault",
        "waitlog:vault    deleted temporary test vault copy|30=test-vault-copy-deleted",
        "wait:1=test-vault-closed",
    ],
    # GUI audit: more File/View/Note dropdown rows. The Vault rows (vault-portal) and Rename
    # (menu-edit-rest) have their own scenarios.
    "menu-rows-more": [
        "click:@menu.view=menu-view",
        "click:@menurow.view.frontmatter_index=view-frontmatter-index",
        "wait:1=frontmatter-index-open",
        "click:@menu.note=menu-note",
        "click:@menurow.note.templates=note-templates",
        "wait:1=templates-open",
        "click:@menu.note=menu-note-again",
        "click:@menurow.note.monthly=note-monthly",
        "wait:1=monthly-open",
        "click:@menu.file=menu-file",
        "click:@menurow.file.save=file-save",
        "wait:1=saved",
        "click:@menu.file=menu-file-again",
        "click:@menurow.file.close_tab=file-close-tab",
        "wait:1=tab-closed",
    ],
    # GUI audit: every context action is exercised from a fresh right-click on the same Outline row.
    "context-actions": [
        "clickright:@side.outline.row=menu-copy-link",
        "click:@menurow.context.copy_link=copy-link",
        "wait:1=link-copied",
        "clickright:@side.outline.row=menu-reveal",
        "click:@menurow.context.reveal=reveal",
        "wait:1=revealed",
        "clickright:@side.outline.row=menu-insert-link",
        "click:@menurow.context.insert_link=insert-link",
        "wait:1=link-inserted",
        "clickright:@side.outline.row=menu-copy-heading",
        "click:@menurow.context.copy_heading=copy-heading",
        "wait:1=heading-copied",
        "clickright:@side.outline.row=menu-open-tab",
        "click:@menurow.context.open_tab=open-note-tab",
        "wait:1=tab-opened",
        "clickright:@side.outline.row=menu-fold",
        "click:@menurow.context.fold=fold-heading",
        "wait:1=folded",
        "clickright:@side.outline.row=menu-history",
        "click:@menurow.context.history=history",
        "wait:1=history-open",
    ],
    # GUI audit: the context-menu rows that were still unclicked. Each needs a fresh right-click.
    # The context menu opens at the pointer; the anchors in ANCHORS follow the outline rows
    # and include the 36 px H1..H6 level row above them.
    "context-actions-more": [
        "clickright:@side.outline.row.2=menu-jump",
        "click:@menurow.context.jump=context-jump",
        "wait:1=jumped",
        "clickright:@side.outline.row.2=menu-split-right",
        "click:@menurow.context.split_right=context-split-right",
        "wait:1=split-right-opened",
        "clickright:@side.outline.row.2=menu-split-below",
        "click:@menurow.context.split_below=context-split-below",
        "wait:1=split-below-opened",
        "clickright:@side.outline.row.2=menu-rename",
        "click:@menurow.context.rename=context-rename",
        "wait:1=rename-box",
        "clickright:@side.outline.row.2=menu-trash-note",
        "click:@menurow.context.trash=context-trash-note",
        "wait:1=note-trashed",
    ],
    # GUI audit: menu rows not covered by menu-rows/menu-rows-more.
    "menu-rows-final": [
        "click:@menu.find=menu-find-final",
        "click:@menurow.find.search=edit-search",
        "wait:1=search-opened",
        "click:@ovl.refocus=refocus-search",
        "click:@menu.graph=menu-graph-final",
        "click:@menurow.graph=view-graph",
        "wait:1=graph-opened",
        # D287: the graph rows are their own menu now, so a leaf closes it and View is one click
        # away again; the old extra click that closed the still-open View menu is gone.
        "click:@menu.view=menu-view-split",
        "click:@menurow.view.split_down=view-split-down",
        "wait:1=split-down",
        "click:@menu.note=menu-note-final",
        "click:@menurow.note.today=note-today",
        "wait:1=today-opened",
        "click:@menu.vault=menu-vault",
        "click:@menurow.vault.close=vault-close-row",
        "wait:1=vault-closed",
    ],
    # GUI audit: the Edit rows that need a note and no file chooser. Rename opens the rename bar and
    # Escape closes it; Insert block opens the slash menu and Escape closes it.
    "menu-edit-rest": [
        "click:@menu.edit=edit-menu-rest",
        "click:@menurow.edit.rename=rename-row",
        "wait:1=rename-box",
        "key:Escape=rename-cancelled",
        "click:@menu.edit=edit-menu-rest-again",
        "click:@menu.insert=edit-menu-rest-insert",
        "click:@menurow.insert.block=insert-block-row",
        "wait:1=slash-menu",
        "key:Escape=slash-closed",
    ],
    # MENU-3: the Insert menu's submenus open and a leaf in each one runs its command.
    # Parent rows whose leaves share a toolbar command id have that command clicked elsewhere;
    # each unique new leaf (dates, image, new PDF, existing Mermaid/draw.io/Excalidraw, new
    # canvas) is clicked here and runs.
    "insert-menu": [
        "click:@menu.insert=insert-menu-open",
        "wait:1=insert-open",
        "click:@menurow.insert.headings=insert-headings-menu",
        "wait:1=insert-headings-open",
        "click:@menurow.insert.headings.paragraph=insert-headings-paragraph",
        "wait:1=insert-headings-done",
        "click:@menu.insert=insert-menu-lists",
        "click:@menurow.insert.lists=insert-lists-menu",
        "wait:1=insert-lists-open",
        "click:@menurow.insert.lists.bullet=insert-lists-bullet",
        "wait:1=insert-lists-done",
        "click:@menu.insert=insert-menu-blocks",
        "click:@menurow.insert.blocks=insert-blocks-menu",
        "wait:1=insert-blocks-open",
        "click:@menurow.insert.blocks.fence=insert-blocks-fence",
        "wait:1=insert-blocks-done",
        "click:@menu.insert=insert-menu-dates",
        "click:@menurow.insert.dates=insert-dates-menu",
        "wait:1=insert-dates-open",
        "click:@menurow.insert.dates.day=insert-date-day",
        "wait:1=insert-date-day-done",
        "click:@menu.insert=insert-menu-dates-2",
        "click:@menurow.insert.dates=insert-dates-menu-2",
        "click:@menurow.insert.dates.month=insert-date-month",
        "wait:1=insert-date-month-done",
        "click:@menu.insert=insert-menu-dates-3",
        "click:@menurow.insert.dates=insert-dates-menu-3",
        "click:@menurow.insert.dates.year=insert-date-year",
        "wait:1=insert-date-year-done",
        "click:@menu.insert=insert-menu-image",
        "click:@menurow.insert.image=insert-image-menu",
        "wait:1=insert-image-open",
        "click:@menurow.insert.image.existing=insert-image",
        "wait:1=insert-image-picker",
        "key:Escape=insert-image-closed",
        "click:@menu.insert=insert-menu-pdf",
        "click:@menurow.insert.pdf=insert-pdf-menu",
        "wait:1=insert-pdf-open",
        "click:@menurow.insert.pdf.new=insert-new-pdf",
        "waitlog:inserted new PDF blocks/Untitled.pdf at the caret|10=insert-new-pdf-done",
        "click:@menu.insert=insert-menu-mermaid",
        "click:@menurow.insert.mermaid=insert-mermaid-menu",
        "wait:1=insert-mermaid-open",
        "click:@menurow.insert.mermaid.new=insert-mermaid-new",
        "wait:1=insert-mermaid-new-done",
        "click:@menu.insert=insert-menu-mermaid-2",
        "click:@menurow.insert.mermaid=insert-mermaid-menu-2",
        "click:@menurow.insert.mermaid.existing=insert-existing-mermaid",
        "wait:1=insert-existing-mermaid-picker",
        "key:Escape=insert-existing-mermaid-closed",
        "click:@menu.insert=insert-menu-drawio",
        "click:@menurow.insert.drawio=insert-drawio-menu",
        "wait:1=insert-drawio-open",
        "click:@menurow.insert.drawio.existing=insert-existing-drawio",
        "wait:1=insert-existing-drawio-picker",
        "key:Escape=insert-existing-drawio-closed",
        "click:@menu.insert=insert-menu-excalidraw",
        "click:@menurow.insert.excalidraw=insert-excalidraw-menu",
        "wait:1=insert-excalidraw-open",
        "click:@menurow.insert.excalidraw.existing=insert-existing-excalidraw",
        "wait:1=insert-existing-excalidraw-picker",
        "key:Escape=insert-existing-excalidraw-closed",
        "click:@menu.insert=insert-menu-canvas",
        "click:@menurow.insert.canvas=insert-canvas-menu",
        "wait:1=insert-canvas-open",
        "click:@menurow.insert.canvas.new=insert-new-canvas",
        "waitlog:inserted new canvas blocks/Untitled.canvas at the caret|10=insert-new-canvas-done",
        "click:@menu.insert=insert-menu-table",
        "click:@menurow.insert.table=insert-table-menu",
        "wait:1=insert-table-open",
        "click:@menurow.insert.table.row_above=insert-table-row-above",
        "wait:1=insert-table-done",
    ],
    # MENU-2: the top-level PDF, Graph and Canvas menus. The PDF rows run the same methods the
    # PDF toolbar calls, so one row of each kind is clicked here and the toolbar scenario proves
    # the effect; the Graph and Canvas rows have no toolbar click of their own. A menu closes
    # after a leaf, so each row reopens its top-level menu.
    "view-function-menus": [
        "wait:1=view-fn-start",
        # New PDF creates a blank document beside the open note and opens it.
        "click:@menu.pdf=view-fn-pdf-new-open",
        "click:@menurow.view.pdf.new=fn-pdf-new",
        "wait:1=fn-pdf-new-done",
        # MENU-2 item 1: the filtered in-vault PDF picker, opened, filtered and chosen.
        "click:@menu.pdf=view-fn-pdf-pick-open",
        "click:@menurow.view.pdf.open=fn-pdf-open",
        "type:pages=fn-pdf-open-typed",
        "key:Return=fn-pdf-open-chosen",
        "wait:1=fn-pdf-open-done",
        "click:@menu.pdf=view-fn-pdf-open",
        "wait:1=view-fn-pdf-parent-shot",
        "click:@menurow.view.pdf.find=fn-pdf-find",
        "wait:1=fn-pdf-find-done",
        "click:@menu.pdf=view-fn-pdf-page-next-open",
        "click:@menurow.view.pdf.page_next=fn-pdf-page-next",
        "wait:1=fn-pdf-page-next-done",
        "click:@menu.pdf=view-fn-pdf-zoom-in-open",
        "click:@menurow.view.pdf.zoom_in=fn-pdf-zoom-in",
        "wait:1=fn-pdf-zoom-in-done",
        "click:@menu.pdf=view-fn-pdf-close-open",
        "click:@menurow.view.pdf.close=fn-pdf-close",
        "wait:1=fn-pdf-close-done",
        "click:@menu.graph=view-fn-graph-local-title",
        "click:@menurow.graph_local=fn-graph-local",
        "wait:1=fn-graph-local-done",
        "click:@menu.graph=view-fn-graph-filters-title",
        "click:@menurow.graph_filters=fn-graph-filters",
        "wait:1=fn-graph-filters-done",
        "click:@menu.canvas=view-fn-canvas-open",
        "click:@menurow.view.canvas_new=fn-canvas-open",
        "wait:1=fn-canvas-open-done",
        # C4: the menu's New canvas row asks for a name when no board is open; Enter creates
        # Canvas.canvas (the fn-canvas-open-done shot is the prompt — measure from it).
        "key:Return=fn-canvas-created",
        "wait:1=fn-canvas-created-done",
        "click:@menu.canvas=view-fn-canvas-add-open",
        "click:@menurow.view.canvas_add=fn-canvas-add",
        "wait:1=fn-canvas-add-done",
        "click:@menu.canvas=view-fn-canvas-link-open",
        "click:@menurow.view.canvas_link=fn-canvas-link",
        "wait:1=fn-canvas-link-done",
        "click:@menu.canvas=view-fn-canvas-delete-open",
        "click:@menurow.view.canvas_delete=fn-canvas-delete",
        "wait:1=fn-canvas-delete-done",
        # C4 (ticket §11): the Add file card row opens the all-files picker (Esc closes it,
        # nothing placed), and the three zoom rows run the toolbar zoom methods.
        "click:@menu.canvas=view-fn-canvas-add-file-open",
        "click:@menurow.view.canvas_add_file=fn-canvas-add-file",
        "wait:1=fn-canvas-add-file-picker",
        "key:Escape=fn-canvas-add-file-closed",
        "wait:1=fn-canvas-add-file-done",
        "click:@menu.canvas=view-fn-canvas-zoom-in-open",
        "click:@menurow.view.canvas_zoom_in=fn-canvas-zoom-in",
        "wait:1=fn-canvas-zoom-in-done",
        "click:@menu.canvas=view-fn-canvas-zoom-out-open",
        "click:@menurow.view.canvas_zoom_out=fn-canvas-zoom-out",
        "wait:1=fn-canvas-zoom-out-done",
        "click:@menu.canvas=view-fn-canvas-zoom-fit-open",
        "click:@menurow.view.canvas_zoom_fit=fn-canvas-zoom-fit",
        "wait:1=fn-canvas-zoom-fit-done",
        # MENU-2 item 6: on the canvas tab the PDF Close row is greyed, so the click must be
        # ignored and leave the canvas open. The Rust test asserts the "click ignored disabled" line.
        "click:@menu.pdf=view-fn-pdf-disabled-open",
        "click:@menurow.view.pdf.close=fn-pdf-close-disabled",
        "wait:1=fn-pdf-close-disabled-done",
    ],
    "menu-views-rest": [
        "click:@menu.view=view-menu-backlinks",
        "click:@menurow.view.backlinks=view-backlinks",
        "wait:1=backlinks-menu-open",
        "click:@menu.view=view-menu-tags",
        "click:@menurow.view.tags=view-tags",
        "wait:1=tags-menu-open",
        "click:@menu.view=view-menu-tasks",
        "click:@menurow.view.tasks=view-tasks",
        "wait:1=tasks-menu-open",
        "click:@menu.canvas=view-menu-canvas-pick",
        "click:@menurow.view.canvas_open=view-canvas-pick",
        "wait:1=canvas-picker-open",
        "key:Escape=view-canvas-pick-closed",
        "click:@menu.canvas=view-menu-canvas",
        "click:@menurow.view.canvas_new=view-canvas",
        # C4: no board is open, so New canvas asks for a name; Enter creates Canvas.canvas.
        "key:Return=view-canvas-created",
        "wait:1=canvas-menu-open",
        "click:@menu.mermaid=view-menu-mermaid-pick",
        "click:@menurow.view.mermaid_open=view-mermaid-pick",
        "wait:1=mermaid-picker-open",
        "key:Escape=view-mermaid-pick-closed",
        "click:@menu.mermaid=view-menu-mermaid-new",
        "click:@menurow.view.mermaid_new=view-mermaid-new",
        "wait:1=mermaid-new-open",
        "click:@menu.mermaid=view-menu-mermaid-editor",
        "click:@menurow.view.mermaid_editor=view-mermaid",
        "wait:2=mermaid-menu-open",
        "click:@menu.excalidraw=view-menu-excalidraw-pick",
        "click:@menurow.view.excalidraw_pick=view-excalidraw-pick",
        "key:Escape=view-excalidraw-pick-closed",
        "click:@menu.excalidraw=view-menu-excalidraw-new",
        "click:@menurow.view.excalidraw_new=view-excalidraw-new",
        "wait:1=excalidraw-new-open",
        "click:@menu.excalidraw=view-menu-excalidraw-editor",
        "click:@menurow.view.excalidraw_editor=view-excalidraw",
        "wait:2=excalidraw-menu-open",
        "click:@menu.drawio=view-menu-drawio-pick",
        "click:@menurow.view.drawio_pick=view-drawio-pick",
        "key:Escape=view-drawio-pick-closed",
        "click:@menu.drawio=view-menu-drawio-new",
        "click:@menurow.view.drawio_new=view-drawio-new",
        "wait:1=drawio-new-open",
        "click:@menu.drawio=view-menu-drawio-editor",
        "click:@menurow.view.drawio_editor=view-drawio",
        "wait:2=drawio-menu-open",
    ],
    # GUI audit: the Note rows that change the vault. The copied vault is throwaway: move the open
    # note to the trash, open the bin, then open this week's dated note.
    "menu-note-rest": [
        "click:@menu.note=note-menu-rest",
        "click:@menurow.note.trash_move=note-trash-move",
        "wait:1=note-trashed",
        "click:@menu.note=note-menu-rest-again",
        "click:@menurow.note.trash=note-trash",
        "wait:1=trash-open",
        "click:@menu.note=note-menu-rest-final",
        "click:@menurow.note.weekly=note-weekly",
        "wait:1=weekly-open",
    ],
    # GUI audit: a repeated open command focuses the existing surface instead of stacking a duplicate.
    "tabs-dedupe": [
        "key:ctrl+alt+s=settings-open",
        "wait:1=settings-opened",
        # SET-6: a second open is idempotent; the popup owns the keyboard, so it is closed before
        # a tab command is sent.
        "key:ctrl+alt+s=settings-again",
        "wait:1=settings-still-open",
        "click:@settings.close=settings-closed",
        "wait:1=settings-closed-shot",
        "key:ctrl+t=note-tab-back",
        "wait:1=note-active",
        # D260: Backlinks is a sidebar tab; Tasks is still a tab, so it shows the focusing.
        "key:ctrl+alt+j=tasks-open",
        "wait:1=tasks-opened",
        "key:ctrl+t=note-tab-back-2",
        "wait:1=note-active-2",
        "key:ctrl+alt+j=tasks-again",
        "wait:1=tasks-focused",
    ],
    # GUI audit: tab-title, tab-close, other-pane-tab and a tear-off drag.
    "tabs-controls": [
        "click:@tab.title=tab-title-clicked",
        "wait:1=title-focused",
        "click:@tab.new=tab-new-for-close",
        "wait:1=tab-added",
        "click:@tab.close=tab-close-clicked",
        "wait:1=tab-closed",
        "click:@menu.view=view-menu-split",
        "click:@menurow.view.split_right=split-right-again",
        "wait:2=two-panes-again",
        "click:@tab.other_pane=other-pane-tab",
        "wait:1=other-tab-focused",
        "drag:@tab.tear_off.from>@tab.tear_off.to=tear-off-tab",
        "wait:1=torn-off",
    ],
    # TABS-1: closing the last tab leaves the start surface; ctrl-w there is a no-op.
    "tab-close-last": [
        "key:ctrl+w=last-tab-close",
        "wait:1=start-shown",
        "key:ctrl+w=ctrl-w-on-start",
        "wait:1=start-still",
        "click:@start.new_note=start-new",
        "wait:1=note-from-start",
        "key:ctrl+w=start-again",
        "wait:1=start-again-shown",
        "click:@start.open_note=start-open",
        "wait:1=start-switch",
        "key:Escape=start-switch-closed",
        "click:@start.search=start-search",
        "wait:1=start-search-open",
        "key:Escape=start-search-closed",
        "click:@start.today=start-today",
        "wait:1=start-today-open",
    ],
    # GUI audit: the rows and buttons of the Backlinks and Tasks panels.
    "panel-controls": [
        # "Spaces in a name" is linked from Welcome, so its Backlinks row (now in the sidebar, D260)
        # opens Welcome.md.
        "click:@tree.spaces=open-spaces",
        "wait:1=spaces-open",
        "key:ctrl+alt+k=backlinks-open",
        "wait:1=backlinks-settled",
        "click:@sidebar.row0=backlinks-row",
        "wait:1=row-opened",
        # D260: a Tasks row opens its note on a click; back on the Tasks tab, the first row's checkbox
        # toggles that task where it is.
        "key:ctrl+alt+j=tasks-open",
        "wait:1=tasks-settled",
        "click:@side.tasks.done=tasks-done",
        "click:@side.tasks.all=tasks-all",
        "click:@side.tasks.open=tasks-open-again",
        # Escape empties the filter, so the row below is back in its place.
        "click:@side.tasks.filter=tasks-filter",
        "type:release",
        "wait:1=tasks-filtered",
        "key:Escape=tasks-unfiltered",
        "click:@side.tasks.row=tasks-row",
        "wait:1=task-note-opened",
        "key:ctrl+alt+j=tasks-again",
        "wait:1=tasks-settled-again",
        "click:@side.tasks.toggle=panel-task-toggle",
        "wait:1=task-toggled",
    ],
    # D260: the right sidebar's five tabs on Welcome.md, then another note, then a tab with no note.
    "sidebar": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@sidebar.tab.backlinks=tab-backlinks",
        "click:@sidebar.tab.tags=tab-tags",
        "click:@sidebar.tab.properties=tab-properties",
        "click:@sidebar.tab.history=tab-history",
        "click:@sidebar.tab.outline=tab-outline",
        "wait:1=outline-again",
        "click:@tree.spaces=other-note",
        "wait:1=follows-other",
        "click:@sidebar.tab.backlinks=other-backlinks",
        "wait:1=other-backlinks-shown",
        # SET-6: Settings is a popup, so the note's sidebar and status stay as they were.
        "key:ctrl+alt+s=settings-over-note",
        "wait:1=settings-over-note-shot",
        "click:@settings.close=settings-closed",
        "wait:1=note-kept",
    ],
    # GUI audit: tree folders, outline chevrons and outline text jumps.
    "tree-outline-clicks": [
        # The chevron sits at the left edge of the row; the first tree row starts at y=197.
        "click:@tree.chevron=tree-expand",
        "click:@tree.folder=tree-folder",
        "wait:1=folder-toggled",
        "click:@side.outline.chevron=outline-chevron",
        "wait:1=folded-by-chevron",
        "click:@side.outline.text=outline-text",
        "wait:1=jumped-by-text",
    ],
    # The right-pane Outline's H1..H6 controls: each sets the deepest heading level shown,
    # hiding deeper rows. The seeded note has one heading of every level 1 through 6.
    "outline-levels": [
        "click:@outline.level.h1=outline-h1",
        "click:@outline.level.h2=outline-h2",
        "click:@outline.level.h3=outline-h3",
        "click:@outline.level.h4=outline-h4",
        "click:@outline.level.h5=outline-h5",
        "click:@outline.level.h6=outline-h6",
        "wait:1=outline-h6-settled",
    ],
    # GUI audit: the Settings page's editor controls and the controls below the fold.
    "settings-controls": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-open",
        # SET-6: each section is a page; the rail row shows it. The Editor rows sit at the top of
        # their page (radio pitch 35 px), so the anchors do not move with Appearance.
        "click:@settings.section.editor=settings-scrolled",
        "wait:1=editor-section-shown",
        "click:@settings.autosave.2000=autosave-2000",
        "wait:1=autosave-set",
        "click:@settings.autosave.15000=autosave-15000",
        "wait:1=autosave-set-2",
        "click:@settings.autosave.300000=autosave-300000",
        "wait:1=autosave-set-3",
        "click:@settings.section.vault=section-vault",
        "wait:1=vault-section-shown",
        "click:@settings.retention.1_week=retention-1-week",
        "wait:1=retention-set",
        "click:@settings.retention.1_year=retention-1-year",
        "wait:1=retention-set-2",
        "click:@settings.retention.always=retention-always",
        "wait:1=retention-set-3",
        # D268: the Version history section, reached by its own section link. Each control logs
        # what it wrote, so a click that misses its row fails the marker assertion.
        "click:@settings.section.history=section-history",
        "wait:1=history-section-shown",
        "click:@settings.history.enabled=history-off",
        "wait:1=history-off-shown",
        "click:@settings.history.enabled=history-on",
        "wait:1=history-on-shown",
        # D268 §7: the per-vault repository choice. Don't use git detaches without deleting;
        # Create here turns it back on.
        "click:@settings.history.repository.1=repository-dont",
        "waitlog:settings history repository don't use git|30=repository-declined",
        "click:@settings.history.repository.0=repository-create",
        "waitlog:settings history repository create here|30=repository-created",
        "click:@settings.history.versions=versions-off",
        "wait:1=versions-off-shown",
        "click:@settings.history.saves=saves-off",
        "wait:1=saves-off-shown",
        # D284: turning the tie off and back on again, so one Save does not commit.
        "click:@settings.history.sync=history-sync-off",
        "waitlog:history sync saves false|30=history-sync-off-shown",
        "click:@settings.history.sync=history-sync-on",
        "waitlog:history sync saves true|30=history-sync-on-shown",
        "click:@settings.history.interval.30=interval-30",
        "wait:1=interval-set",
        # The throttle rows sit below the card's body; a wheel to the end puts them in view.
        "wheel:@settings.page_scroll,30=history-scrolled",
        "wait:1=history-bottom",
        "click:@settings.history.throttle.60=throttle-60",
        "waitlog:settings history save throttle 60 s|30=throttle-logged",
        "wait:1=throttle-set",
    ],
    # GUI audit: keyboard commands with no prior real-window evidence.
    # Reopening restores the closed tab's Untitled document, which has no note, so select the note
    # tab before ctrl-alt-g; otherwise the command resolves and refuses ("needs an open note") and
    # the test would still pass on the action marker alone (found in the eighth-gate review).
    "keys-more": [
        "click:@tab.new=tab-new-for-close",
        "wait:1=tab-added",
        "click:@tab.close=tab-closed-for-reopen",
        "wait:1=tab-closed",
        "key:ctrl+shift+t=reopen-closed",
        "wait:1=reopened",
        "click:@tab.note=note-tab-for-local-graph",
        "wait:1=note-active",
        "key:ctrl+alt+g=local-graph-key",
        "wait:1=local-graph",
    ],
    # GUI audit: graph list rows are clickable.
    "graph-list-row": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.view.list=list-view",
        "wait:1=list-shown",
        # D213 follow-up: the list now starts with a labelled header row, and the map's empty
        # hover-preview band is gone in list view, so the first row is at y 240.
        "click:@graph.row=graph-row",
        "wait:1=graph-row-opened",
    ],
    # GUI audit: Mermaid export buttons and the diagram rename control.
    "mermaid-export-rename": [
        "key:ctrl+alt+shift+v=mermaid-open",
        "wait:1=mermaid-ready",
        "click:@diagram.mermaid.select_start=select-start",
        "wait:1=start-selected",
        "click:@diagram.mermaid.export.svg=export-svg",
        "wait:1=svg-exported",
        "click:@diagram.mermaid.export.png=export-png",
        "wait:1=png-exported",
        "click:@diagram.mermaid.properties=properties-open",
        "wait:1=properties-shown",
        "click:@diagram.mermaid.label=label-box",
        "type:Changed=label-typed",
        "click:@diagram.mermaid.rename=diagram-rename",
        "wait:1=renamed",
    ],
    # GUI audit: PDF outline items jump to their page.
    "pdf-outline-click": [
        "wait:3=pdf-open",
        "click:@pdf.outline.toggle=outline-open",
        "wait:1=outline-panel",
        # The descendant bookmark points at page 2 (see fixtures/pdf-corpus/SOURCES.md), so a click
        # proves the view moved; the old click hit a page-1 bookmark that was already on screen.
        "click:@pdf.outline.item=outline-item",
        "wait:1=outline-jumped",
        # GUI audit: the Edit menu's Find in PDF row toggles the same bar the toolbar button does.
        "click:@menu.pdf=view-menu-pdf",
        "click:@menurow.view.pdf.find=find-pdf-row",
        "wait:1=find-toggled",
    ],
    # GUI audit: graph header controls. Each click now emits a `graph ...` app-log line (REQ-GRPH-8).
    "graph-controls": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        # The graph header is at y=170 here (no Appearance bar above it as in the appearance capture).
        # D213 hides the note outline on a graph tab, so the pane is 56 px wider and every
        # right-aligned header control moved with it; the map is centred and moved 25 px.
        "click:@graph.filter.orphans=orphans",
        "click:@graph.filter.attachments=attachments",
        "click:@graph.filter.unresolved=unresolved",
        "click:@graph.filter.folder=folder",
        "click:@graph.filter.tags=filters",
        "wait:1=filter-row",
        "click:@graph.view.map=map-view",
        "click:@graph.zoom.in=zoomed-in",
        "click:@graph.zoom.out=zoomed-out",
        "click:@graph.zoom.fit=fitted",
        # Opening a node closes the graph tab; do this last in this scenario.
        "drag:@graph.node.point>@graph.node.point=node-press",
        "wait:1=note-opened",
    ],
    # Small, deterministic graph scenarios: the header's button positions move when the view changes,
    # so each of these starts from a freshly opened graph instead of chaining several view switches.
    "graph-views": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.view.list=list-view",
        "wait:1=list-shown",
    ],
    "graph-local": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.scope.local=local-scope",
        "wait:1=local-shown",
    ],
    # D121: result rows of all four overlays must be clickable, not keyboard-only.
    "overlay-click": [
        "key:ctrl+shift+f=search-open",
        "wait:1=search-shown",
        "click:@ovl.search.row=search-row-clicked",
        "wait:1=search-note-opened",
        "click:@ovl.refocus=refocus-1",
        "key:ctrl+shift+p=palette-open",
        "wait:1=palette-shown",
        "click:@ovl.palette.row=palette-row-clicked",
        "wait:1=palette-command-ran",
        "click:@ovl.refocus=refocus-2",
        "key:ctrl+p=switch-open",
        "wait:1=switch-shown",
        "click:@ovl.switch.row=switch-row-clicked",
        "wait:1=switched",
        "click:@ovl.refocus=refocus-3",
        "key:ctrl+alt+i=slash-open",
        "type:chart=slash-shown",
        "click:@ovl.slash.row=slash-row-clicked",
        "wait:1=block-inserted",
    ],
    # Whole-library text search: "Attendees" is body text only in notes/Meeting notes.md, which is
    # not the open note. Typing it must replace the empty-query list with that note as the first hit.
    "search-vault-text": [
        "key:ctrl+shift+f=search-open",
        "wait:1=search-shown",
        "type:Attendees=query-typed",
        "wait:1=search-vault-results",
        "click:@ovl.search.row=search-vault-row",
        "wait:1=search-vault-opened",
        # D258: the overlay floats over the layout; a click on its scrim closes it.
        "key:ctrl+shift+f=search-again",
        "wait:1=search-again-shown",
        "click:@ovl.scrim=overlay-scrim",
        "wait:1=overlay-closed",
    ],
    # REQ-GRPH-2: the four controls that only appear for a local graph.
    "graph-local-controls": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.scope.local=local-scope",
        "wait:1=local-shown",
        # Less is disabled at depth 1 (D255), so More goes
        # first and Less then steps back. CommitMono keeps "Depth N" the same width as N changes.
        "click:@graph.depth.more=more-depth",
        "wait:1=depth-more",
        "click:@graph.depth.less=less-depth",
        "wait:1=depth-less",
        "click:@graph.direction=direction-changed",
        "wait:1=direction-set",
        "click:@graph.pin=pin-toggled",
        "wait:1=pinned",
        "click:@graph.scope.whole=whole-vault",
        "wait:1=whole-shown",
    ],
    "graph-close": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.close=graph-close",
        "wait:1=graph-closed",
    ],
    # MENU-2 items 4 and 7 (D287): the Graph menu's own heading and its three new rows. The scope
    # goes local first so "Whole vault" has something to change; each filter row opens the filter
    # row and puts the caret in its own box (the name row first, then the tag row).
    "graph-menu": [
        "click:@menu.graph=graph-menu-open",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.scope.local=local-scope",
        "wait:1=local-shown",
        "click:@menu.graph=graph-menu-vault",
        "click:@menurow.graph_whole_vault=menu-graph-whole-vault",
        "wait:1=whole-vault",
        "click:@menu.graph=graph-menu-name",
        "click:@menurow.graph_filter_name=menu-graph-filter-name",
        "wait:1=name-filter-row",
        "click:@menu.graph=graph-menu-tag",
        "click:@menurow.graph_filter_tag=menu-graph-filter-tag",
        "wait:1=tag-filter-row",
    ],
    # GUI audit: the appearance summary, its Settings shortcut, and the built-in theme reset.
    "appearance-all": [
        # D257: the header's Appearance button moved to Settings > Appearance...; the step labels
        # (and so the capture names the Rust test compares) are unchanged.
        "click:@menu.settings=appearance-open",
        "click:@menurow.settings.appearance=appearance-settings",
        "wait:1=settings-open",
        "click:@settings.reset=settings-reset",
        "wait:1=settings-reset-done",
    ],
    # GUI audit: the square Save icon button in the top row (D257; not just the Ctrl+S binding), and
    # the two square save toggle icons beside it (2026-12-10). Instant save goes on first (which
    # turns autosave off), then autosave goes on again (which turns instant save off), so the file
    # ends on the defaults and the Save button is clicked under the mode the other scenarios start
    # with.
    "save-button": [
        # Instant save is on in a new install (D365): the first click turns it off, the second on.
        "click:@row.instant_save=instant-save-off",
        "wait:1=instant-save-cleared",
        "click:@row.instant_save=instant-save-on",
        "wait:1=instant-save-set",
        "click:@row.autosave=autosave-on",
        "wait:1=autosave-set",
        "click:@row.save=save-clicked",
        "wait:1=saved",
    ],
    # Folder right-click -> New submenu: every standalone filetype is created inside the clicked
    # folder (notes/), not beside the active note, and opens in its matching viewer/editor. Canvas
    # goes last because its board has no formatting bar, which moves the tree up.
    "folder-new-menu": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "clickright:@tree.folder.notes=folder-menu-base",
        "wait:1=folder-menu-base-open",
        "click:@treemenu.folder.new=folder-parent-base",
        "wait:1=folder-parent-base-open",
        "click:@treemenu.new.base=folder-item-base",
        "waitlog:opened notes/Untitled.base|10=folder-new-base-done",
        "clickright:@tree.folder.notes=folder-menu-mermaid",
        "wait:1=folder-menu-mermaid-open",
        "click:@treemenu.folder.new=folder-parent-mermaid",
        "wait:1=folder-parent-mermaid-open",
        "click:@treemenu.new.mermaid=folder-item-mermaid",
        "waitlog:Untitled.mermaid (Mermaid diagram)|10=folder-new-mermaid-created",
        "waitlog:opened the Mermaid editor|5=folder-new-mermaid-opened",
        "clickright:@tree.folder.notes=folder-menu-drawio",
        "wait:1=folder-menu-drawio-open",
        "click:@treemenu.folder.new=folder-parent-drawio",
        "wait:1=folder-parent-drawio-open",
        "click:@treemenu.new.drawio=folder-item-drawio",
        "waitlog:Untitled.drawio (draw.io drawing)|10=folder-new-drawio-created",
        "waitlog:opened the draw.io editor|5=folder-new-drawio-opened",
        "clickright:@tree.folder.notes=folder-menu-excalidraw",
        "wait:1=folder-menu-excalidraw-open",
        "click:@treemenu.folder.new=folder-parent-excalidraw",
        "wait:1=folder-parent-excalidraw-open",
        "click:@treemenu.new.excalidraw=folder-item-excalidraw",
        "waitlog:Untitled.excalidraw (Excalidraw drawing)|10=folder-new-excalidraw-created",
        "waitlog:opened the Excalidraw editor|5=folder-new-excalidraw-opened",
        "clickright:@tree.folder.notes=folder-menu-pdf",
        "wait:1=folder-menu-pdf-open",
        "click:@treemenu.folder.new=folder-parent-pdf",
        "wait:1=folder-parent-pdf-open",
        "click:@treemenu.new.pdf=folder-item-pdf",
        "waitlog:Untitled.pdf (PDF)|10=folder-new-pdf-created",
        "wait:1=folder-new-pdf-opened",
        "clickright:@tree.folder.notes=folder-menu-json",
        "wait:1=folder-menu-json-open",
        "click:@treemenu.folder.new=folder-parent-json",
        "wait:1=folder-parent-json-open",
        "click:@treemenu.new.json=folder-item-json",
        "waitlog:Untitled.json (JSON file)|10=folder-new-json-created",
        "waitlog:notes/Untitled.json|10=folder-new-json-opened",
        "clickright:@tree.folder.notes=folder-menu-txt",
        "wait:1=folder-menu-txt-open",
        "click:@treemenu.folder.new=folder-parent-txt",
        "wait:1=folder-parent-txt-open",
        "click:@treemenu.new.txt=folder-item-txt",
        "waitlog:Untitled.txt (text file)|10=folder-new-txt-created",
        "waitlog:notes/Untitled.txt|10=folder-new-txt-opened",
        "clickright:@tree.folder.notes=folder-menu-canvas",
        "wait:1=folder-menu-canvas-open",
        "click:@treemenu.folder.new=folder-parent-canvas",
        "wait:1=folder-parent-canvas-open",
        "click:@treemenu.new.canvas=folder-item-canvas",
        "wait:1=folder-new-canvas-prompt",
        "key:Return=folder-new-canvas-submit",
        "waitlog:canvas   created notes/Canvas.canvas|10=folder-new-canvas-created",
        "waitlog:opened the board notes/Canvas.canvas|10=folder-new-canvas-opened",
    ],
    # File -> New standalone files: every type creates a valid Untitled file and opens it in
    # its own viewer/editor; the last two leave a loose text tab that Ctrl+S can save.
    "new-files": [
        "click:@menu.file=new-mermaid-title",
        "click:@menurow.file.new_mermaid=file-new-mermaid",
        "waitlog:Untitled.mermaid (Mermaid diagram)|10=new-mermaid-created",
        "waitlog:diagram  opened the Mermaid editor|5=new-mermaid-opened",
        "click:@menu.file=new-drawio-title",
        "click:@menurow.file.new_drawio=file-new-drawio",
        "waitlog:Untitled.drawio (draw.io drawing)|10=new-drawio-created",
        "waitlog:diagram  opened the draw.io editor|5=new-drawio-opened",
        "click:@menu.file=new-excalidraw-title",
        "click:@menurow.file.new_excalidraw=file-new-excalidraw",
        "waitlog:Untitled.excalidraw (Excalidraw drawing)|10=new-excalidraw-created",
        "waitlog:diagram  opened the Excalidraw editor|5=new-excalidraw-opened",
        "click:@menu.file=new-pdf-title",
        "click:@menurow.file.new_pdf=file-new-pdf",
        "waitlog:Untitled.pdf (PDF)|10=new-pdf-created",
        "wait:1=new-pdf-opened",
        "click:@menu.file=new-json-title",
        "click:@menurow.file.new_json=file-new-json",
        "waitlog:Untitled.json (JSON file)|10=new-json-created",
        "wait:1=new-json-opened",
        "click:@menu.file=new-txt-title",
        "click:@menurow.file.new_txt=file-new-txt",
        "waitlog:Untitled.txt (text file)|10=new-txt-created",
        "wait:1=new-txt-opened",
        "key:ctrl+s=new-txt-saved",
    ],
    # File -> Save as: the inline bar opens with the current path and the stem selected; Cancel
    # closes it untouched, then Save as writes the copy and follows it.
    "save-as": [
        "click:@menu.file=save-as-menu-open",
        "click:@menurow.file.save_as=file-save-as",
        "wait:1=save-as-bar",
        "click:@saveas.cancel=save-as-cancel",
        "waitlog:save     save as cancelled|5=save-as-cancelled",
        "click:@menu.file=save-as-menu-open-2",
        "click:@menurow.file.save_as=file-save-as-2",
        "wait:1=save-as-bar-2",
        "type:Copy=save-as-copied-name",
        "click:@saveas.go=save-as-go",
        "waitlog:save     save as blocks/Rich blocks.md -> blocks/Copy.md|10=save-as-done",
        "holds:blocks/Copy.md|# Rich blocks=save-as-content",
    ],
    # D360: the File and Edit rows. The note made here is undone, cut and pasted through the menu.
    "menu-file-edit": [
        "click:@menu.file=file-new-title",
        "click:@menurow.file.new_note=file-new-note",
        "wait:1=new-note",
        "type:first words=typed",
        "waitlog:saved Untitled.md|10=typed-saved",
        "click:@menu.edit=edit-undo-title",
        "click:@menurow.edit.undo=edit-undo",
        "wait:1=undone",
        "click:@menu.edit=edit-redo-title",
        "click:@menurow.edit.redo=edit-redo",
        "wait:1=redone",
        "click:@menu.edit=edit-select-title",
        "click:@menurow.edit.select_all=edit-select-all",
        "click:@menu.edit=edit-copy-title",
        "click:@menurow.edit.copy=edit-copy",
        "click:@menu.edit=edit-cut-title",
        "click:@menurow.edit.cut=edit-cut",
        "wait:1=cut-done",
        "click:@menu.edit=edit-paste-title",
        "click:@menurow.edit.paste=edit-paste",
        "wait:1=pasted",
        "click:@menu.edit=edit-palette-title",
        "click:@menurow.edit.palette=edit-palette",
        "wait:1=palette-open",
        "key:Escape=palette-closed",
        "click:@menu.file=file-open-title",
        "click:@menurow.file.quick_open=file-quick-open",
        "wait:1=switch-open",
        "key:Escape=switch-closed",
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@menu.view=view-back-title",
        "click:@menurow.view.back=view-back",
        "wait:1=went-back",
        "click:@menu.view=view-forward-title",
        "click:@menurow.view.forward=view-forward",
        "wait:1=went-forward",
        "key:ctrl+w=tab-closed",
        "wait:1=tab-gone",
        "click:@menu.file=file-reopen-title",
        "click:@menurow.file.reopen_tab=file-reopen",
        "wait:1=reopened",
        "click:@menu.file=file-folder-title",
        "click:@menurow.file.new_folder=file-new-folder",
        "wait:1=folder-bar",
        "click:@folderbar.cancel=folder-cancelled",
        "click:@menu.file=file-folder-title-2",
        "click:@menurow.file.new_folder=file-new-folder-2",
        "wait:1=folder-bar-2",
        "type:Drafts=folder-named",
        "click:@folderbar.go=folder-made",
        "waitlog:created Drafts|10=folder-shown",
        "click:@menu.file=file-quit-title",
        "click:@menurow.file.quit=file-quit",
        "waitlog:command  quit|10=quit-logged",
    ],
    # D360: the right-click menus of the tree and the tabs, and the two buttons over the tree.
    "tree-menu": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "clickright:@tree.readme.note=file-menu",
        "wait:1=file-menu-open",
        "click:@treemenu.file.open_tab=file-open-tab",
        "wait:1=readme-open",
        "clickright:@tree.readme.note=file-menu-link",
        "click:@treemenu.file.copy_link=file-copy-link",
        "clickright:@tree.readme.note=file-menu-rename",
        "click:@treemenu.file.rename=file-rename",
        "wait:1=rename-bar",
        "click:@renamebar.cancel=rename-cancelled",
        "clickright:@tree.readme.note=file-menu-rename-2",
        "click:@treemenu.file.rename=file-rename-2",
        "wait:1=rename-bar-2",
        "key:ctrl+a=rename-all",
        "type:Read first=rename-typed",
        "click:@renamebar.go=rename-done",
        "waitlog:rename   README.md -> |10=renamed",
        "click:@tree.folder.notes=folder-opened",
        "wait:1=folder-opened-shot",
        "clickright:@tree.folder.notes=folder-menu-close",
        "click:@treemenu.folder.collapse=folders-closed",
        "waitlog:all folders closed, 1 were open|5=folders-closed-shot",
        "clickright:@tree.folder.notes=folder-menu",
        "wait:1=folder-menu-open",
        "click:@treemenu.folder.trash=folder-trash",
        "wait:1=folder-asked",
        "click:@prompt.second=folder-trashed",
        "wait:2=folder-gone",
        "click:@files.sort=files-sort",
        "wait:1=sort-menu-open",
        "click:@sortmenu.down=sorted-down",
        "wait:1=sorted-down-shot",
        "click:@files.sort=files-sort-2",
        "click:@sortmenu.newest=sorted-newest",
        "wait:1=sorted-newest-shot",
        "click:@files.new_folder=files-new-folder",
        "wait:1=files-folder-bar",
        "click:@folderbar.cancel=files-folder-cancelled",
        "click:@files.new_note=files-new-note",
        "wait:1=files-note-made",
        "clickright:@tab.first=tab-menu",
        "wait:1=tab-menu-open",
        "key:Escape=tab-menu-closed",
        "clickright:@files.empty=empty-menu",
        "wait:1=empty-menu-open",
        "key:Escape=empty-menu-closed",
    ],
    # D360: a link to nothing makes its note (U58), and a click below the text writes at its end (U72).
    "note-clicks": [
        "write:Start.md|# Start\\n\\n[[Brand new]]\\n=start-written",
        "wait:3=start-listed",
        "click:@tree.start=start-open",
        "wait:1=start-shown",
        "click:@note.link.line3=link-clicked",
        "waitlog:created Brand new.md from a link|10=note-made",
        "click:@note.below.text=below-text",
        "type:zebra=typed-after-click",
        "waitlog:saved Brand new.md|10=new-note-saved",
        "holds:Brand new.md|zebra=text-on-disk",
        "holds:Start.md|[[Brand new]]=link-untouched",
    ],
    # D360: a drawn formula is clicked and changed in the formula editor; a new one is made with the toolbar button,
    # half of it in the LaTeX box; and Cancel leaves the note as it was.
    "formula": [
        "write:Sums.md|Energy $E=mc^2$ here.\\n\\n=sums-written",
        "key:ctrl+p=switcher",
        "type:Sums=sums-typed",
        "key:Return=sums-open",
        "waitlog:math     drawn 1 formulas|10=formula-drawn",
        "wait:1=drawn-shot",
        "click:@note.formula=formula-clicked",
        "waitlog:opened existing inline visual|5=formula-opened",
        "wait:1=opened-shot",
        "key:End=formula-end",
        "type:+1=formula-typed",
        "key:Return=formula-submitted",
        "waitlog:formula  written inline|5=formula-changed",
        "waitlog:saved Sums.md|10=change-saved",
        "holds:Sums.md|Energy $E = mc^2 + 1$ here.=change-on-disk",
        "key:ctrl+End=note-end",
        "click:@tb.formula=new-formula",
        "waitlog:opened new|5=new-opened",
        "type:a/b=fraction-typed",
        "click:@formula.inline=kind-inline",
        "click:@formula.block=kind-block",
        "click:@formula.latex=latex-box",
        "key:ctrl+End=latex-end",
        "type:-c=latex-typed",
        "wait:1=new-shot",
        "click:@formula.write=new-written",
        "waitlog:formula  written block|5=new-in-note",
        "wait:3=new-saved",
        "holds:Sums.md|\\frac{a}{b}-c=new-on-disk",
        "key:ctrl+alt+f=third-formula",
        "wait:1=third-shown",
        "type:zebra=third-typed",
        "click:@formula.cancel=third-cancelled",
        "waitlog:formula  cancelled|5=third-closed",
        "wait:1=end-shot",
    ],
    # E23: an unknown word is underlined, replaced from its menu, and added to the dictionary; the setting turns
    # it off. The dictionary is a small one the harness writes, so the machine's own do not matter.
    # D360: the end of a long note, and what undo and redo change, are scrolled into view.
    "caret-follow": [
        "write:Long.md|" + "Words in a line.\\n\\n" * 60 + "The last line.=long-written",
        "key:ctrl+p=switcher",
        "type:Long=long-typed",
        "key:Return=long-open",
        "waitlog:ok Long.md|10=long-opened",
        "wait:1=open-shot",
        "type:zebra=typed",
        "key:ctrl+End=end",
        "waitlog:to the caret, line 121|5=end-shown",
        "wait:1=end-shot",
        "key:ctrl+z=undo",
        "waitlog:to the caret, line 1|5=undo-shown",
        "wait:1=undo-shot",
    ],
    # D360: headings and list items fold from the View menu, and Tab after the last cell of a table adds a row.
    "folding": [
        "write:Fold.md|# Trip\\n\\n- Pack\\n  - Socks\\n  - Map\\n- Book\\n\\nLater.\\n\\n## Costs\\n\\n| What | Price |\\n| --- | --- |\\n| Bus | 9 |\\n=fold-written",
        "key:ctrl+p=switcher",
        "type:Fold=fold-typed",
        "key:Return=fold-open",
        "waitlog:Fold.md|10=fold-opened",
        "wait:1=open-shot",
        "click:@menu.view=view-menu-fold",
        "click:@menurow.view.fold_all=fold-all",
        "waitlog:fold     all: 3 folded|5=folded",
        "wait:1=folded-shot",
        "click:@menu.view=view-menu-unfold",
        "click:@menurow.view.unfold_all=unfold-all",
        "waitlog:fold     all: 0 folded|5=unfolded",
        "wait:1=unfolded-shot",
        "key:ctrl+End=table-end",
        "key:Up=table-last-row",
        "key:End=table-last-cell",
        "key:Tab=row-added",
        "type:Tram=row-typed",
        "key:ctrl+s=saved",
        "wait:1=row-shot",
        "holds:Fold.md|| Bus | 9 |=old-row-kept",
        "holds:Fold.md|Tram=row-on-disk",
    ],
    # D360: the folders of a vault are typed in Settings, checked, kept in the vault and used at once; a shortcut
    # does nothing behind Settings; the Note menu steps between daily notes.
    "folders": [
        "key:ctrl+alt+s=settings-open",
        "wait:1=settings-shown",
        "click:@settings.section.vault=vault-page",
        "wait:1=vault-page-shot",
        "wheel:@settings.page_scroll,30=folders-scrolled",
        "wait:1=folders-shown",
        "click:@settings.folder.daily=daily-box",
        "type:../out=outside-typed",
        "key:Return=outside-refused",
        "waitlog:folders not saved|5=refused",
        "wait:1=refused-shot",
        "key:ctrl+a=daily-again",
        "type:Daily=daily-typed",
        "key:ctrl+p=shortcut-behind",
        "waitlog:key ignored ctrl-p|5=shortcut-ignored",
        "click:@settings.folder.template=template-box",
        "type:Templates/Daily=template-typed",
        "click:@settings.folder.files=files-box",
        "type:media/new=files-typed",
        "wait:1=typed-shot",
        "click:@settings.folders.apply=apply",
        "waitlog:folders saved|5=saved",
        "wait:1=saved-shot",
        "holds:.regolith/settings.toml|attachments = \"media/new\"=folders-on-disk",
        "click:@settings.close=settings-closed",
        "click:@menu.note=menu-note",
        "click:@menurow.note.previous_daily=note-previous",
        "waitlog:opened Daily/2026-10-23.md|5=previous-open",
        "wait:1=previous-shot",
        "click:@menu.note=menu-note-2",
        "click:@menurow.note.next_daily=note-next",
        "waitlog:no note Next|5=no-next",
        "wait:1=no-next-shot",
        "key:ctrl+alt+d=today",
        "waitlog:opened Daily/2026-12|5=today-open",
        "clip:image/png|test_vaults/test_vault_primary/attachments/swatch.png=picture-copied",
        "key:ctrl+v=picture-pasted",
        "waitlog:paste    added media/new/Pasted picture|10=picture-added",
        "wait:1=picture-shot",
    ],
    "spelling": [
        "write:Start.md|# Start\\n\\nnotebok is open\\n=start-written",
        "wait:3=start-listed",
        "click:@tree.start=start-open",
        "waitlog:1 unknown words|10=word-underlined",
        "clickright:@note.link.line3=word-menu",
        "click:@note.word.suggestion1=word-replaced",
        "key:ctrl+s=word-saved",
        "wait:1=word-shot",
        "holds:Start.md|notebook is open=word-on-disk",
        "key:ctrl+Home=to-start",
        "key:Down=to-line-2",
        "key:Down=to-line-3",
        "key:Home=to-word",
        "type:zorblat =new-word",
        "wait:1=new-word-shot",
        "clickright:@note.link.line3=new-word-menu",
        "click:@note.word.learn=new-word-learnt",
        "waitlog:added a word to the dictionary|5=learnt",
        "clickright:@note.below.text=menu-below-text",
        "key:ctrl+comma=settings-over-menu",
        "wait:1=settings-shot",
        "click:@settings.section.editor=editor-page",
        "wait:1=editor-page-shot",
        "click:@settings.spelling.off=spelling-off",
        "waitlog:no dictionary in use|5=off",
        "wait:1=off-shot",
    ],
    # D360: a palette command that opens nothing must not leave the window without the keyboard.
    "keys-after-palette": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "key:ctrl+shift+p=palette",
        "type:whole vault=palette-typed",
        "key:Return=command-run",
        "wait:1=command-done",
        "key:ctrl+p=switcher",
        "waitlog:overlay  opened Switch|5=switcher-open",
    ],
    # D360: a picture and a file on the clipboard go into the vault and are linked.
    "paste-files": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@editor.body=editor-focus",
        "key:ctrl+End=note-end",
        "clip:image/png|test_vaults/test_vault_primary/attachments/swatch.png=picture-copied",
        "key:ctrl+v=picture-pasted",
        "waitlog:paste    added attachments/Pasted picture|10=picture-added",
        "wait:1=picture-shown",
        "key:Return=new-line",
        "clip:UTF8_STRING|fixtures/README.md=file-copied",
        "key:ctrl+v=file-pasted",
        "waitlog:paste    added attachments/README.md|10=file-added",
        "waitlog:saved Welcome.md|10=paste-saved",
    ],
    # D360: links, headings and tags are offered while they are typed.
    "autocomplete": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@editor.body=editor-focus",
        "key:ctrl+End=note-end",
        "type: [[tab=link-typed",
        "wait:1=link-offered",
        "key:Tab=link-chosen",
        "wait:1=link-written",
        "type: [[Tables#al=heading-typed",
        "wait:1=heading-offered",
        "key:Tab=heading-chosen",
        "type: [[pla=plan-typed",
        "wait:1=plan-offered",
        "click:@completion.last=plan-clicked",
        "wait:1=plan-written",
        "type: #me=tag-typed",
        "wait:1=tag-offered",
        "key:Down=tag-next",
        "key:Escape=tag-closed",
        "wait:1=tag-kept",
        "type:e=tag-more",
        "key:ctrl+s=saved",
        "waitlog:saved Welcome.md|10=saved-shown",
    ],
    # D357: in-note Find — the Find menu right of Edit opens the bar, typing searches, keys and
    # menu rows step, the option rows toggle (case, whole word, regex, wrap), Escape closes,
    # and ctrl-f reopens. The bar's own buttons are clicked at the end of the same run.
    "note-find": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@menu.find=find-menu-open",
        "click:@menurow.find.note=find-note-row",
        "wait:1=find-bar",
        "type:Welcome=find-typed",
        "wait:1=find-matches",
        "key:ctrl+g=find-next-key",
        "wait:1=find-stepped",
        "key:ctrl+shift+g=find-previous-key",
        "wait:1=find-back",
        # Escape reaches the box while it still holds focus (the menu clicks below move focus).
        "key:Escape=find-escape-close",
        "wait:1=find-gone",
        "key:ctrl+f=find-reopen-key",
        "wait:1=find-reopened",
        "click:@menu.find=find-menu-next-title",
        "click:@menurow.find.next=find-next-row",
        "wait:1=find-next-row-done",
        "click:@menu.find=find-menu-prev-title",
        "click:@menurow.find.previous=find-previous-row",
        "wait:1=find-prev-row-done",
        "click:@menu.find=find-menu-case-title",
        "click:@menurow.find.case=find-case-row",
        "wait:1=find-case-set",
        "click:@menu.find=find-menu-word-title",
        "click:@menurow.find.whole_word=find-whole-word-row",
        "wait:1=find-word-set",
        "click:@menu.find=find-menu-regex-title",
        "click:@menurow.find.regex=find-regex-row",
        "wait:1=find-regex-set",
        "click:@menu.find=find-menu-wrap-title",
        "click:@menurow.find.wrap=find-wrap-row",
        "wait:1=find-wrap-set",
        "click:@findbox.next=find-next-button",
        "wait:1=find-next-button-done",
        "click:@findbox.previous=find-previous-button",
        "wait:1=find-previous-button-done",
        "click:@findbox.case=find-case-chip",
        "wait:1=find-case-chip-done",
        "click:@findbox.whole_word=find-whole-word-chip",
        "wait:1=find-whole-word-chip-done",
        "click:@findbox.regex=find-regex-chip",
        "wait:1=find-regex-chip-done",
        "click:@findbox.wrap=find-wrap-chip",
        "wait:1=find-wrap-chip-done",
        # D360: the replace row, one match and then the rest.
        "click:@menu.find=find-menu-replace-title",
        "click:@menurow.find.replace=find-replace-row",
        "wait:1=replace-row-open",
        "type:Greetings=replace-typed",
        "click:@findbox.replace=replace-one",
        "wait:1=replaced-one",
        "click:@findbox.replace_all=replace-all",
        "wait:1=replaced-all",
        "click:@findbox.close=find-close-button",
        "wait:1=find-closed-final",
    ],
    # D357: mouseover menus — a submenu opened by hover/click closes on its own two seconds
    # after the pointer leaves it (the menu itself stays while the pointer is on the bar), and
    # the whole menu closes two seconds after the pointer leaves everything.
    "menu-hover": [
        "click:@menu.insert=insert-menu-open",
        "click:@menurow.insert.headings=history-parent",
        "wait:1=submenu-shown",
        "move:@row.autosave=pointer-to-bar",
        "wait:3=submenu-gone",
        "move:@editor.body=pointer-to-editor",
        "wait:3=menu-gone",
        # 0.5.5: Escape closes a menu while the note has the keyboard.
        "click:@menu.insert=insert-menu-again",
        "wait:1=menu-before-escape",
        "key:Escape=menu-escape",
        "wait:1=menu-escaped",
    ],
    # D266: the one scenario the harness hands the repository's own `test_vaults/test_vault_primary`, not a copy of it.
    # The app must open a copy and the save must land there; the Rust test asserts the committed
    # vault's digest is unchanged afterwards.
    "fixture-vault": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "click:@editor.body=focus-editor",
        "type:edited-in-the-copy=typed",
        "wait:1=typed-settled",
        "key:ctrl+s=save-pressed",
        "wait:1=saved",
        # Owner, 2026-12-24: closing the test vault deletes its temporary copy.
        "key:ctrl+alt+q=close-vault",
        "waitlog:vault    deleted temporary test vault copy|30=copy-deleted",
    ],
    # Item 5: every PDF-view tool logged. The toolbar is in the PDF tab, not an overlay.
    "pdf-tools": [
        # Coordinates from a capture after the two-row edit bar was added.
        "drag:@pdf.select_text.from>@pdf.select_text.to=select-text",
        "click:@pdf.highlight.add=highlight",
        "wait:1=highlight-added",
        "click:@pdf.zoom.out=zoom-out",
        "click:@pdf.zoom.in=zoom-in",
        "click:@pdf.fit_width=fit-width",
        # Next first: Previous on page 1 is a no-op and logs nothing. The jump settles the scroll
        # asynchronously, so give it a moment before Previous reads the visible page.
        "click:@pdf.page.next=next-page",
        "wait:2=page-two",
        "click:@pdf.page.prev=prev-page",
        # SURF-6: the page-number box. Select the number, type 2, press Enter: the view jumps and
        # the box keeps the typed page. Then Fit page.
        "click:@pdf.page.box=page-box",
        "key:ctrl+a=page-number-selected",
        "type:2=page-number-typed",
        "key:Return=page-submit",
        "wait:1=page-jumped",
        "click:@pdf.fit_page=fit-page",
        "click:@ovl.find.toggle=find-open",
        "wait:1=find-bar",
        "click:@ovl.find.box=find-box",
        "type:world=find-typed",
        "wait:1=find-results",
        "click:@ovl.find.prev=find-previous",
        # The action runs on mouse-up after the press receipt; let it finish before the next click,
        # or the queued state change lands between the next button's press and release.
        "waitlog:pdf      find previous|15=find-previous-done",
        "click:@ovl.find.next=find-next",
        "waitlog:pdf      find next|15=find-next-done",
        "click:@ovl.find.toggle=find-close",
        "click:@pdf.outline.toggle=outline-open",
        "wait:1=outline-panel",
        "click:@pdf.highlight.remove=remove-highlight",
        "wait:1=highlight-removed",
        "click:@pdf.close=pdf-close",
        "wait:1=pdf-closed",
    ],
    # The Vault rows. Both raise the system folder chooser; the portal harness types a folder
    # under {dest} and confirms it, so the row is exercised by a real mouse click, not a key.
    "vault-portal": [
        "click:@menu.vault=vault-menu-open-row",
        "click:@menurow.vault.open=vault-open-row-click",
        "waitwin:vault-open-dialog|30",
        "click:@portal.home=open-home",
        "key:ctrl+l=open-location",
        "type:{dest}/open-vault=open-typed",
        "key:Return=open-navigate",
        "click:@portal.select=open-select",
        # Wait for the switch itself, not a fixed time: under four shards the app can take
        # seconds, and a menu click queued behind the switch lands before the menu draws.
        "waitlog:this window shows another vault|60=opened-another-vault",
        "click:@menu.vault=vault-menu-new-row",
        "click:@menurow.vault.new=vault-new-row-click",
        "waitwin:vault-new-dialog|30",
        "click:@portal.home=new-home",
        "key:ctrl+l=new-location",
        "type:{dest}/new-vault=new-typed",
        "key:Return=new-navigate",
        "click:@portal.select=new-select",
        "wait:2=created-another-vault",
    ],
    # The image attachment pane's Edit image button (item 18). The OCR scenario uses the button
    # beneath it; this one proves the editor entry point itself.
    "attachment-edit": [
        "wait:2=attachment-image",
        "click:@img.open=edit-image",
        "wait:2=image-editor",
    ],
    # Load theme file... raises the system file chooser. The portal harness types the path of a valid
    # token file written by the scenario setup and confirms it (D150).
    "theme-portal": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-open",
        "click:@settings.load_theme=load-theme",
        "waitwin:theme-dialog|30",
        "click:@portal.home=theme-home",
        "key:ctrl+l=theme-location",
        "type:{dest}/paper.toml=theme-typed",
        "key:Return=theme-chosen",
        # The portal's answer comes back over D-Bus and the app then reads the file; under a loaded
        # batch two seconds was not enough and the teardown removed the window first (D234).
        "waitlog:theme    loaded |15=theme-loaded",
    ],
    # The merge-conflict bar (REQ-VLT-5). The harness types into the note, then writes the file on
    # disk from outside; the watcher reloads it and the document goes into conflict three times so
    # each choice button is a real click.
    "conflict": [
        "wait:2=conflict-open",
        "click:@editor.conflict=conflict-editor",
        "type:local change=conflict-typed",
        "write:Welcome.md|# Welcome\\n\\nChanged on disk.\\n=conflict-disk",
        # The bar appears when a save meets the disk change, not when the file is written. Waiting for
        # the autosave made the capture and the click race it (the second round's click missed the bar
        # and the gate failed). Save explicitly after the watcher settles.
        "wait:1=conflict-watch",
        "key:ctrl+s=conflict-save",
        "wait:2=conflict-bar",
        # D360: the message has a line of its own, the buttons stand under it. The differences open and close
        # before the choice.
        "click:@editor.conflict.changes=conflict-changes",
        "wait:1=conflict-changes-shown",
        "click:@editor.conflict.changes=conflict-changes-hidden",
        "click:@editor.conflict.keep_mine=keep-mine",
        "wait:1=mine-kept",
        "holds:Welcome.md|local change=mine-on-disk",
        "holds:Welcome.md|!Changed on disk=their-text-gone",
        "click:@editor.conflict=conflict-editor-2",
        "type:second local change=conflict-typed-2",
        "write:Welcome.md|# Welcome\\n\\nChanged again on disk.\\n=conflict-disk-2",
        "wait:1=conflict-watch-2",
        "key:ctrl+s=conflict-save-2",
        "wait:2=conflict-bar-2",
        "click:@editor.conflict.take_theirs=take-theirs",
        "wait:1=theirs-taken",
        "holds:Welcome.md|Changed again on disk=theirs-on-disk",
        "holds:Welcome.md|!second local change=my-text-gone",
        "click:@editor.conflict=conflict-editor-3",
        "type:third local change=conflict-typed-3",
        "write:Welcome.md|# Welcome\\n\\nChanged a third time.\\n=conflict-disk-3",
        "wait:1=conflict-watch-3",
        "key:ctrl+s=conflict-save-3",
        "wait:2=conflict-bar-3",
        "click:@editor.conflict.save_copy=save-copy",
        "wait:1=copy-saved",
        "holds:Welcome.md|Changed a third time=theirs-kept-beside-the-copy",
        "holds:Welcome.md|!third local change=copy-not-in-the-note",
    ],
    # Requires --portal: a private D-Bus session and the system's xdg-desktop-portal(-gtk).
    # Ctrl+L in the GTK folder dialog accepts an absolute destination; Return navigates into it
    # and the bottom-right Select button confirms the folder (the coordinates are from a 1920x1080
    # capture of the real dialog). The PDF lands in {dest}/<note title>.pdf.
    "print": [
        "click:@menu.file=file-menu-print",
        "click:@menurow.file.print=file-print",
        "waitwin:portal-dialog|30",
        "click:@portal.home=home",
        "key:ctrl+l=location",
        "type:{dest}/=destination-typed",
        "key:Return=navigate",
        "click:@portal.select=select-folder",
        "waitlog:print    wrote |30=printed",
    ],
    # D358: the 14th Outline context action (Print) opens the same folder chooser as File > Print
    # and writes the note's PDF. It needs a portal just like `print`.
    "context-print": [
        "clickright:@side.outline.row=menu-print",
        "click:@menurow.context.print=context-print",
        "waitwin:portal-dialog|30",
        "click:@portal.home=home-context-print",
        "key:ctrl+l=location-context-print",
        "type:{dest}/=destination-typed-context-print",
        "key:Return=navigate-context-print",
        "click:@portal.select=select-folder-context-print",
        "waitlog:print    wrote |30=printed-context",
    ],
    # MENU-2 item 2: Print on a PDF tab writes the PDF's own bytes through the same folder flow.
    "print-pdf": [
        "click:@menu.file=file-menu-print-pdf",
        "click:@menurow.file.print=file-print-pdf",
        "waitwin:portal-dialog|30",
        "click:@portal.home=home-pdf",
        "key:ctrl+l=location-pdf",
        "type:{dest}/=destination-typed-pdf",
        "key:Return=navigate-pdf",
        "click:@portal.select=select-folder-pdf",
        "waitlog:print    wrote |30=printed-pdf",
    ],
    # D139: a note's ctrl-c must reach the editor, not the PDF action. xdotool's key syntax uses
    # `+` between modifiers; `ctrl-shift+z` is the redo binding in editor-engine.
    # The dedicated settings page, reached with ctrl-alt-s (item 6).
    "settings": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-open",
        # SET-6: each settings section is its own page; the rail row opens it.
        "click:@settings.section.help=settings-help",
        "wait:1=help-visible",
        # The close button, and the backdrop, both close the popup (the second open remembers Help).
        "click:@settings.close=settings-closed",
        "wait:1=settings-closed-shown",
        "key:ctrl+alt+s=settings-reopened",
        "wait:1=settings-reopened-shot",
        "click:@settings.scrim=settings-scrim",
        "wait:1=settings-gone",
    ],
    # SET-5: the two scale rows are each one click in their own scenario, because a scale change
    # re-lays out the whole page and would move the second click's target.
    "settings-scale-text": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-scale-page",
        "click:@settings.text_scale.125=text-scale-125",
        "wait:1=text-scale-125-done",
    ],
    "settings-scale-ui": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-scale-page",
        "click:@settings.ui_scale.110=ui-scale-110",
        "wait:1=ui-scale-110-done",
    ],
    # The per-note version history, reached with ctrl-alt-h (item 1). The setup seeds a git repo with two
    # versions of Welcome.md so the list has real entries to preview and restore.
    "history": [
        "key:ctrl+alt+h=history-page",
        "wait:1=settle",
        # D268: the saves toggle and Pin sit in the pane header.
        "click:@side.history.show_saves=saves-shown",
        "wait:1=saves-listed",
        "click:@side.history.pin=pinned",
        # The pin's own log line is the completion receipt, not a guessed sleep: under four
        # parallel shards the commit can finish well after the press.
        "waitlog:history  pinned a version|30=version-created",
        # Select the most recent entry and preview it (the first row is at y 170..210, x 265..620).
        "click:@side.history.row=history-version",
        "wait:1=previewed",
        # Restore the selected version into the note (the button is at x 646..787, y 214..280).
        "click:@side.history.restore=history-restore",
        "waitlog:history  restored a version in one undoable step|30=restored",
        # D360: an older version, how it differs, and its text in the file without another edit.
        "click:@side.history.oldest=oldest-version",
        "click:@side.history.changes=changes-shown",
        "wait:1=changes-drawn",
        "click:@side.history.restore=oldest-restored",
        "waitlog:saved Welcome.md|15=restored-saved",
        "holds:Welcome.md|First version=restored-on-disk",
        "holds:Welcome.md|!Third version=newer-text-gone",
        # D268 §8.5: the same versions on the timeline. The click logs the view switch, and the
        # frame is captured so the axis and its day band can be looked at.
        "click:@side.history.timeline=timeline-shown",
        "waitlog:history  showing the timeline|30=timeline-drawn",
    ],
    # D268: the turn-on card. Both buttons are real window controls; the card itself is drawn over
    # the note, so it has its own scenario and its own vault with no repository.
    "history-ask": [
        "wait:2=card-shown",
        "click:@history.card.enable=turn-on",
        "waitlog:history  turned version history on|30=history-on",
    ],
    "history-ask-decline": [
        "wait:2=card-shown",
        "click:@history.card.decline=not-now",
        "wait:1=declined",
        # The History pane's empty state offers the same action, and its button must work too.
        "key:ctrl+alt+h=history-page",
        "wait:1=settle",
        "click:@history.pane.enable=enable-from-pane",
        # The pane's button logs only when the repository exists; wait for that line rather than
        # ending the scenario while a late mouse-up is still in flight.
        "waitlog:history  turned version history on|30=history-on",
    ],
    # D186: the same real repository with a configured filter must fail closed. The pane must show
    # the refusal rather than an empty list, and no preview success may be logged.
    "history-refused": [
        "key:ctrl+alt+h=history-page",
        "wait:1=settle",
    ],
    # PDF editing (item 17): rotate the visible page and save an edited copy to the vault.
    "pdf-edit": [
        "wait:3=pdf-open",
        # Rotate page and Save edited copy are in the header.
        "click:@pdf.page.rotate=rotate-page",
        "wait:2=pdf-rotated",
        "click:@pdf.save_copy=save-copy",
        "wait:2=pdf-saved",
    ],
    # D160: every button of the two-row PDF edit bar, driven by real clicks. The two file-picker
    # buttons come last so a dialog cannot swallow the other operations.
    "pdf-edit-all": [
        "wait:3=pdf-open",
        "click:@pdf.page.delete=delete-page",
        "wait:1=page-deleted",
        "click:@pdf.page.more=page-more",
        "click:@pdf.page.crop=crop-page",
        "wait:1=page-cropped",
        "click:@pdf.markup.highlight=add-highlight",
        "wait:1=highlight-added",
        "click:@pdf.markup.more=markup-more",
        "click:@pdf.markup.text=add-text",
        "wait:1=text-added",
        "click:@pdf.markup.more=markup-more-2",
        "click:@pdf.markup.ink=add-ink",
        "wait:1=ink-added",
        "click:@pdf.markup.more=markup-more-3",
        "click:@pdf.markup.square=add-square",
        "wait:1=square-added",
        "click:@pdf.markup.more=markup-more-4",
        "click:@pdf.markup.underline=add-underline",
        "wait:1=underline-added",
        "click:@pdf.markup.more=markup-more-5",
        "click:@pdf.markup.popup=add-popup",
        "wait:1=popup-added",
        # Delete an annotation before flattening: flatten makes the annotations part of the page.
        "click:@pdf.objects.more=objects-more",
        "click:@pdf.objects.delete=delete-annotation",
        "wait:1=annotation-deleted",
        "click:@pdf.objects.flatten=flatten",
        "wait:1=flattened",
        "click:@pdf.objects.more=objects-more-2",
        "click:@pdf.objects.detach=detach",
        "wait:1=detach-attempted",
        "click:@pdf.objects.form_fields=form-fields",
        "wait:1=fields-listed",
        "click:@pdf.objects.more=objects-more-3",
        "click:@pdf.objects.attach=attach-file",
        "wait:1=attach-dialog",
        "click:@pdf.page.more=page-more-2",
        "click:@pdf.page.copy=copy-pages",
        "wait:1=copy-dialog",
    ],

    # D170: open the form-field editor on a PDF that really has a field, type a value and save a copy.
    "pdf-form": [
        "wait:3=pdf-form-open",
        "click:@pdf.objects.form_fields=form-fields",
        "wait:2=form-panel",
        "click:@pdf.form.input=form-input",
        "type:Typed value=form-typed",
        "key:Return=form-submitted",
        "wait:2=form-set",
        "click:@pdf.form.set=form-set-button",
        "wait:1=form-set-clicked",
        "click:@pdf.save_copy=save-copy",
        "wait:2=form-saved",
    ],
    # D172: an ordinary Markdown link opens a read-only note from another vault. The harness seeds
    # a note with the link and a second vault beside the copied one.
    "crossvault": [
        "wait:2=cv-before",
        "click:@editor.crossvault.link=cv-note-click",
        "wait:2=cv-note-open",
    ],
    # D279 / REQ-WIN-12: Dolphin's "Open With" passes files with `%F`. Two Markdown files outside
    # every vault arrive in one batch; the running window must open one editable tab per file, with
    # the first focused, and save an edit in place without creating a `.regolith` folder.
    "loose-file": [
        "launch:{loose}/one-off.md|{loose}/second.md=launch-files",
        "waitlog:loose    opened {loose}/second.md|60=both-opened",
        "wait:1=loose-shown",
        "click:@editor.loose.text=focus-loose",
        # The click must reach the editor's text, not the empty scroll area below a short note:
        # the caret move is what proves the editor has focus for the typed keys.
        "waitlog:editor   SelectionChanged|20=loose-focus",
        "type:EDITED=typed",
        "wait:1=typed-done",
        "key:ctrl+s=saved",
        "waitlog:loose saved|20=save-done",
        "wait:1=done",
    ],
    # D279 / FILE-2: the same loose file on a window with no vault. The window is the picker; the
    # handoff must show the file as a tab instead of forcing the person to choose a vault first.
    "loose-file-picker": [
        "launch:{loose}/one-off.md=picker-launch",
        "waitlog:loose    opened {loose}/one-off.md|60=loose-shown",
        "wait:1=done",
    ],
    # OCR (item 19): read a text fixture with the real ocrs engine; the harness sets REGOLITH_OCR_DET/REC.
    "ocr": [
        "wait:2=ocr-attachment",
        "click:@attachment.extract_text=extract-text",
        # The engine loads two ONNX models and runs detection and recognition. That took 11.2 s on
        # this machine, against a 12 s sleep, so the old wait raced it and failed under load. Wait
        # for the result line itself (the Rust test asserts the same line).
        "waitlog:read 17 characters from attachments/hello.png|90=ocr-result",
    ],
    # Image editor (item 18): open a PNG attachment in the editor and apply real pixel operations.
    "image-editor": [
        "wait:2=image-attachment",
        "click:@img.open.2=edit-button",
        "wait:2=image-editor-open",
        "click:@img.rotate.right=rotate-right",
        "wait:1=rotated",
        "click:@img.flip.h=flip-h",
        "wait:1=flipped",
        "click:@img.scale.double=double",
        "wait:1=doubled",
        # Item 26: every drawing tool by mouse, while the image is enlarged so each drag lands on it.
        "click:@img.tool.line=line-tool",
        "drag:@img.draw.line.from>@img.draw.line.to=drew-line",
        "wait:1=line-drawn",
        "click:@img.tool.rectangle=rectangle-tool",
        "drag:@img.draw.rectangle.from>@img.draw.rectangle.to=drew-rectangle",
        "wait:1=rectangle-shown",
        "click:@img.tool.ellipse=ellipse-tool",
        "drag:@img.draw.ellipse.from>@img.draw.ellipse.to=drew-ellipse",
        "wait:1=ellipse-shown",
        "click:@img.tool.pen=pen-tool",
        "drag:@img.draw.pen.from>@img.draw.pen.to=drew-pen",
        "wait:1=pen-shown",
        "click:@img.tool.highlighter=highlighter-tool",
        "drag:@img.draw.highlighter.from>@img.draw.highlighter.to=drew-highlighter",
        "wait:1=highlighter-shown",
        "click:@img.tool.soften=soften-tool",
        "drag:@img.draw.soften.from>@img.draw.soften.to=drew-soften",
        "wait:1=soften-shown",
        "click:@img.tool.pixelate=pixelate-tool",
        "drag:@img.draw.pixelate.from>@img.draw.pixelate.to=drew-pixelate",
        "wait:1=pixelate-shown",
        "click:@img.tool.marker=marker-tool",
        "drag:@img.draw.marker.from>@img.draw.marker.to=drew-marker",
        "wait:1=marker-shown",
        # The remaining transforms, history and both save paths.
        "click:@img.rotate.left=rotate-left",
        "wait:1=rotated-left",
        "click:@img.flip.v=flip-v",
        "wait:1=flipped-v",
        "click:@img.scale.half=half",
        "wait:1=halved",
        "click:@img.undo=undo",
        "wait:1=undone",
        "click:@img.redo=redo",
        "wait:1=redone",
        # D148: the only photo output is JPEG XL, written as a real file beside the note.
        "click:@img.save_jxl=save-jxl",
        "wait:2=save-jxl-done",
        "click:@img.save_copy=save-copy",
        "wait:2=copy-saved",
        # D231: the text annotation. Choosing the tool opens its label box and a style row; the
        # capture after the click shows where they landed. Type the label, click the image to place
        # it, click it again to select it and drag it, restyle it, then Replace the original.
        "click:@img.text.tool=text-tool",
        "wait:1=text-tool-open",
        "type:Hi=text-typed",
        "click:@img.text.place=placed-text",
        "wait:1=text-placed",
        "click:@img.text.select=select-text",
        "wait:1=text-selected",
        "drag:@img.text.drag.from>@img.text.drag.to=drag-text",
        "wait:1=text-moved",
        "click:@img.text.bigger=text-bigger",
        "wait:1=text-resized",
        "click:@img.text.smaller=text-smaller",
        "wait:1=text-restored",
        "click:@img.text.white=text-white-action",
        "wait:1=text-white",
        "click:@img.text.yellow=text-yellow-action",
        "wait:1=text-yellow",
        "click:@img.replace=replace-image",
        # The snapshot and write can outlast a fixed sleep; wait for the line the Rust suite asserts.
        "waitlog:replaced attachments/swatch.png|20=replaced",
    ],
    # Canvas whiteboard (item 12): add cards, drag one, link two and delete one.
    # C4: the command now asks for a name first (prefilled "Canvas"); Enter creates
    # Canvas.canvas at the vault root and opens it. Every step after the creation is the
    # pre-C4 scenario unchanged — the board anchors are the empty board's, as they were.
    "canvas": [
        "key:ctrl+alt+shift+c=canvas-open",
        "wait:1=create-prompt",
        "key:Return=canvas-created",
        "wait:1=canvas-empty",
        "click:@canvas.add_card=add-card",
        "click:@canvas.add_card=add-card-2",
        "click:@canvas.add_card=add-card-3",
        "wait:1=cards-added",
        "drag:@canvas.move_card.from>@canvas.move_card.to=move-card",
        "wait:1=card-moved",
        "click:@canvas.select.first=select-first",
        "click:@canvas.link.start=link-start",
        "click:@canvas.select.second=select-second",
        "click:@canvas.link.finish=link-finish",
        "wait:1=arrow-added",
        "click:@canvas.delete=delete-card",
        "wait:1=card-deleted",
        # C2 (D288): the board's own undo history, by `Ctrl+Z`, restores the deleted card; redo
        # takes it away again, and a further undo steps back through the earlier changes.
        "key:ctrl+z=canvas-undo",
        "wait:1=card-restored",
        "key:ctrl+shift+z=canvas-redo",
        "wait:1=card-redone",
        "key:ctrl+z=canvas-undo-2",
        "wait:1=card-restored-again",
        # SURF-9 (D260): a double-click on empty board space adds a card.
        "doubleclick:@canvas.board.empty=board-double-click",
        "wait:1=card-added-by-double-click",
    ],
    # Canvas C4 (creation and the picker): one sequential scenario, because each proof builds
    # on the last — the collision refusal needs a created board, the picker and tree-drag cards
    # land on the corrected board, and the double-click opens from the dragged card. Splitting
    # it would re-create boards per scenario and re-derive the same tree rows. Steps: prompt
    # creates Canvas.canvas; close it, prompt again, Enter refuses (collision, prompt stays —
    # the create-collision-shown shot), select-all + corrected name creates "Created
    # board.canvas"; the toolbar zoom group runs; Add file card picks Welcome.md from the
    # all-files list (centre placement); a tree-row drag drops a second Welcome.md card at the
    # pointer (overlap allowed); Save writes both to disk; double-clicking the dragged file
    # card opens Welcome.md through click_file. Anchors are fixed D247 anchors (see ANCHORS).
    "canvas-create": [
        "key:ctrl+alt+shift+c=create-open",
        "wait:1=create-prompt",
        "key:Return=create-canvas",
        "wait:1=canvas-created-board",
        "key:ctrl+w=create-close-first",
        "wait:1=create-closed",
        "key:ctrl+alt+shift+c=create-reopen",
        "wait:1=create-prompt-again",
        "key:Return=create-collision",
        "wait:1=create-collision-shown",
        "key:ctrl+a=create-select-all",
        "type:Created board=create-corrected-name",
        "key:Return=create-corrected",
        "wait:1=created-board-open",
        "click:@canvas.zoom_in=zoom-in-button",
        "click:@canvas.zoom_out=zoom-out-button",
        "click:@canvas.zoom_fit=zoom-fit-button",
        "click:@canvas.add_file_card=add-file-card-button",
        "wait:1=add-file-picker",
        "type:Welcome=add-file-filter",
        "key:Return=add-file-chosen",
        "wait:1=file-card-added",
        "drag:@tree.drag_welcome>@canvas.drop_create=tree-drag-drop",
        "wait:1=tree-card-added",
        "key:ctrl+s=created-saved",
        "waitlog:canvas   saved Created board.canvas|20=created-saved-on-disk",
        "doubleclick:@canvas.file_card_centre=file-card-opened",
        "wait:1=welcome-opened",
    ],
    # Canvas toolbar (shared two-row formatting bar): every Canvas mode control runs its real
    # board action. The seed is the canvas-file board plus a group inside the same bbox, so the
    # fitted geometry matches and the group point is clear of every card.
    "canvas-toolbar": [
        "waitlog:canvas   opened the board Board.canvas|20=toolbar-board-open",
        "click:@canvas.toolbar.add_link=toolbar-add-link",
        "waitlog:canvas   link prompt opened|10=toolbar-link-prompt",
        "key:Escape=toolbar-link-cancel",
        "waitlog:canvas   link creation cancelled|10=toolbar-link-cancelled",
        "click:@canvas.toolbar.add_group=toolbar-add-group",
        "waitlog:canvas   group added |10=toolbar-group-added",
        "click:@canvas.toolbar.undo=toolbar-undo",
        "waitlog:canvas   undo|10=toolbar-undone",
        "click:@canvas.toolbar.redo=toolbar-redo",
        "waitlog:canvas   redo|10=toolbar-redone",
        "click:@canvas.toolbar.first_card=toolbar-select-card",
        "wait:1=toolbar-card-selected",
        "click:@canvas.toolbar.node_colour=toolbar-node-colour",
        "waitlog:canvas   node colour editing a|10=toolbar-node-colour-open",
        "key:Escape=toolbar-node-colour-cancel",
        "waitlog:canvas   node colour popover cancelled a|10=toolbar-node-colour-closed",
        "click:@canvas.toolbar.bring_front=toolbar-bring-front",
        "waitlog:node brought to front a|10=toolbar-brought-front",
        "click:@canvas.toolbar.send_back=toolbar-send-back",
        "waitlog:node sent to back a|10=toolbar-sent-back",
        "click:@canvas.toolbar.group=toolbar-select-group",
        "wait:1=toolbar-group-selected",
        "click:@canvas.toolbar.group_background=toolbar-group-background",
        "waitlog:opened GroupBackground|10=toolbar-group-background-open",
        "key:Escape=toolbar-group-background-close",
        "waitlog:overlay  closed|10=toolbar-group-background-closed",
        "click:@canvas.toolbar.group_cover=toolbar-group-cover",
        "waitlog:group background style set g cover|10=toolbar-group-cover-set",
        "click:@canvas.toolbar.group_ratio=toolbar-group-ratio",
        "waitlog:group background style set g ratio|10=toolbar-group-ratio-set",
        "click:@canvas.toolbar.group_repeat=toolbar-group-repeat",
        "waitlog:group background style set g repeat|10=toolbar-group-repeat-set",
        "click:@canvas.toolbar.group_clear=toolbar-group-clear",
        "waitlog:group background cleared g|10=toolbar-group-cleared",
        "click:@canvas.toolbar.export_png=toolbar-export-png",
        "waitlog:canvas   exported |10=toolbar-exported",
    ],
    # Canvas C1 (D288): a `.canvas` file restored from the layout opens as a board and draws its
    # cards and edge. Read-only in this phase, so the evidence is the open line and the picture.
    # Canvas C2 slice 3: double-clicking the text card opens its floating editor; Done commits
    # the rewritten text into the node (one board undo step) and Ctrl+S writes the board out —
    # the harness copies the saved Board.canvas out and the Rust suite asserts node a's text.
    # Canvas C2 slice 4: after the rewrite, select all again and apply Bold from the panel's own
    # formatting row -- at the 320 px panel width the text group sits in the `»` overflow menu,
    # so the toggle is clicked first -- then type `!` after End: it lands in the card only if
    # focus survived the bar/menu clicks, and the disk assert is `**Rewritten card**!`.
    "canvas-file": [
        "wait:2=canvas-board-open",
        # The tree's own route (click_file -> open_attachment -> open_canvas_file) focuses the
        # board that is already open instead of stacking a second tab.
        "click:@tree.canvas=canvas-tree-click",
        "wait:1=canvas-tree-focused",
        "doubleclick:@canvas.first_card=card-editor-open",
        "key:ctrl+a=card-select-all",
        "type:Rewritten card=card-rewritten",
        "key:ctrl+a=card-select-all-bold",
        "click:@canvas.card_overflow=card-overflow-menu",
        "click:@canvas.card_bold=card-bold",
        "key:End=card-end",
        "type:!=card-banged",
        "click:@canvas.card_close=card-closed",
        "key:ctrl+s=card-saved",
        "waitlog:canvas   saved Board.canvas|20=card-saved-on-disk",
    ],
    # Canvas C6 link cards (D337): View > Canvas > Add link card... opens the address prompt;
    # a valid https address creates a centred card, an invalid one is refused with the prompt
    # staying open (Esc cancels), and a double-click on the card opens its address through
    # the shared policy (log marker asserted in the Rust suite; saved board asserted on disk).
    # Canvas C6 colours + z-order (D338): select card a, open its colour popover from the
    # Canvas menu and pick preset 2; select card c, open its popover and apply a hex; then
    # send c to the back and bring a to the front. The saved copy is asserted in the Rust
    # suite (both colour specs on disk, id order c<b<a).
    "canvas-colours": [
        "wait:3=colours-board-open",
        "click:@canvas.board.empty=colours-empty-warmup",
        "wait:1=colours-board-settled",
        "click:@canvas.first_card=colours-select-a",
        "wait:1=colours-a-selected",
        "click:@menu.canvas=colours-menu-open",
        "wait:1=colours-add-menu-open",
        "click:@menurow.view.canvas_node_colour=colours-open-popover-a",
        "wait:1=colours-popover-a",
        "click:@canvas.node_colour_2_a=colours-preset-2",
        "wait:1=colours-preset-applied",
        "click:@canvas.node_done_a=colours-done-a",
        "wait:1=colours-popover-closed-a",
        "click:@canvas.colours_c_card=colours-select-c",
        "wait:1=colours-c-selected",
        "click:@menu.canvas=colours-menu-open-2",
        "click:@menurow.view.canvas_node_colour=colours-open-popover-c",
        "wait:1=colours-popover-c",
        "click:@canvas.node_hex_box_c=colours-hex-box-c",
        "key:ctrl+a=colours-hex-select-all",
        "type:#12ab34=colours-hex-typed",
        "click:@canvas.node_hex_apply_c=colours-hex-applied",
        "wait:1=colours-hex-set",
        "click:@canvas.node_done_c=colours-done-c",
        "click:@menu.canvas=colours-menu-open-3",
        "click:@menurow.view.canvas_send_to_back=colours-send-c-back",
        "wait:1=colours-c-at-back",
        "click:@canvas.first_card=colours-reselect-a",
        "click:@menu.canvas=colours-menu-open-4",
        "click:@menurow.view.canvas_bring_to_front=colours-bring-a-front",
        "wait:1=colours-a-at-front",
        "key:ctrl+s=colours-saved",
        "waitlog:canvas   saved Board.canvas|20=colours-saved-on-disk",
    ],
    # Canvas C6 export (D339): View > Canvas > Export PNG writes the visible board beside
    # the board file; the harness copies Board.png out for the Rust suite, and the saved
    # board must stay byte-identical to the seed (export is not a document change).
    "canvas-export": [
        "wait:2=export-board-open",
        "click:@canvas.board.empty=export-empty-warmup",
        "wait:1=export-board-settled",
        "click:@menu.canvas=export-menu-open",
        "wait:1=export-add-menu-open",
        "click:@menurow.view.canvas_export_png=export-png",
        "waitlog:canvas   exported|20=export-exported",
        "wait:1=export-done",
    ],
    # Canvas C6 broken cards (D340): card b points at Gone.md, which is not in the vault;
    # its double-click opens the Locate picker instead of opening anything, and choosing
    # Welcome.md rewrites the card (subpath preserved — asserted in the Rust suite).
    "canvas-locate": [
        "wait:3=locate-board-open",
        "doubleclick:@canvas.wheel_filecard=locate-open-picker",
        "wait:1=locate-picker",
        "type:Welcome=locate-filter",
        "wait:1=locate-filtered",
        "key:Return=locate-chosen",
        "waitlog:canvas   card located|20=locate-located",
        "wait:1=locate-done",
        "key:ctrl+s=locate-saved",
        "waitlog:canvas   saved Board.canvas|20=locate-saved-on-disk",
    ],
    "canvas-link": [
        "wait:3=link-board-open",
        "click:@menu.canvas=link-menu-open",
        "wait:1=link-add-menu-open",
        "click:@menurow.view.canvas_link_card=link-open-prompt",
        "wait:1=link-prompt-open",
        "type:https://example.com=link-typed",
        "key:Return=link-added",
        "wait:1=link-card-drawn",
        "click:@menu.canvas=link-menu-open-2",
        "click:@menurow.view.canvas_link_card=link-open-prompt-2",
        "wait:1=link-prompt-2-open",
        "type:javascript:alert(1)=link-typed-bad",
        "key:Return=link-refused",
        "wait:1=link-refused-shot",
        "key:Escape=link-cancelled",
        "doubleclick:@canvas.link_card_centre=link-opened",
        "waitlog:opened externally example.com|20=link-open-log",
        "key:ctrl+s=link-saved",
        "waitlog:canvas   saved Board.canvas|20=link-saved-on-disk",
    ],
    # Canvas C6 groups 1b (D335): three seeded groups carry backgrounds (cover / ratio /
    # repeat of bg-photo.png and a generated tile sheet); select the cover group, clear its
    # background from the Canvas menu, then set it again through the picker. The saved copy
    # is asserted in the Rust suite.
    "canvas-group-bg": [
        "wait:3=bg-board-open",
        "click:@canvas.bg_cover_point=bg-select-cover",
        "wait:1=bg-cover-selected",
        "click:@menu.canvas=bg-menu-open",
        "wait:1=bg-add-menu-open",
        "click:@menurow.view.canvas_group_background_clear=bg-clear-group",
        "wait:1=bg-cleared",
        "click:@canvas.bg_cover_point=bg-reselect-cover",
        "click:@menu.canvas=bg-menu-open-2",
        "click:@menurow.view.canvas_group_background=bg-set-open",
        "wait:2=bg-picker-open",
        "type:bg-photo=bg-picker-filter",
        "wait:1=bg-picker-filtered",
        "key:Return=bg-picker-chosen",
        "wait:2=bg-set-done",
        # D344 style editing: the re-set group is still selected at cover. Cover again logs
        # unchanged, then ratio, repeat, and cover once more so the saved-board asserts
        # (g1 at cover) stand exactly as D335 left them.
        "click:@menu.canvas=bg-style-menu-open",
        "click:@menurow.view.canvas_group_background_cover=bg-style-cover-unchanged",
        "wait:1=bg-style-cover-shown",
        "click:@menu.canvas=bg-style-menu-open-2",
        "click:@menurow.view.canvas_group_background_ratio=bg-style-ratio",
        "wait:1=bg-style-ratio-shown",
        "click:@menu.canvas=bg-style-menu-open-3",
        "click:@menurow.view.canvas_group_background_repeat=bg-style-repeat",
        "wait:1=bg-style-repeat-shown",
        "click:@menu.canvas=bg-style-menu-open-4",
        "click:@menurow.view.canvas_group_background_cover=bg-style-cover-again",
        "wait:1=bg-style-cover-again-shown",
        "key:ctrl+s=bg-saved",
        "waitlog:canvas   saved Board.canvas|20=bg-saved-on-disk",
    ],
    # Canvas C6 groups 1a (D334): View > Canvas > Add group creates a centred group on the
    # seeded board; a double-click opens its label editor (type, then click empty board to
    # commit); Connect from card a to the group draws the edge. The saved copy is asserted in
    # the Rust suite (group label + edge endpoint on disk).
    "canvas-groups": [
        "wait:2=grp-board-open",
        "click:@menu.canvas=grp-menu-open",
        "wait:1=grp-add-menu-open",
        "click:@menurow.view.canvas_add_group=grp-add-group",
        "wait:1=grp-group-created",
        "doubleclick:@canvas.group_centre=grp-label-open",
        "wait:1=grp-label-editor",
        "key:ctrl+a=grp-label-select-all",
        "type:Research area=grp-label-typed",
        "click:@canvas.board.empty=grp-label-commit",
        "wait:1=grp-label-committed",
        "click:@canvas.first_card=grp-select-a",
        "click:@canvas.link.start=grp-link-start",
        "click:@canvas.group_centre=grp-link-target",
        "click:@canvas.link.finish=grp-link-finish",
        "wait:1=grp-edge-to-group",
        "key:ctrl+s=grp-saved",
        "waitlog:canvas   saved Board.canvas|20=grp-saved-on-disk",
    ],
    # Canvas C5a (D332) + C5b (D333): a note embedding a board draws the fitted live miniature;
    # caret on the embed line restores the raw text (engine rule), and a missing board shows its
    # placeholder under it. The seeded Embed.md carries both lines; no clicks, keys only.
    "canvas-embed": [
        "waitlog:group-background ready attachments/bg-photo.png|20=embed-group-bg-ready",
        "wait:1=embed-open",
        "key:Down=embed-caret-down-1",
        "key:Down=embed-caret-on-embed",
        "wait:1=embed-raw-on-caret",
        "key:Up=embed-caret-up-1",
        "key:Up=embed-caret-up-2",
        "wait:1=embed-miniature-again",
        # C5b (D333): double-click the miniature's file card opens Welcome.md in its own tab
        # (logs asserted in the Rust suite); back to the note tab, then ctrl+wheel zoom and a
        # drag pan inside the rectangle — the note must not scroll or edit under any of it.
        "doubleclick:@canvas.embed_file_card=embed-open-welcome",
        "wait:1=embed-welcome-opened",
        "click:@canvas.embed_tree_row=embed-back-to-note",
        # D337: a double-click on the miniature's link card opens its address (host-only log).
        "doubleclick:@canvas.embed_link_card=embed-open-link",
        "waitlog:opened externally example.com|20=embed-link-open-log",
        "wait:1=embed-link-opened",
        "wheelctrl:@canvas.embed_centre,3=embed-zoomed",
        "wait:1=embed-zoom-shown",
        "drag:@canvas.embed_pan_from>@canvas.embed_pan_to=embed-panned",
        "wait:1=embed-pan-shown",
    ],
    # Pan/zoom slice 2 (D3/D4/D10): gestures move the camera only — the board document must
    # reach disk byte-for-byte the seed (the Rust suite asserts node rects). The plain wheel
    # over faced card a and over the open editor panel must not zoom (no `canvas   zoom`
    # before the clean-save split marker); space-drag and middle-drag pan log one
    # `canvas   panned` each; ctrl+wheel over the faceless file card b and `ctrl+equal`
    # log `canvas   zoom ...%`. The board is clean throughout, so both ctrl+s steps log
    # nothing-to-save and the saved copy is the seeded file. Anchors proven by the first run (see above).
    "canvas-wheel": [
        "wait:2=canvas-wheel-open",
        "wheel:@canvas.first_card,2=face-wheel",
        "doubleclick:@canvas.first_card=card-editor-open",
        "wheel:@canvas.panel_wheel,2=panel-wheel",
        "click:@canvas.card_close=card-closed",
        "key:ctrl+s=card-saved-clean",
        "keydown:space=space-held",
        "drag:@canvas.pan_from>@canvas.pan_to=space-pan",
        "keyup:space=space-released",
        "wheelctrl:@canvas.wheel_filecard,3=wheel-zoom",
        "key:ctrl+equal=keyboard-zoom",
        "drag2:@canvas.wheelpan_from>@canvas.wheelpan_to=middle-pan",
        "wheel:@canvas.wheel_empty,2=wheel-pan",
        "key:ctrl+s=canvas-saved-clean",
    ],
    # Pan/zoom slice 3: at 125 % zoom, a text card's move and SE-handle resize, a file card's
    # move and resize (D6 generalisation), and a group drag carrying the centres inside it —
    # all read back from disk by the Rust suite as board pixels. The resize runs BEFORE the
    # (200,125) card drag, not after as first sketched: dragged first, card a's SE corner
    # (board (440,270)) would sit under card c (220,240,220x90, painted later), and its handle
    # press would land on c. Anchors are fixed D247 anchors (see ANCHORS).
    "canvas-viewport": [
        "wait:2=viewport-board-open",
        "key:ctrl+equal=viewport-zoomed",
        "click:@canvas.zoomed_card_a=card-selected",
        "drag:@canvas.card_a_handle>@canvas.card_a_handle~100,50=card-resized",
        "drag:@canvas.card_a_centre_big>@canvas.card_a_centre_big~200,125=card-dragged",
        "drag:@canvas.file_b_centre>@canvas.file_b_centre~25,0=file-dragged",
        "drag:@canvas.file_b_handle>@canvas.file_b_handle~50,25=file-resized",
        "drag:@canvas.group_body>@canvas.group_body~125,50=group-dragged",
        "key:ctrl+s=viewport-saved",
        "waitlog:canvas   saved Board.canvas|20=viewport-saved-on-disk",
    ],
    # Interactive rendered faces: a board whose markdown card's links and task checkbox act
    # from the face itself (no editor opens), a tall card scrolling inside its border, and a
    # fenced rg-chart card. The seed is written here like canvas-file's; the Rust suite asserts
    # the checkbox flip reached disk, the typed `zzz` went nowhere, and the tall/block card
    # texts are byte-identical. Anchors measured from the first run (see ANCHORS).
    "canvas-face": [
        "wait:2=face-board-open",
        "click:@canvas.face.text=face-pressed",
        "type:zzz=face-typed",
        "wheel:@canvas.face.tall,3=face-tall-scrolled",
        "click:@canvas.face.checkbox=face-checkbox",
        "click:@canvas.face.web=face-web",
        "waitlog:opened externally example.com|20=face-web-opened",
        "click:@canvas.face.wiki=face-wiki",
        "wait:1=face-wiki-opened",
        "click:@tree.face=face-board-reopened",
        "wait:1=face-board-back",
        "key:ctrl+s=face-saved",
        "waitlog:canvas   saved FaceProof.canvas|20=face-saved-on-disk",
    ],
    # Canvas sub-1.0 fitted rendering measurement (D345, spike §4): a ~4000x2000 board fits
    # far below 100% in the full tab, and below that again as a |480 embed. Measurement only:
    # the waits key on the opened/face log lines, the captures are eyeballed by the integrator,
    # and no pixel or disk assert is made.
    "canvas-fitted": [
        "waitlog:canvas   opened the board Board.canvas|30=fitted-board-open",
        "waitlog:canvas   card face updated t29|30=fitted-faces-ready",
        "wait:1=fitted-tab-shown",
        "click:@canvas.fitted_embed_row=fitted-embed-open",
        "wait:2=fitted-embed-shown",
    ],
    # Canvas C3 edges: connect a->b (derived sides on disk), select the new edge at its
    # midpoint, double-click it open, type its label, set preset 2 then a hex colour, toggle
    # both ends, Done commits the label; then select the seeded e1 at its midpoint and take
    # it out with the Delete key. The saved copy is asserted in the Rust suite (the surviving
    # edge's label/colour/sides/ends, e1's absence, the unknown node and its edge preserved).
    # Anchors are fixed D247 anchors (see ANCHORS).
    "canvas-edges": [
        "wait:2=edges-board-open",
        # The fit refits once the pane's settled size lands (D304 transient client), which
        # shifts the board ~52 px; idle waits alone do not settle it (measured 2026-12-11:
        # the transient geometry survives 5 s of waits and flips during the first pointer
        # step), so a harmless empty-board click settles the fit before any anchor click.
        "click:@canvas.board.empty=edges-empty-warmup",
        "wait:1=edges-board-settled",
        "click:@canvas.first_card=link-source-selected",
        "click:@canvas.link.start=link-start",
        "click:@canvas.wheel_filecard=link-target-selected",
        "click:@canvas.link.finish=link-finish",
        "wait:1=edge-created",
        "click:@canvas.edge_new_mid=edge-selected",
        # Space the select click and the double-click past GPUI's double-click window:
        # closer together, the popover opens on the double-click's first press and its
        # second press lands inside the fresh popover (measured 2026-12-11: focus ends
        # up in the hex box, so the label typing goes there).
        "wait:1=edge-selected-settled",
        "doubleclick:@canvas.edge_new_mid=edge-popover-open",
        "wait:1=popover-open",
        "key:ctrl+a=label-select-all",
        "type:Via edge=label-typed",
        "click:@canvas.edge_colour_2=colour-preset",
        "click:@canvas.edge_hex_box=hex-box-clicked",
        "type:#12ab34=hex-typed",
        "click:@canvas.edge_hex_apply=hex-applied",
        "click:@canvas.edge_to_end=to-end-toggled",
        "click:@canvas.edge_from_end=from-end-toggled",
        "click:@canvas.edge_done=edge-done",
        "click:@canvas.edge_e1_mid=edge-e1-selected",
        "key:Delete=edge-deleted",
        "key:ctrl+s=edges-saved",
        "waitlog:canvas   saved Board.canvas|20=edges-saved-on-disk",
    ],
    # Frontmatter index view (item 13): a read-only table of every note with its frontmatter properties.
    "frontmatter-index": [
        "key:ctrl+alt+shift+b=frontmatter-index-view",
        "wait:2=frontmatter-index-open",
        # D260: the table sorts by a column header; a second click reverses it.
        "click:@frontmatter_index.sort.note=sort-note",
        "wait:1=sorted",
        "click:@frontmatter_index.sort.note=sort-note-again",
        "wait:1=sorted-again",
    ],
    # Daily and weekly notes (item 15): both open a real, dated note.
    "weekly": [
        "key:ctrl+alt+shift+d=weekly-note",
        "wait:2=weekly-open",
    ],
    "daily": [
        "key:ctrl+alt+d=daily-note",
        "wait:2=daily-open",
    ],
    # D151: monthly notes, the third dated-note kind.
    "monthly": [
        "key:ctrl+alt+shift+m=monthly-note",
        "wait:2=monthly-open",
    ],
    # D149: cycle live preview -> plain source -> read-only.
    "reading-mode": [
        "key:ctrl+alt+m=source-mode",
        "waitlog:mode     Source|10=source-shown",
        "key:ctrl+alt+m=reading-mode",
        "waitlog:mode     Reading|10=reading-shown",
    ],
    # Mermaid fence drawn as a vector card in the editor (item 20).
    "diagram": [
        "wait:2=diagram-card",
    ],
    # D163/D165: a compact note with the Excalidraw and draw.io fences, so both cards fit in one
    # screenshot without relying on scroll (neither keys nor the wheel reach GPUI under Xwayland here).
    "diagram-lower": [
        "wait:2=diagram-lower",
    ],
    # D164: the native Mermaid editor tab, its visual edits and its source sync. Coordinates were
    # taken from a 1920x1080 capture: the tab bar is at y=128 and the diagram toolbar at y=168.
    "mermaid-editor": [
        "key:ctrl+alt+shift+v=mermaid-open",
        "wait:2=mermaid-canvas",
        "click:@diagram.mermaid.add_node=mermaid-add-node",
        "wait:1=mermaid-node-added",
        "click:@diagram.mermaid.source.edit=mermaid-edit-source",
        "wait:1=mermaid-source-box",
        "click:@diagram.mermaid.source.apply=mermaid-apply-source",
        "wait:1=mermaid-source-applied",
    ],
    # GUI audit: the remaining Mermaid editor controls. Node selection uses the captured positions of
    # Start (337,239) and End (337,328); delete needs a selected node, so it comes after selection.
    "mermaid-controls": [
        "key:ctrl+alt+shift+v=mermaid-open",
        "wait:2=mermaid-canvas",
        "click:@diagram.mermaid.select_start=select-start",
        "wait:1=start-selected",
        "click:@diagram.mermaid.add_edge=add-edge",
        "wait:1=connect-armed",
        "click:@diagram.mermaid.select_end=add-edge-target",
        "wait:1=edge-added",
        "click:@diagram.mermaid.delete_node=delete-node",
        "wait:1=node-deleted",
        "click:@diagram.mermaid.direction=direction",
        "wait:1=direction-set",
        "click:@diagram.mermaid.properties=properties",
        "wait:1=properties-open",
    ],
    # Drag from a node's connection socket onto another node to add that real edge, then click the
    # socket to spawn a connected, selected new node.
    "mermaid-socket": [
        "key:ctrl+alt+shift+v=mermaid-open",
        "wait:2=mermaid-canvas",
        "drag:@diagram.mermaid.socket_start>@diagram.mermaid.select_end=socket-connect",
        "wait:1=socket-edge-added",
        "click:@diagram.mermaid.socket_start=socket-spawn-click",
        "wait:1=socket-node-spawned",
    ],
    # A standalone `.mermaid` file opened from the vault opens as the file itself: the tab strip
    # and pane title carry its own name and the pane shows its vault path above the canvas.
    "mermaid-file": [
        "click:@menu.mermaid=mermaid-file-menu",
        "click:@menurow.view.mermaid_open=mermaid-file-open",
        "wait:1=mermaid-file-picker",
        "type:Sample=mermaid-file-filter",
        "key:Return=mermaid-file-chosen",
        "waitlog:opened the Mermaid editor for notes/Sample.mermaid|10=mermaid-file-opened",
    ],
    # D161/D165: the standalone Excalidraw view.
    "excalidraw": [
        "key:ctrl+alt+shift+e=excalidraw-open",
        "wait:2=excalidraw-canvas",
        "click:@diagram.excalidraw.export.svg=excalidraw-export-svg",
        "wait:1=excalidraw-exported",
    ],
    # D161: drive the real editor's rectangle tool, save its scene and export a PNG.
    "excalidraw-draw": [
        "key:ctrl+alt+shift+e=excalidraw-open",
        "wait:2=excalidraw-canvas",
        "click:@diagram.excalidraw.rectangle_tool=rectangle-tool",
        "drag:@diagram.excalidraw.draw.rectangle.from>@diagram.excalidraw.draw.rectangle.to=drew-rectangle",
        "wait:1=shape-drawn",
        "click:@diagram.excalidraw.save_scene=save-scene",
        "wait:1=scene-saved",
        "click:@diagram.excalidraw.open_scene=open-saved-scene",
        "wait:1=saved-scene-opened",
        "click:@diagram.excalidraw.export.png=export-png",
        "wait:1=exported",
    ],
    # D163: the standalone draw.io view.
    "drawio": [
        "key:ctrl+alt+shift+x=drawio-open",
        "wait:2=drawio-canvas",
        "click:@diagram.drawio.export.png=drawio-export-png",
        "wait:1=drawio-exported",
    ],
    # Native draw.io editing: open the vault's Flow.drawio fixture, select, add a shape and an
    # edge, undo, export, save back to the same file, close and reopen it, then add a page.
    "drawio-edit": [
        "click:@menu.drawio=drawio-edit-menu",
        "click:@menurow.view.drawio_pick=drawio-edit-picker",
        "wait:1=drawio-edit-picker-open",
        "click:@ovl.insert.row=drawio-edit-pick",
        "wait:2=drawio-edit-board",
        "click:@drawio.canvas.shape=drawio-edit-select",
        "wait:1=drawio-edit-selected",
        "click:@drawio.toolbar.add_shape=drawio-edit-add-shape",
        "wait:1=drawio-edit-added",
        "click:@drawio.toolbar.add_edge=drawio-edit-add-edge",
        "wait:1=drawio-edit-edge",
        "click:@drawio.toolbar.undo=drawio-edit-undo",
        "wait:1=drawio-edit-undone",
        "click:@drawio.toolbar.export_png=drawio-edit-export",
        "wait:1=drawio-edit-exported",
        "click:@drawio.toolbar.save=drawio-edit-save",
        "wait:1=drawio-edit-saved",
        "holds:Flow.drawio|<mxfile=drawio-edit-file",
        "key:ctrl+w=drawio-edit-close",
        "wait:1=drawio-edit-closed",
        "click:@menu.drawio=drawio-edit-menu-2",
        "click:@menurow.view.drawio_pick=drawio-edit-picker-2",
        "wait:1=drawio-edit-picker-open-2",
        "click:@ovl.insert.row=drawio-edit-pick-2",
        "wait:2=drawio-edit-reopened",
        "click:@drawio.page.add=drawio-edit-page-add",
        "wait:1=drawio-edit-final",
    ],
    # Bases: open the embed note, click the Base embed header to open the Board.base tab, then the
    # Base controls (view tabs, table cell, cards/list/kanban rows, routed undo/redo) are clicked.
    "base-edit": [
        "wait:2=base-embed",
        "click:@base.embed.header=base-open",
        "wait:2=base-board",
        "click:@base.status.cell=base-cell",
        "wait:1=base-cell-selected",
        "click:@base.edit_cell=base-edit-cell-click",
        "waitlog:cell edit started|5=base-edit-started",
        "key:ctrl+a=base-edit-all",
        "type:draft=base-edit-typed",
        "key:Return=base-edit-submit",
        "waitlog:edited note.status on Base One.md|10=base-edited",
        "click:@base.undo=base-undo",
        "waitlog:property undo applied|10=base-undone",
        "click:@base.redo=base-redo",
        "waitlog:property redo applied|10=base-redone",
        "click:@base.view.cards=base-cards-tab",
        "waitlog:switched view 1|5=base-cards",
        "click:@base.card=base-card",
        "waitlog:clicked card Base One.md|5=base-card-clicked",
        "waitlog:open     Base One.md|5=base-card-note",
        "key:ctrl+p=base-switcher",
        "type:Board.base=base-switcher-typed",
        "key:Return=base-switcher-open",
        "waitlog:opened Board.base|5=base-reopened",
        "click:@base.view.list=base-list-tab",
        "waitlog:switched view 2|5=base-list",
        "click:@base.list.item=base-list-item",
        "waitlog:clicked list item Base One.md|5=base-list-item-clicked",
        "key:ctrl+p=base-switcher-2",
        "type:Board.base=base-switcher-typed-2",
        "key:Return=base-switcher-open-2",
        "waitlog:opened Board.base|5=base-reopened-2",
        "click:@base.view.kanban=base-kanban-tab",
        "waitlog:switched view 3|5=base-kanban",
        "click:@base.kanban.card=base-kanban-card",
        "waitlog:clicked kanban card Base Two.md|5=base-kanban-card-clicked",
        "click:@tree.base_embed=base-edit-embed-note",
        "waitlog:click    file Base Embed.md|5=base-edit-embed-note-open",
        "wait:1=base-edit-embed-note-shot",
        "click:@base.embed.row=base-embed-row",
        "waitlog:base-embed open Base One.md|5=base-embed-row-clicked",
        "waitlog:open     Base One.md|5=base-embed-row-opened",
        "wait:1=base-embed-row-open-shot",
    ],
    # Base row-2 toolbar controls on the seeded Tools.base workspace (table + kanban).
    "base-toolbar": [
        "wait:2=tools-board",
        "wait:1=tools-initial-shot",
        "click:@base.toolbar.save=tools-save",
        "waitlog:save requested|5=tools-save-requested",
        "click:@base.toolbar.mode=tools-mode-source",
        "waitlog:mode source|5=tools-mode-source-logged",
        "wait:1=tools-mode-source-shot",
        "click:@base.toolbar.mode=tools-mode-rendered",
        "waitlog:mode rendered|5=tools-mode-rendered-logged",
        "wait:1=tools-mode-rendered-shot",
        "click:@base.toolbar.search=tools-search-open",
        "waitlog:search opened|5=tools-search-opened",
        "wait:1=tools-search-open-shot",
        "click:@base.toolbar.search=tools-search-close",
        "waitlog:search closed|5=tools-search-closed",
        "wait:1=tools-search-closed-shot",
        "click:@base.tools.done_cell=tools-done-cell",
        "waitlog:selected cell 0,2|5=tools-done-cell-selected",
        "click:@base.toolbar.checkbox=tools-checkbox",
        "waitlog:edited note.done on Tool One.md|10=tools-checkbox-edited",
        "holds:Tool One.md|done: true=tools-checkbox-held",
        "click:@base.toolbar.copy=tools-copy",
        "waitlog:copied table to clipboard|5=tools-copied",
        "click:@base.toolbar.export=tools-export",
        "waitlog:exported |5=tools-exported",
        "wait:1=tools-export-shot",
        "click:@base.toolbar.view_type=tools-view-type",
        "waitlog:config edit: Edited view type|5=tools-view-type-set",
        "wait:1=tools-view-type-shot",
        "click:@base.toolbar.add_view=tools-add-view",
        "waitlog:config edit: Edited add view|5=tools-add-view-set",
        "wait:1=tools-add-view-shot",
        "click:@base.toolbar.row_height=tools-row-height",
        "wait:1=tools-row-height-shot",
        "holds:Tools.base|rowHeight=tools-row-height-held",
        "click:@base.toolbar.markers=tools-markers",
        "wait:1=tools-markers-shot",
        "holds:Tools.base|markers=tools-markers-held",
        "click:@base.toolbar.image_fit=tools-image-fit",
        "wait:1=tools-image-fit-shot",
        "holds:Tools.base|imageFit=tools-image-fit-held",
        "click:@base.toolbar.new_note=tools-new-note",
        "waitlog:created note |10=tools-new-note-created",
        "wait:1=tools-new-note-shot",
        "key:ctrl+p=tools-reopen-switcher",
        "type:Tools.base=tools-reopen-typed",
        "key:Return=tools-reopen-enter",
        "waitlog:surface cards|10=tools-reopened",
        "wait:1=tools-reopened-shot",
        "click:@base.toolbar.sort=tools-sort",
        "waitlog:config edit: Edited sort|5=tools-sort-set",
        "click:@base.toolbar.group=tools-group",
        "waitlog:config edit: Edited group|5=tools-group-set",
        "click:@base.toolbar.summary=tools-summary",
        "waitlog:config edit: Edited view summary|5=tools-summary-set",
        "wait:1=tools-summary-shot",
        "click:@base.tools.board_tab=tools-board-tab",
        "waitlog:switched view 1|5=tools-board-selected",
        "wait:1=tools-board-shot",
        "click:@base.tools.kanban_card=tools-kanban-card",
        "waitlog:clicked kanban card Tool One.md|5=tools-kanban-card-clicked",
        "click:@base.toolbar.kanban_next=tools-kanban-next",
        "waitlog:moved Tool One.md to |10=tools-kanban-moved",
        "wait:1=tools-kanban-moved-shot",
        "click:@base.toolbar.filter=tools-filter",
        "waitlog:config edit: Edited filter|5=tools-filter-set",
        "wait:1=tools-final-shot",
    ],
    # File -> New base and File -> Insert new base from a Welcome.md note.
    "base-create": [
        "wait:2=base-create-ready",
        "click:@menu.file=base-create-menu",
        "click:@menurow.file.base_create=file-new-base",
        "waitlog:created Untitled.base|10=base-created",
        "waitlog:opened Untitled.base|5=base-created-open",
        "wait:1=base-create-shot",
        "holds:Untitled.base|views:=base-create-held",
        # Bases -> Open asks the filtered picker for a base; Escape leaves the open base in place.
        "click:@menu.base=base-open-menu",
        "click:@menurow.base.open=base-open-row",
        "waitlog:overlay  opened Files(\"base\")|5=base-open-picker",
        "key:Escape=base-open-cancelled",
        # Bases -> Close closes the active base tab back to the note.
        "click:@menu.base=base-close-menu",
        "click:@menurow.base.close=base-close-row",
        "wait:1=base-create-welcome-shot",
        "click:@menu.file=base-create-menu-2",
        "click:@menurow.file.base_insert=file-insert-base",
        "waitlog:inserted Untitled 2.base at the caret|10=base-inserted",
        "wait:1=base-insert-shot",
        "key:ctrl+s=base-insert-save",
        "waitlog:saved Welcome.md|10=base-insert-saved",
        "holds:Welcome.md|\\![[Untitled 2.base]]=base-insert-held",
    ],
    # draw.io inspector/layers/waypoint controls on a seeded drawing with two vertices and an edge.
    "drawio-inspector": [
        "wait:2=drawio-inspector",
        "click:@drawio.inspect.box=drawio-inspect-select",
        "waitlog:selected 2|5=drawio-inspect-selected",
        "click:@drawio.inspect.geom_x=drawio-inspect-geom-x",
        "waitlog:opened the geometry editor x|5=drawio-inspect-geom-x-open",
        "key:Escape=drawio-inspect-geom-x-cancel",
        "click:@drawio.inspect.geom_y=drawio-inspect-geom-y",
        "waitlog:opened the geometry editor y|5=drawio-inspect-geom-y-open",
        "key:Escape=drawio-inspect-geom-y-cancel",
        "click:@drawio.inspect.geom_width=drawio-inspect-geom-width",
        "waitlog:opened the geometry editor width|5=drawio-inspect-geom-width-open",
        "key:Escape=drawio-inspect-geom-width-cancel",
        "click:@drawio.inspect.geom_height=drawio-inspect-geom-height",
        "waitlog:opened the geometry editor height|5=drawio-inspect-geom-height-open",
        "key:Escape=drawio-inspect-geom-height-cancel",
        "click:@drawio.inspect.prop_fill=drawio-inspect-prop-fill",
        "waitlog:opened the property editor fillColor|5=drawio-inspect-prop-fill-open",
        "key:Escape=drawio-inspect-prop-fill-cancel",
        "click:@drawio.inspect.prop_stroke=drawio-inspect-prop-stroke",
        "waitlog:opened the property editor strokeColor|5=drawio-inspect-prop-stroke-open",
        "key:Escape=drawio-inspect-prop-stroke-cancel",
        "click:@drawio.inspect.prop_stroke_width=drawio-inspect-prop-stroke-width",
        "waitlog:opened the property editor strokeWidth|5=drawio-inspect-prop-stroke-width-open",
        "key:Escape=drawio-inspect-prop-stroke-width-cancel",
        "click:@drawio.inspect.prop_opacity=drawio-inspect-prop-opacity",
        "waitlog:opened the property editor opacity|5=drawio-inspect-prop-opacity-open",
        "key:Escape=drawio-inspect-prop-opacity-cancel",
        "click:@drawio.inspect.prop_rotation=drawio-inspect-prop-rotation",
        "waitlog:opened the property editor rotation|5=drawio-inspect-prop-rotation-open",
        "key:Escape=drawio-inspect-prop-rotation-cancel",
        "click:@drawio.inspect.prop_font_size=drawio-inspect-prop-font-size",
        "waitlog:opened the property editor fontSize|5=drawio-inspect-prop-font-size-open",
        "key:Escape=drawio-inspect-prop-font-size-cancel",
        "click:@drawio.inspect.prop_font_color=drawio-inspect-prop-font-color",
        "waitlog:opened the property editor fontColor|5=drawio-inspect-prop-font-color-open",
        "key:Escape=drawio-inspect-prop-font-color-cancel",
        "click:@drawio.inspect.label=drawio-inspect-label",
        "waitlog:editing label 2|5=drawio-inspect-label-open",
        "key:Escape=drawio-inspect-label-cancel",
        "click:@drawio.inspect.rounded=drawio-inspect-rounded",
        "waitlog:set style rounded|5=drawio-inspect-rounded-set",
        "click:@drawio.toolbar.group=drawio-inspect-group",
        "waitlog:grouped |5=drawio-inspect-grouped",
        "click:@drawio.toolbar.undo=drawio-inspect-undo-group",
        "waitlog:undo applied|5=drawio-inspect-undo-group-applied",
        "click:@drawio.toolbar.redo=drawio-inspect-redo-group",
        "waitlog:redo applied|5=drawio-inspect-redo-group-applied",
        "click:@drawio.toolbar.undo=drawio-inspect-undo-group-2",
        "waitlog:undo applied|5=drawio-inspect-undo-group-applied-2",
        "click:@drawio.inspect.group.empty=drawio-inspect-select-group",
        "waitlog:selected 8|5=drawio-inspect-group-selected",
        "click:@drawio.toolbar.ungroup=drawio-inspect-ungroup",
        "waitlog:ungrouped 8|5=drawio-inspect-ungrouped",
        "click:@drawio.inspect.box=drawio-inspect-select-again",
        "waitlog:selected 2|5=drawio-inspect-selected-again",
        "click:@drawio.toolbar.front=drawio-inspect-front",
        "waitlog:changed z-order|5=drawio-inspect-fronted",
        "click:@drawio.toolbar.back=drawio-inspect-back",
        "waitlog:changed z-order|5=drawio-inspect-backed",
        "click:@drawio.toolbar.style=drawio-inspect-style",
        "waitlog:opened the style editor|5=drawio-inspect-style-open",
        "key:Escape=drawio-inspect-style-cancel",
        "click:@drawio.inspect.edge.selected=drawio-inspect-edge",
        "waitlog:selected 4|5=drawio-inspect-edge-selected",
        "click:@drawio.inspect.prop_edge_style=drawio-inspect-prop-edge-style",
        "waitlog:opened the property editor edgeStyle|5=drawio-inspect-prop-edge-style-open",
        "key:Escape=drawio-inspect-prop-edge-style-cancel",
        "click:@drawio.inspect.prop_start_arrow=drawio-inspect-prop-start-arrow",
        "waitlog:opened the property editor startArrow|5=drawio-inspect-prop-start-arrow-open",
        "key:Escape=drawio-inspect-prop-start-arrow-cancel",
        "click:@drawio.inspect.prop_end_arrow=drawio-inspect-prop-end-arrow",
        "waitlog:opened the property editor endArrow|5=drawio-inspect-prop-end-arrow-open",
        "key:Escape=drawio-inspect-prop-end-arrow-cancel",
        "click:@drawio.inspect.prop_exit_x=drawio-inspect-prop-exit-x",
        "waitlog:opened the property editor exitX|5=drawio-inspect-prop-exit-x-open",
        "key:Escape=drawio-inspect-prop-exit-x-cancel",
        "click:@drawio.inspect.prop_exit_y=drawio-inspect-prop-exit-y",
        "waitlog:opened the property editor exitY|5=drawio-inspect-prop-exit-y-open",
        "key:Escape=drawio-inspect-prop-exit-y-cancel",
        "click:@drawio.inspect.prop_entry_x=drawio-inspect-prop-entry-x",
        "waitlog:opened the property editor entryX|5=drawio-inspect-prop-entry-x-open",
        "key:Escape=drawio-inspect-prop-entry-x-cancel",
        "click:@drawio.inspect.prop_entry_y=drawio-inspect-prop-entry-y",
        "waitlog:opened the property editor entryY|5=drawio-inspect-prop-entry-y-open",
        "key:Escape=drawio-inspect-prop-entry-y-cancel",
        "click:@drawio.inspect.waypoint_add=drawio-inspect-waypoint-add",
        "waitlog:added waypoint|5=drawio-inspect-waypoint-added",
        "click:@drawio.inspect.waypoint_delete=drawio-inspect-waypoint-delete",
        "waitlog:deleted waypoint|5=drawio-inspect-waypoint-deleted",
        "click:@drawio.inspect.waypoint_clear=drawio-inspect-waypoint-clear",
        "waitlog:cleared waypoints|5=drawio-inspect-waypoints-cleared",
        "click:@drawio.inspect.disconnect_source=drawio-inspect-disconnect-source",
        "waitlog:disconnected source of edge|5=drawio-inspect-source-disconnected",
        "click:@drawio.inspect.disconnect_target=drawio-inspect-disconnect-target",
        "waitlog:disconnected target of edge|5=drawio-inspect-target-disconnected",
        "click:@drawio.inspect.dashed=drawio-inspect-dashed",
        "waitlog:set style dashed|5=drawio-inspect-dashed-set",
        "click:@drawio.shapes.toggle=drawio-inspect-palette-open",
        "waitlog:opened the shape palette|5=drawio-inspect-palette-opened",
        "click:@drawio.palette.rectangle=drawio-inspect-palette-rectangle",
        "waitlog:added shape |5=drawio-inspect-palette-added",
        "click:@drawio.toolbar.delete=drawio-inspect-delete",
        "waitlog:deleted 1 cell|5=drawio-inspect-deleted",
        "click:@drawio.layer.tab0=drawio-inspect-layer-tab",
        "waitlog:selected layer 1|5=drawio-inspect-layer-tab-selected",
        "click:@drawio.layer.rename=drawio-inspect-layer-rename",
        "waitlog:opened the layer name editor|5=drawio-inspect-layer-rename-open",
        "key:Escape=drawio-inspect-layer-rename-cancel",
        "click:@drawio.layer.toggle=drawio-inspect-layer-hide",
        "waitlog:hid layer|5=drawio-inspect-layer-hidden",
        "click:@drawio.layer.toggle=drawio-inspect-layer-show",
        "waitlog:showed layer|5=drawio-inspect-layer-shown",
        "click:@drawio.layer.add=drawio-inspect-layer-add",
        "waitlog:added layer |5=drawio-inspect-layer-added",
        "click:@drawio.inspect.box=drawio-inspect-select-layer-box",
        "waitlog:selected 2|5=drawio-inspect-layer-box-selected",
        "click:@drawio.layer.move_added=drawio-inspect-layer-move",
        "waitlog:moved cells to another layer|5=drawio-inspect-layer-moved",
        "click:@drawio.layer.delete_added=drawio-inspect-layer-delete",
        "waitlog:deleted layer |5=drawio-inspect-layer-deleted",
        "click:@drawio.toolbar.export_svg=drawio-inspect-export-svg",
        "waitlog:diagram  exported |5=drawio-inspect-exported-svg",
        "click:@drawio.page.rename=drawio-inspect-page-rename",
        "waitlog:opened the page name editor|5=drawio-inspect-page-rename-open",
        "key:ctrl+a=drawio-inspect-page-rename-all",
        "type:Overview=drawio-inspect-page-rename-typed",
        "key:Return=drawio-inspect-page-rename-submit",
        "waitlog:renamed page|5=drawio-inspect-page-renamed",
        "click:@drawio.page.tab0=drawio-inspect-page-tab",
        "waitlog:page selected 0|5=drawio-inspect-page-tab-selected",
        "click:@drawio.page.delete=drawio-inspect-page-delete",
        "waitlog:page delete requested|5=drawio-inspect-page-delete-requested",
        "key:Escape=drawio-inspect-page-delete-cancel",
        "click:@drawio.toolbar.zoom_out=drawio-inspect-zoom-out",
        "waitlog:zoom |5=drawio-inspect-zoomed-out",
        "click:@drawio.toolbar.zoom_in=drawio-inspect-zoom-in",
        "waitlog:zoom |5=drawio-inspect-zoomed-in",
        "click:@drawio.toolbar.zoom_fit=drawio-inspect-zoom-fit",
        "waitlog:fit |5=drawio-inspect-zoomed-fit",
        "click:@drawio.page.duplicate=drawio-inspect-page-duplicate",
        "waitlog:duplicated page as |5=drawio-inspect-page-duplicated",
    ],
    # Query rows and task checkboxes (item 26): open a note with rg-query blocks, capture the rows, then click.
    "query-open": [
        "wait:1=rows-rendered",
        "click:@editor.query.row=open-note-row",
        "wait:1=note-opened",
    ],
    "query-toggle": [
        "wait:1=rows-rendered",
        "click:@editor.query.task=toggle-task",
        "wait:1=task-toggled",
    ],
    # Split page (item 10): the View menu exposes split right/down, switch and close as discoverable controls.
    "split": [
        "click:@menu.view=view-menu",
        "wait:1=menu-open",
        # "Split right" is the second item in the View dropdown (y 106).
        "click:@menurow.view.split_right=split-right",
        "wait:1=two-panes",
        # Switch to the other pane, then use the same menu to close the split again.
        "key:ctrl+alt+backslash=switch-pane",
        "wait:1=switched",
        "click:@menu.view=view-menu-again",
        "wait:1=menu2-open",
        "click:@menurow.view.close_split=close-split",
        "wait:1=one-pane",
    ],
    # GUI audit: the four one-line overlays, opened by their real keys and dismissed with Escape.
    "overlays": [
        "key:ctrl+shift+f=search-open",
        "wait:1=search-shown",
        "key:Escape=search-closed",
        "click:@ovl.refocus=refocus-1",
        "key:ctrl+shift+p=palette-open",
        "wait:1=palette-shown",
        "key:Escape=palette-closed",
        "click:@ovl.refocus=refocus-2",
        "key:ctrl+p=switch-open",
        "wait:1=switch-shown",
        "key:Escape=switch-closed",
        "click:@ovl.refocus=refocus-3",
        "key:ctrl+alt+i=slash-open",
        "wait:1=slash-shown",
        "key:Escape=slash-closed",
    ],
    # GUI audit: the graph filter text boxes (the name box is at 275..475 x 197..223 when Filters is open).
    "graph-filter-typing": [
        "click:@menu.graph=graph-menu",
        "click:@menurow.graph=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.filter.tags=filters",
        "wait:1=filter-row",
        "click:@graph.filter.name=name-box",
        "type:Rich=filter-typed",
        "wait:1=filtered",
    ],
    # D277: the two side panes resize, collapse to a rail and come back at their stored width.
    "panes-resize": [
        "click:@panes.files.collapse=files-collapsed",
        "wait:1=files-collapsed-shot",
        "click:@panes.files.expand=files-expanded",
        "wait:1=files-expanded-shot",
        "drag:@panes.files.handle>@panes.files.handle.right=files-dragged",
        "wait:1=files-dragged-shot",
        "click:@panes.sidebar.collapse=sidebar-collapsed",
        "wait:1=sidebar-collapsed-shot",
        "click:@panes.sidebar.expand=sidebar-expanded",
        "wait:1=sidebar-expanded-shot",
        "drag:@panes.sidebar.handle>@panes.sidebar.handle.left=sidebar-dragged",
        "wait:1=sidebar-dragged-shot",
    ],
    # GUI audit: the draggable split divider.
    "divider-drag": [
        "click:@menu.view=view-menu",
        "click:@menurow.view.split_right=split-right",
        "wait:2=two-panes",
        "drag:@tab.split_divider.from>@tab.split_divider.to=divider-moved",
        "wait:1=moved",
    ],
    # GUI audit: the tab-strip buttons, the unfocused pane and the Close split button (all now logged).
    "tabs-panes": [
        "click:@menu.view=view-menu",
        "click:@menurow.view.split_right=split-right",
        "wait:2=two-panes",
        # D358: click the unfocused pane's own tab (its strip is the only tab strip that logs this).
        "click:@tab.other=other-pane-tab",
        "wait:1=other-pane-tab-focused",
        # Click inside the other pane's editor body: the strip's chart consumes pointer events.
        "click:@editor.other_pane=other-pane",
        "wait:1=switched",
        "click:@editor.own_pane=other-pane-back",
        "wait:1=switched-back",
        # The left strip is "tab x | + | Close split": 441 is "+", 464 is "Close split".
        "click:@tab.new=tab-new",
        "wait:1=new-tab",
        "click:@tab.close_split=close-split",
        "wait:1=split-closed",
    ],
    # The Properties panel (item 23): list frontmatter, edit one value with a targeted byte-range replacement.
    # D260: the sidebar's Properties tab edits a value in place; Enter replaces only that value.
    "properties": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "key:ctrl+alt+y=properties",
        "wait:1=settle",
        "doubleclick:@sidebar.property.value0=select-property",
        "wait:1=selected",
        "key:ctrl+a=select-value",
        "type:Renamed=typed-value",
        "key:Return=apply-property",
        "wait:1=applied",
        # D292 (F2): the sidebar edit must also be saved before the app is terminated;
        # without this the 2 s autosave never fires and the file on disk stays pristine.
        "key:ctrl+s=saved-property",
        "waitlog:saved Welcome.md|20=property-saved",
        "wait:1=property-saved-shot",
        # D360: a name the note has is refused and the box stays; then the new one is added and saved.
        "click:@sidebar.property.add=property-add",
        "type:title: again=property-twice",
        "key:Return=property-refused",
        "key:ctrl+a=property-retype",
        "type:status: draft=property-typed",
        "key:Return=property-added",
        "key:ctrl+s=property-added-saved",
        "wait:1=property-added-shot",
        "holds:Welcome.md|status: draft=property-on-disk",
    ],
    # The template picker (item 24): the orphaned templates module is now reachable and lists real templates.
    "templates": [
        "key:ctrl+alt+e=templates",
        "wait:1=settle",
        "click:@tpl.row=select-template",
        "wait:1=selected",
        # Insert the selected template at the caret of the note behind the picker.
        "click:@tpl.insert=insert-template",
        "wait:1=inserted",
        "key:ctrl+alt+e=templates-again",
        "wait:1=picker-again",
        "click:@tpl.row=select-template-again",
        # Let the title-row buttons redraw enabled before pressing one (they are disabled until a
        # template is chosen, D260).
        "wait:1=selected-again",
        "click:@tpl.new_note=note-created",
        "wait:1=created",
    ],
    # Navigation panels (items 21/22/25): backlinks, tags and tasks each open in their own tab.
    "panels": [
        "key:ctrl+alt+k=backlinks",
        "wait:1=backlinks-settled",
        "key:ctrl+alt+l=tags",
        "wait:1=tags-settled",
        "key:ctrl+alt+j=tasks",
        "wait:1=tasks-settled",
    ],
    # Calendar and Todo views: open from the View menu and shortcut, navigate months, filter, toggle
    # appointments/tasks, switch scopes, toggle task checkboxes and open rows.
    "calendar-todo": [
        "click:@menu.view=calendar-menu",
        "click:@menurow.view.calendar=view-calendar",
        "waitlog:opened a Calendar tab|10=calendar-open",
        "wait:1=calendar-shot",
        "click:@calendar.next=calendar-next",
        "waitlog:next month|5=calendar-next-month",
        "click:@calendar.prev=calendar-prev",
        "waitlog:prev month|5=calendar-prev-month",
        "click:@calendar.today=calendar-today",
        "waitlog:calendar today|5=calendar-today-clicked",
        "click:@calendar.show_appointments=calendar-appointments-off",
        "waitlog:appointments off|5=calendar-hide-appointments",
        "click:@calendar.show_appointments=calendar-appointments-on",
        "waitlog:appointments on|5=calendar-show-appointments",
        "click:@calendar.show_tasks=calendar-tasks-off",
        "waitlog:tasks off|5=calendar-hide-tasks",
        "click:@calendar.show_tasks=calendar-tasks-on",
        "waitlog:tasks on|5=calendar-show-tasks",
        "click:@calendar.done=calendar-done",
        "waitlog:calendar showing Done|5=calendar-showing-done",
        "click:@calendar.all=calendar-all",
        "waitlog:calendar showing All|5=calendar-showing-all",
        "click:@calendar.open=calendar-open-scope",
        "waitlog:calendar showing Open|5=calendar-showing-open",
        "click:@calendar.filter=calendar-filter-focus",
        "type:Dentist=calendar-filter-typed",
        "waitlog:panel    filter changed|5=calendar-filter-changed",
        "wait:1=calendar-filtered",
        "click:@calendar.entry.row=calendar-appointment-row",
        "waitlog:calendar opened Calendar.md|5=calendar-opened-note",
        "waitlog:open     Calendar.md|5=calendar-note-open",
        "key:ctrl+alt+shift+j=calendar-back",
        "wait:1=calendar-focused",
        "click:@calendar.filter=calendar-filter-focus-2",
        "key:ctrl+a=calendar-filter-all",
        "type:Future task=calendar-filter-future",
        "waitlog:panel    filter changed|5=calendar-filter-changed-2",
        "wait:1=calendar-future-filtered",
        "click:@calendar.entry.row=calendar-task-row",
        "waitlog:calendar open row Calendar.md|5=calendar-task-row-opened",
        "key:ctrl+alt+shift+j=calendar-back-2",
        "wait:1=calendar-focused-2",
        "click:@calendar.filter=calendar-filter-focus-3",
        "type:Past task=calendar-filter-past",
        "waitlog:panel    filter changed|5=calendar-filter-changed-3",
        "wait:1=calendar-past-filtered",
        "click:@calendar.entry.check=calendar-past-toggle",
        "waitlog:calendar toggled task in Calendar.md|10=calendar-past-toggled",
        "holds:Calendar.md|[x] Past task=calendar-past-done",
        "click:@calendar.filter=calendar-filter-focus-4",
        "key:ctrl+a=calendar-filter-all-2",
        "type:Future task=calendar-filter-future",
        "waitlog:panel    filter changed|5=calendar-filter-changed-4",
        "wait:1=calendar-future-filtered",
        "click:@calendar.entry.check=calendar-future-toggle",
        "waitlog:calendar toggled task in Calendar.md|10=calendar-future-toggled",
        "holds:Calendar.md|[x] Future task=calendar-future-done",
        "click:@menu.view=todo-menu",
        "click:@menurow.view.todo=view-todo",
        "waitlog:opened a Todo tab|10=todo-opened",
        "wait:1=todo-open-shot",
        "click:@todo.done=todo-done",
        "waitlog:todo     showing Done|5=todo-showing-done",
        "click:@todo.all=todo-all",
        "waitlog:todo     showing All|5=todo-showing-all",
        "click:@todo.open=todo-open-scope",
        "waitlog:todo     showing Open|5=todo-showing-open",
        "click:@todo.filter=todo-filter-focus",
        "type:No date task=todo-filter-typed",
        "waitlog:panel    filter changed|5=todo-filter-changed",
        "wait:1=todo-filtered",
        "click:@todo.entry.check=todo-task-toggle",
        "waitlog:todo     toggled task in Calendar.md|10=todo-task-toggled",
        "holds:Calendar.md|[x] No date task=todo-task-done",
        "click:@todo.all=todo-all-before-row",
        "waitlog:todo     showing All|5=todo-showing-all-2",
        "click:@todo.filter=todo-filter-focus-2",
        "key:ctrl+a=todo-filter-all",
        "type:Finished task=todo-filter-finished",
        "waitlog:panel    filter changed|5=todo-filter-changed-2",
        "wait:1=todo-finished-filtered",
        "click:@todo.entry.row=todo-task-row",
        "waitlog:todo     open row Calendar.md|10=todo-task-row-opened",
        "waitlog:open     Calendar.md|5=todo-note-open",
        "key:ctrl+alt+shift+k=todo-back",
        "wait:1=todo-back-settled",
    ],
    # Attachments open in their own tab, not as notes (item 4). Expand the attachments folder and click the SVG.
    "attachment": [
        "click:@tree.attachments.chevron=expand-attachments",
        "wait:1=expanded",
        "click:@tree.attachments.file=open-attachment",
        "wait:1=attachment-tab",
        # D260 (SURF-13): the two ways out to the system (REGOLITH_NO_REVEAL keeps them to a log line).
        "click:@attachment.open=attachment-open",
        "click:@attachment.reveal=attachment-reveal",
        "wait:1=attachment-handed-off",
    ],
    # D250/D251: no argument and no recent vault: the picker, nothing scanned.
    "picker-empty": [
        "wait:1=picker-shown",
    ],
    # The newest recent vault is gone; the next one reopens without a picker.
    "picker-recent": [
        "wait:1=reopened",
    ],
    # Only a missing vault is recent: its row says so, and Remove takes it off the list.
    "picker-choose": [
        "wait:1=picker-missing-row",
        "click:@picker.row0=picker-row-missing",
        "wait:1=not-there",
        "click:@picker.row0.remove=picker-row-removed",
        "wait:1=removed",
    ],
    # The picker's two buttons drive the real folder chooser, as the Vault menu rows do.
    "picker-portal": [
        "wait:1=picker-before-open",
        "click:@picker.open=picker-open-click",
        "waitwin:picker-open-dialog|30",
        "click:@portal.home=open-home",
        "key:ctrl+l=open-location",
        "type:{dest}/open-vault=open-typed",
        "key:Return=open-navigate",
        "click:@portal.select=open-select",
        "wait:2=picker-opened-vault",
        "key:ctrl+alt+q=picker-closed-again",
        "wait:1=picker-again",
        "click:@picker.create=picker-create-click",
        "waitwin:picker-new-dialog|30",
        "click:@portal.home=new-home",
        "key:ctrl+l=new-location",
        "type:{dest}/new-vault=new-typed",
        "key:Return=new-navigate",
        "click:@portal.select=new-select",
        "wait:2=picker-created-vault",
    ],
    # The Vault menu lists the other recent vault; its row opens it in this window.
    "vault-recent-menu": [
        "click:@menu.vault=vault-menu-recent",
        "wait:1=recent-listed",
        "click:@menurow.vault.recent0=recent-row-click",
        "wait:2=recent-opened",
    ],
    # Switch vault shows the picker over the vault; Back returns to it unchanged.
    "vault-switch": [
        "click:@menu.vault=vault-menu-switch",
        "click:@menurow.vault.switch=switch-row-click",
        "wait:1=switch-picker",
        "click:@picker.back=switch-back",
        "wait:1=switch-back-done",
        # D257: the vault folder icon button in the top row opens the same switcher.
        "click:@row.vault_name=vault-name-switch",
        "wait:1=vault-name-picker",
        "click:@picker.back=vault-name-back",
        "wait:1=vault-name-back-done",
    ],
    # VAULT-5: the Settings vault actions. Reveal runs the harness's no-op opener; Remove takes this
    # vault off the recent list; Open another vault shows the picker over it, and Back returns.
    "settings-vault": [
        "key:ctrl+alt+s=settings-open",
        "wait:1=settings-opened",
        "click:@settings.section.vault=settings-scrolled-vault",
        "wait:1=settings-vault-section",
        "click:@settings.vault.reveal=reveal-vault",
        "click:@settings.vault.reveal_log=reveal-log",
        "click:@settings.vault.remove_recent=remove-recent",
        "wait:1=recent-removed",
        "click:@settings.vault.open_another=open-another",
        "wait:1=settings-picker",
        "click:@picker.back=settings-picker-back",
        "wait:1=settings-back-done",
    ],
    # D253: the note-text font. System serif changes only the note; CommitMono goes back to the
    # default; Custom... takes a typed family and Apply.
    "settings-font": [
        "key:ctrl+alt+s=settings-open",
        "wait:1=settings-font-section",
        "click:@settings.font.serif=font-serif",
        "wait:1=font-serif-set",
        # SET-6: the popup sits over the note, so closing it shows the note in the new font, and
        # opening it again returns to the remembered page.
        "click:@settings.close=settings-closed",
        "wait:1=note-serif",
        "key:ctrl+alt+s=settings-again",
        "wait:1=settings-back",
        "click:@settings.font.commitmono=font-commitmono",
        "wait:1=font-default-set",
        "click:@settings.font.custom=font-custom",
        "wait:1=custom-box",
        "type:DejaVu Sans=custom-typed",
        "click:@settings.font.apply=custom-apply",
        "wait:1=custom-applied",
    ],
    # A file argument opens its vault with that note active (VAULT-6).
    "file-arg": [
        "wait:1=file-arg-open",
    ],
    # Vault management (item 9): close the current vault, showing the empty state. Opening uses the same
    # portal folder picker as Print (D140); create initialises a chosen folder.
    "vault": [
        "key:ctrl+alt+q=closed-vault",
        "wait:1=empty-state",
    ],
    # The recycle bin (item 8): trash the open note, list it, restore it.
    "trash": [
        "key:ctrl+alt+Delete=trashed",
        "wait:1=after-trash",
        "key:ctrl+alt+r=trash-page",
        "wait:1=settle",
        "click:@trash.row=select-trashed",
        "wait:1=selected",
        # D260: each row has its own Restore and Delete forever buttons.
        "click:@trash.restore=restore-trashed",
        "wait:1=restored",
        # GUI audit: purge a note that is still in the bin. The copied vault is throwaway.
        "click:@tree.readme=select-readme",
        "wait:1=readme-open",
        "key:ctrl+alt+Delete=trashed-readme",
        "wait:1=readme-trashed",
        "key:ctrl+alt+r=trash-page-again",
        "wait:1=trash-again",
        "click:@trash.row=select-trashed-readme",
        # Delete forever takes two clicks too; the first leaves the note in the trash.
        "click:@trash.delete=delete-armed",
        "waitlog:delete forever armed=delete-asked",
        "click:@trash.delete=delete-forever",
        "wait:1=purged",
        # Empty trash takes two clicks (the first arms it).
        "click:@tree.welcome.after_purge=open-welcome-again",
        "wait:1=welcome-again",
        "key:ctrl+alt+Delete=trashed-welcome-again",
        "wait:1=welcome-trashed",
        "key:ctrl+alt+r=trash-page-third",
        "wait:1=trash-third",
        "click:@trash.empty=empty-armed",
        "click:@trash.empty=emptied",
        "wait:1=trash-emptied",
    ],
    # Right-click an Outline row (the heading of the seeded note) to open the context menu (item 7).
    "context-menu": [
        "clickright:@side.outline.row=outline-context-menu",
        "wait:1=settle",
        # "Copy note path" in the menu that opened to the left of the pointer (x 860..1117).
        "click:@menurow.context.copy_path=copy-path",
        "wait:1=after-action",
    ],
    # The callout note is seeded below with the callout header on line 1, so the caret starts there
    # (selections = "0:0") and the fold keys act on it without a click.
    # D259 (ED-1, ED-3): Welcome opens with its properties card closed; the chevron opens it, a
    # click on the card reveals the YAML; hovering the link to a missing note shows its tooltip.
    "properties-card": [
        "click:@tree.welcome=open-welcome",
        "wait:1=card-closed",
        "click:@editor.properties.chevron=card-chevron",
        "wait:1=card-open",
        "click:@editor.properties.card=card-click",
        "wait:1=properties-raw",
        "click:@tree.welcome=reopen-welcome",
        "wheel:@editor.body,3=scrolled-to-broken",
        "move:@editor.broken.link=hover-broken",
        "wait:1=broken-tooltip",
    ],
    # D262 (QA-4): the six reference surfaces. Each ends on the capture compare_references.py checks
    # against fixtures/visual-reference/x11/; the clock is pinned, so dates read the same every run.
    "reference-main": [
        "wait:2=main",
    ],
    "reference-toolbar": [
        "wait:2=table-caret",
    ],
    "reference-settings": [
        "key:ctrl+alt+s=settings-open",
        "wait:2=settings-top",
    ],
    "reference-picker": [
        "click:@menu.vault=vault-menu",
        "click:@menurow.vault.switch.after_two=switch-row",
        "wait:2=picker-recents",
    ],
    "reference-search": [
        "key:ctrl+shift+f=search-open",
        "type:meet=query-typed",
        "wait:2=search-meet",
    ],
    "reference-sidebar": [
        "click:@sidebar.tab.backlinks=backlinks-tab",
        "wait:2=backlinks",
    ],
    "callouts": [
        "key:ctrl+alt+o=opened",
        "wait:1=settle-opened",
        # Autosave after the first edit can leave the focus elsewhere; click back on the header.
        "click:@editor.callout.header=refocus",
        "key:ctrl+alt+c=collapsed",
        "wait:1=settle-collapsed",
        # Move off the callout so the rendered alert (not the raw editing source) draws and reports.
        "key:ctrl+End=callout-end",
        "waitlog:editor   callout rendered note|10=callout-rendered",
    ],
    "editing": [
        "click:@editor.body=focus-editor",
        "type:XYZ=typed",
        "wait:1=settle-typed",
        "key:ctrl+z=undo",
        "wait:1=settle-undo",
        "key:ctrl+shift+z=redo",
        "wait:1=settle-redo",
        "key:ctrl+a=select-all",
        "key:ctrl+c=copy",
        # Replace the whole note with one letter, then paste the copy back: the screenshot must
        # change twice and the app must resolve ctrl-v to the editor's Paste action.
        "type:Q=replaced",
        "wait:1=settle-replaced",
        "key:ctrl+v=paste",
        "wait:1=settle-paste",
    ],
    # Slice 8 (D353): a standalone image line and a mid-text image in Images.md both draw;
    # the harness waits for the app's own `image ready` line (the Rust test asserts it too).
    "images": [
        "wait:2=images-note",
        "waitlog:image    ready attachments/hello.png|90=image-ready",
        "wait:1=done",
    ],
}


def run_capture(args) -> dict:
    """Only one Xwayland session at a time: cargo runs the two opt-in tests in parallel and two
    sway processes both ask for the first free display, so they would share one X server and click
    each other's windows. A lock file in the shared scratch folder serialises them. A batch run
    already holds one session in this process, so it is serialised by construction."""
    if BATCH is not None:
        return run_capture_locked(args)
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    with (TMP_ROOT / "x11_capture.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return run_capture_locked(args)


def run_capture_locked(args) -> dict:
    sway_bin = wayland.find_tool("SWAY_BIN", "sway", wayland.LOCAL_SWAY)
    wayland.SWAYMSG = wayland.find_tool("SWAYMSG_BIN", "swaymsg", wayland.LOCAL_SWAY.with_name("swaymsg"))
    wayland.GRIM = wayland.find_tool("GRIM_BIN", "grim")
    xdotool = wayland.find_tool("XDOTOOL_BIN", "xdotool")
    identify = wayland.find_tool("IDENTIFY_BIN", "identify")
    graphicsmagick = wayland.find_tool("GM_BIN", "gm")
    xclip = wayland.find_tool("XCLIP_BIN", "xclip")
    missing = [n for n, p in [("sway", sway_bin), ("swaymsg", wayland.SWAYMSG),
                              ("grim", wayland.GRIM), ("xdotool", xdotool)] if not p]
    if missing:
        raise RuntimeError(f"missing {', '.join(missing)}; install sway with "
                           "scripts/install_headless_sway.sh and grim and xdotool from the distribution")

    app = pathlib.Path(args.app).resolve()
    vault = pathlib.Path(args.vault).resolve()
    if not app.is_file() or not vault.is_dir():
        raise RuntimeError(f"app binary or vault missing: {app} / {vault}")
    app_cwd = resolve_app_cwd(getattr(args, "app_cwd", None))
    out = pathlib.Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    global TIMINGS
    TIMINGS = {"scenario": args.scenario, "phases": {}, "processes": {},
               "actions": [], "shots": [], "started": time.monotonic()}
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    dest = pathlib.Path(args.dest).resolve() if args.dest else TMP_ROOT / "print-dest"
    if args.scenario in ("print", "print-pdf", "context-print", "vault-portal", "theme-portal", "picker-portal"):
        # Printing and the file/folder rows open a chooser; only the D-Bus portals can show one headlessly.
        # Sweep the whole destination first (D358): a stale PDF or vault folder from a previous run
        # must never satisfy this run's assertions.
        args.portal = True
        sweep_dest(dest)
    if args.scenario == "theme-portal":
        # A valid token file (the same one app-model's acceptance test uses) for the picker to load.
        (dest / "paper.toml").write_text(THEME_FILE, encoding="utf-8")
    if args.scenario == "vault-portal":
        (dest / "open-vault").mkdir(exist_ok=True)
        (dest / "new-vault").mkdir(exist_ok=True)
    manifest: list[dict] = []

    original_config = wayland.sway_config
    wayland.sway_config = sway_config
    try:
        scratch_cm = (nullcontext(BATCH["scratch"]) if BATCH is not None else
                      tempfile.TemporaryDirectory(prefix="regolith-x11-", dir=TMP_ROOT))
        with scratch_cm as scratch:
            copy_started = time.perf_counter()
            scratch_dir = pathlib.Path(scratch)
            suffix = f"-{args.scenario}" if BATCH is not None else ""
            if args.scenario in IN_PLACE_VAULTS:
                # D266: the scenario is handed the repository's own vault, case untouched, so the
                # app's own guard (not the harness) makes the copy. Nothing may be seeded into it.
                work_vault = vault
            else:
                work_vault = scratch_dir / f"vault{suffix}"
                shutil.copytree(vault, work_vault)
                # The source vault's .regolith/state.toml is written by whichever test last opened it,
                # so copying it made a scenario's first note depend on unrelated earlier runs (D193).
                # Pin the same starting note for every scenario; explicit per-scenario layouts below
                # are written after this and still win.
                # Same reason for derived caches: the headless screenshot test opens the source vault
                # directly and rewrites its graph layout cache, so the map's starting positions (and
                # every graph node anchor) depended on which test ran last. Start every scenario
                # without one; the layout is seeded and deterministic from scratch.
                shutil.rmtree(work_vault / ".regolith" / "cache", ignore_errors=True)
                startup_layout = work_vault / ".regolith" / "state.toml"
                startup_layout.parent.mkdir(parents=True, exist_ok=True)
                startup_layout.write_text(STARTUP_LAYOUT, encoding="utf-8")
                # D268: the turn-on card is answered for every scenario but the two that test it,
                # so a card over the note cannot swallow the clicks a scenario measures.
                if args.scenario not in ("history-ask", "history-ask-decline"):
                    (work_vault / ".regolith" / "history.toml").write_text(
                        "asked = true\ndeclined = true\nlast_thinned_secs = 0\n",
                        encoding="utf-8",
                    )
                # A benchmark opens one file per run instead of navigating to it (D248). No normal
                # scenario passes `tab`, so the per-scenario layouts below still win where they apply.
                if getattr(args, "tab", None):
                    startup_layout.write_text(
                        '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                        f'[[tab]]\npath = "{args.tab}"\nmode = "live"\nselections = "0:0"\n'
                        'scroll = 0.0\nfolds = ""\n',
                        encoding="utf-8",
                    )
            state_dir = scratch_dir / f"state{suffix}"
            settings = state_dir / "regolith" / "settings.toml"
            settings.parent.mkdir(parents=True)
            settings.write_text(
                # Underlines depend on the dictionaries of the machine: only the scenario about them has them on.
                ('spelling = "en_US"\n' if args.scenario == "spelling" else 'spelling = "off"\n')
                + '[appearance]\ntheme = "light"\n'
                # The one size at which this window is too narrow for the whole formatting bar.
                + ("ui_scale = 1.25\n" if args.scenario == "toolbar-overflow" else ""), encoding="utf-8")
            # No autosave-off seeds (D350): canvas-edges/canvas-colours used to disable
            # autosave because a commit-first save closed their open popovers and the
            # steps could not beat the 2 s re-arm. D313's save_is_automatic discriminator
            # fixes that in the app (an automatic save writes the board as-is and leaves
            # editor/popover open), so both scenarios now run with default autosave —
            # the mid-popover autosave is the tested path. Their explicit ctrl+s still
            # saves and asserts on disk.
            state_folder = settings.parent / "State"
            if args.scenario == "spelling":
                words = state_folder / "dictionaries"
                words.mkdir(parents=True)
                (words / "en_US.aff").write_text("SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\n", encoding="utf-8")
                (words / "en_US.dic").write_text("4\nnotebook\nis\nopen\nStart\n", encoding="utf-8")
            if args.scenario == "insert-files":
                (work_vault / "Board.canvas").write_text(SAFETY_FILES["Board.canvas"].decode(), encoding="utf-8")
            if args.scenario == "drawio-edit":
                (work_vault / "Flow.drawio").write_bytes(SAFETY_FILES["Flow.drawio"])
            if args.scenario == "base-edit":
                (work_vault / "Board.base").write_text(BASE_BOARD, encoding="utf-8")
                (work_vault / "Base One.md").write_text(BASE_NOTE_ONE, encoding="utf-8")
                (work_vault / "Base Two.md").write_text(BASE_NOTE_TWO, encoding="utf-8")
                (work_vault / "Base Embed.md").write_text(BASE_EMBED, encoding="utf-8")
            if args.scenario == "base-toolbar":
                (work_vault / "Tools.base").write_text(BASE_TOOLS_BOARD, encoding="utf-8")
                (work_vault / "Tool One.md").write_text(BASE_TOOL_ONE, encoding="utf-8")
                (work_vault / "Tool Two.md").write_text(BASE_TOOL_TWO, encoding="utf-8")
            if args.scenario == "base-create":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\n'
                    'active = 0\n\n[[tab]]\npath = "Welcome.md"\nmode = "live"\n'
                    'selections = "0:0"\nscroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "drawio-inspector":
                (work_vault / "Inspect.drawio").write_text(DRAWIO_INSPECT, encoding="utf-8")
            if args.scenario == "calendar-todo":
                (work_vault / "Calendar.md").write_text(CALENDAR_NOTE, encoding="utf-8")
            if args.scenario == "vault-safety":
                for name, data in SAFETY_FILES.items():
                    (work_vault / name).parent.mkdir(parents=True, exist_ok=True)
                    (work_vault / name).write_bytes(data)
                (work_vault / "Linked.md").symlink_to("README.md")
                (work_vault / "Windows.md").chmod(0o600)
            recent = recent_lines(args.scenario, scratch_dir, work_vault)
            if recent is not None:
                state_folder.mkdir(parents=True, exist_ok=True)
                (state_folder / "recent.txt").write_text(
                    "".join(f"{line}\n" for line in recent), encoding="utf-8")
            if args.scenario == "picker-portal":
                (dest / "open-vault").mkdir(parents=True, exist_ok=True)
                (dest / "new-vault").mkdir(parents=True, exist_ok=True)
            if args.scenario in ("base-edit", "base-toolbar", "drawio-inspector"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                path = {"base-edit": "Base Embed.md", "base-toolbar": "Tools.base"}.get(
                    args.scenario, "Inspect.drawio"
                )
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{path}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("reference-main", "reference-sidebar", "reference-search", "insert-files", "text-weight"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("formatting", "toolbar-overflow", "reference-toolbar"):
                # D256: Tables.md; the caret on line 1 (outside the tables) or in the first cell.
                selection = "0:0" if args.scenario == "formatting" else "84:84"
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "notes/Tables.md"\nmode = "live"\n'
                    f'selections = "{selection}"\nscroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("context-menu", "context-actions", "context-print"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "crossvault":
                # D172: the second vault is just a folder on disk; the link is an ordinary relative path.
                other = scratch_dir / "other"
                other.mkdir(parents=True, exist_ok=True)
                (other / "Friend.md").write_text(
                    "# Friend\n\nFrom another vault.\n", encoding="utf-8"
                )
                (work_vault / "LinkNote.md").write_text(
                    "[Friend](../other/Friend.md)\n", encoding="utf-8"
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "LinkNote.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("diagram", "diagram-lower"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                note = "blocks/Embedded.md" if args.scenario == "diagram-lower" else "blocks/Diagrams.md"
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{note}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("query-open", "query-toggle"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "blocks/Queries.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "properties":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "templates":
                folder = work_vault / ".regolith" / "templates"
                folder.mkdir(parents=True, exist_ok=True)
                (folder / "Daily.md").write_text(
                    "---\ntype: daily\n---\n# {{date}}\n\nA day note from a template.\n",
                    encoding="utf-8",
                )
                (folder / "Meeting.md").write_text(
                    "# Meeting {{date}}\n\nAttendees:\n",
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "conflict":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "trash":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("history", "history-refused"):
                # A real git repo with two versions of the note, so the history list, preview and restore act on
                # actual VCS data rather than an empty state (item 1).
                def git(*git_args: str) -> None:
                    subprocess.run(
                        ["git", "-c", "user.email=agent@example.com", "-c", "user.name=Agent", *git_args],
                        cwd=work_vault, check=True,
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                    )

                git("init", "-q")
                # D360: a repository that was there is used after a yes; here it was given earlier.
                (work_vault / ".regolith" / "history.toml").write_text(
                    "asked = true\ndeclined = false\nlast_thinned_secs = 0\n", encoding="utf-8"
                )
                (work_vault / "Welcome.md").write_text("# Welcome\n\nFirst version.\n", encoding="utf-8")
                git("add", "Welcome.md")
                git("commit", "-q", "-m", "first version")
                (work_vault / "Welcome.md").write_text("# Welcome\n\nSecond version.\n", encoding="utf-8")
                git("add", "Welcome.md")
                git("commit", "-q", "-m", "second version")
                if args.scenario == "history":
                    # An uncommitted change, so Pin this version has something to commit and its
                    # marker proves the click reached the button.
                    (work_vault / "Welcome.md").write_text(
                        "# Welcome\n\nThird version, not yet committed.\n", encoding="utf-8"
                    )
                if args.scenario == "history-refused":
                    git("config", "filter.offline.clean", "program-that-must-not-run")
                    (work_vault / ".gitattributes").write_text(
                        "*.md filter=offline\n", encoding="utf-8"
                    )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "callouts":
                # A note whose first line is a callout header. `set_caret_callout_default` writes the fold
                # character into that header, so the two keys change the note and the rendered callout.
                (work_vault / "callout-demo.md").write_text(
                    "> [!NOTE]- A callout\n> The body stays visible while the callout is open.\n\n"
                    "# Callout demo\n",
                    encoding="utf-8",
                )
            if args.scenario == "canvas-toolbar":
                # Shared two-row toolbar scenario: the canvas-file board plus a group inside the
                # same bbox (80..560 x 80..330), so the fitted geometry and the card anchors hold.
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"g","type":"group","label":"Toolbar group","x":80,"y":170,"width":200,"height":160},\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90}\n'
                    '  ],\n'
                    '  "edges": []\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("canvas-file", "canvas-wheel", "canvas-groups"):
                # Canvas C1 (D288): a board is a normal vault file (JSON Canvas 1.0). The saved layout
                # opens it, which is the same `open_attachment` route the tree takes for a non-note.
                # (canvas-wheel, slice 2, reuses this seed verbatim: same nodes/edges.)
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90}\n'
                    '  ],\n'
                    '  "edges": [\n'
                    '    {"id":"e1","fromNode":"a","toNode":"c"}\n'
                    '  ]\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-face":
                # Interactive faces: one markdown card (heading, bold, a task, a wiki-link
                # and a web link), one tall card (30 lines in a 90 px card, for scroll-inside),
                # one rg-chart fence card. The saved copy is asserted in the Rust suite.
                tall_text = "\\n".join(f"tall line {n:02d}" for n in range(1, 31))
                (work_vault / "FaceProof.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"face","type":"text","text":"# Face card\\nSome **bold** text here\\n- [ ] task one\\nSee [[Welcome]] now\\nVisit https://example.com","x":80,"y":80,"width":280,"height":130},\n'
                    '    {"id":"tall","type":"text","text":"' + tall_text + '","x":80,"y":240,"width":280,"height":90},\n'
                    '    {"id":"block","type":"text","text":"```rg-chart\\ntype: bar\\ntitle: Face chart\\nlabels: [A, B]\\nseries:\\n  - name: S\\n    values: [3, 5]\\n```","x":420,"y":80,"width":300,"height":180}\n'
                    '  ],\n'
                    '  "edges": []\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "FaceProof.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-viewport":
                # Pan/zoom slice 3: the canvas-file seed plus a group node FIRST in the array
                # (array order is z-order, so the cards paint over it), wholly inside the
                # seed's bbox (80,80..560,330) so the fitted view — and every derived anchor —
                # is the same as canvas-wheel's. Card a's centre is inside the group; b's and
                # c's centres are not, which is what the group-drag disk assert reads.
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"g","type":"group","label":"Viewport group","x":90,"y":90,"width":320,"height":190},\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90}\n'
                    '  ],\n'
                    '  "edges": [\n'
                    '    {"id":"e1","fromNode":"a","toNode":"c"}\n'
                    '  ]\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-edges":
                # Canvas C3: the canvas-file seed (same bbox, so the same fitted view and
                # derivations) plus an unknown node `u` inside that bbox and its edge e3,
                # which must draw from the raw frame and round-trip untouched. e1 (a->c,
                # centre endpoints) is the edge the scenario deletes with the Delete key.
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90},\n'
                    '    {"id":"u","type":"future-thing","x":380,"y":240,"width":160,"height":90,"note":"kept raw"}\n'
                    '  ],\n'
                    '  "edges": [\n'
                    '    {"id":"e1","fromNode":"a","toNode":"c"},\n'
                    '    {"id":"e3","fromNode":"c","toNode":"u"}\n'
                    '  ]\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-group-bg":
                # Canvas C6 groups 1b (D335): three backgrounded groups (cover / ratio /
                # repeat) over a generated 60x40 tile sheet and the phototest fixture, plus
                # a text card inside the cover group (cards paint above pictures).
                import struct
                import zlib

                def _chunk(tag, data):
                    body = tag + data
                    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

                _w, _h = 60, 40
                _raw = bytearray()
                for _y in range(_h):
                    _raw.append(0)
                    for _x in range(_w):
                        _raw += bytes((200, 60, 60)) if ((_x // 10) + (_y // 10)) % 2 == 0 else bytes((60, 60, 200))
                _png = (b"\x89PNG\r\n\x1a\n"
                        + _chunk(b"IHDR", struct.pack(">IIBBBBB", _w, _h, 8, 2, 0, 0, 0))
                        + _chunk(b"IDAT", zlib.compress(bytes(_raw)))
                        + _chunk(b"IEND", b""))
                (work_vault / "tiles.png").write_bytes(_png)
                shutil.copyfile(ROOT / "fixtures/ocr-corpus/phototest.png", work_vault / "bg-photo.png")
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"g1","type":"group","label":"Cover group","background":"bg-photo.png","backgroundStyle":"cover","x":80,"y":80,"width":300,"height":200},\n'
                    '    {"id":"g2","type":"group","label":"Fit group","background":"bg-photo.png","backgroundStyle":"ratio","x":420,"y":80,"width":300,"height":200},\n'
                    '    {"id":"g3","type":"group","label":"Tile group","background":"tiles.png","backgroundStyle":"repeat","x":80,"y":320,"width":300,"height":200},\n'
                    '    {"id":"a","type":"text","text":"Inside cover","x":110,"y":130,"width":180,"height":90}\n'
                    '  ],\n'
                    '  "edges": []\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("canvas-link", "canvas-colours", "canvas-export"):
                # Canvas C6 link cards (D337) / colours (D338): the canvas-file board seed (same bbox, so the
                # fitted view and centre derivations match canvas-groups). The created card
                # (200x90 at the visible centre) is asserted in the Rust suite from the saved copy.
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90}\n'
                    '  ],\n'
                    '  "edges": []\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-locate":
                # Canvas C6 broken cards (D340): the canvas-file seed with card b pointing
                # at a file that is not in the vault (Gone.md, subpath #Head preserved
                # through the locate). Same bbox, so the fitted-view anchors hold.
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Gone.md","subpath":"#Head","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90}\n'
                    '  ],\n'
                    '  "edges": []\n'
                    '}\n',
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "outline-levels":
                # One heading of every level, so each H1..H6 click hides exactly the deeper ones.
                (work_vault / "Outline levels.md").write_text(
                    "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\n",
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Outline levels.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "images":
                # Slice 8 (D353): Images.md holds one standalone image line and one mid-text
                # image, both naming the fixture vault's attachments/hello.png. The caret
                # sits on line 1, so neither image line is on the caret (raw-on-caret is the
                # engine's own rule) and both draw once the decode lands.
                (work_vault / "Images.md").write_text(
                    "# Images proof\n\n![proof](attachments/hello.png)\n\n"
                    "Before ![](attachments/hello.png) after.\n",
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Images.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-embed":
                # Canvas C5a (D332): the canvas-file board seed, plus Embed.md whose third line
                # embeds it at |480 and whose fifth line embeds a board that does not exist.
                # D343: a pictured group sits in the seed's empty bottom-left corner (inside the
                # existing 80..560 x 80..330 bounds, off every gesture anchor) so the miniature
                # draws its background and label chip without moving the fitted geometry.
                # The picture lives in the existing attachments/ folder so the tree's
                # top-level rows (and the embed_tree_row anchor below them) do not shift.
                (work_vault / "attachments").mkdir(exist_ok=True)
                shutil.copyfile(
                    ROOT / "fixtures/ocr-corpus/phototest.png",
                    work_vault / "attachments" / "bg-photo.png",
                )
                (work_vault / "Board.canvas").write_text(
                    '{\n'
                    '  "nodes": [\n'
                    '    {"id":"g-bg","type":"group","label":"Photo group","background":"attachments/bg-photo.png","backgroundStyle":"cover","x":80,"y":180,"width":120,"height":140},\n'
                    '    {"id":"a","type":"text","text":"First card","x":80,"y":80,"width":200,"height":90},\n'
                    '    {"id":"b","type":"file","file":"Welcome.md","x":360,"y":80,"width":200,"height":120},\n'
                    '    {"id":"c","type":"text","text":"Second card","x":220,"y":240,"width":220,"height":90},\n'
                    '    {"id":"d","type":"link","url":"https://example.com/embed","x":360,"y":240,"width":200,"height":90}\n'
                    '  ],\n'
                    '  "edges": [\n'
                    '    {"id":"e1","fromNode":"a","toNode":"c"}\n'
                    '  ]\n'
                    '}\n',
                    encoding="utf-8",
                )
                (work_vault / "Embed.md").write_text(
                    "# Embed proof\n\n![[Board.canvas|480]]\n\n![[Missing.canvas]]\n\nAfter embeds.\n",
                    encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Embed.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "canvas-fitted":
                # Sub-1.0 fitted rendering measurement (D345): one ~4000x2000 board with 30
                # faced text cards in a 6x5 grid, a group behind the last rows, and file/link/
                # unknown cards in the first inter-row gap, plus labelled edges both ways. The
                # full tab fits it far below 100%; Embed.md embeds it at |480 for the miniature
                # comparison. Nothing here is edited or saved.
                nodes = [
                    {"id": "g-fitted", "type": "group", "label": "Fitted group",
                     "x": 2400, "y": 1500, "width": 1400, "height": 380},
                ]
                for i in range(30):
                    nodes.append(
                        {"id": f"t{i}", "type": "text",
                         "text": f"Fitted card {i}\nBody text for the fitted face measurement.",
                         "x": 80 + (i % 6) * 660, "y": 80 + (i // 6) * 400,
                         "width": 560, "height": 240}
                    )
                nodes.append({"id": "f", "type": "file", "file": "Welcome.md",
                              "x": 740, "y": 330, "width": 200, "height": 120})
                nodes.append({"id": "l", "type": "link", "url": "https://example.com/fitted",
                              "x": 2060, "y": 330, "width": 200, "height": 90})
                nodes.append({"id": "u", "type": "future-thing",
                              "x": 2720, "y": 330, "width": 160, "height": 90, "note": "kept raw"})
                (work_vault / "Board.canvas").write_text(
                    json.dumps({"nodes": nodes, "edges": [
                        {"id": "e1", "fromNode": "t0", "toNode": "t7", "label": "Fitted edge"},
                        {"id": "e2", "fromNode": "t29", "toNode": "f",
                         "fromEnd": "arrow", "toEnd": "none"},
                        {"id": "e3", "fromNode": "l", "toNode": "u"},
                    ]}),
                    encoding="utf-8",
                )
                (work_vault / "Embed.md").write_text(
                    "# Fitted proof\n\n![[Board.canvas|480]]\n", encoding="utf-8",
                )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Board.canvas"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("pdf-form", "pdf-tools", "pdf-edit", "pdf-edit-all",
                                 "pdf-outline-click", "print-pdf", "callouts", "image-editor",
                                 "ocr", "attachment-edit"):
                # Seed a saved tab so the PDF/note opens without a pointer; selections = "0:0" puts the
                # caret on the first line. Only the PDF scenarios open a PDF: REGOLITH_PDFIUM may be set for
                # the whole test process, and every other scenario must still start on a note.
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                if args.scenario == "pdf-form":
                    source = ROOT / "fixtures/pdf-corpus/text_form.pdf"
                    (work_vault / "attachments").mkdir(exist_ok=True)
                    shutil.copyfile(source, work_vault / "attachments" / "form.pdf")
                    path = "attachments/form.pdf"
                elif args.scenario in ("pdf-tools", "pdf-edit", "pdf-edit-all", "print-pdf"):
                    path = "attachments/pages.pdf"
                elif args.scenario == "pdf-outline-click":
                    source = ROOT / "fixtures/pdf-corpus/bookmarks.pdf"
                    (work_vault / "attachments").mkdir(exist_ok=True)
                    shutil.copyfile(source, work_vault / "attachments" / "bookmarks.pdf")
                    path = "attachments/bookmarks.pdf"
                elif args.scenario == "image-editor":
                    path = "attachments/swatch.png"
                elif args.scenario == "ocr":
                    path = "attachments/hello.png"
                elif args.scenario == "attachment-edit":
                    path = "attachments/hello.png"
                else:
                    path = "callout-demo.md"
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{path}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "view-function-menus":
                # MENU-2 item 6: the PDF rows are greyed unless a PDF tab is active, so this
                # scenario starts on one, with a note behind it. Closing the PDF then leaves the
                # note active, which is what the Graph and Canvas rows act on.
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1920,1080,false"\n\n[[node]]\nkind = "leaf"\nactive = 1\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n\n'
                    '[[tab]]\npath = "attachments/pages.pdf"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("loose-file", "loose-file-picker"):
                # D279 / REQ-WIN-12: two Markdown files outside every vault, passed the way
                # Dolphin's `%F` passes them, so the running window opens one editable tab each.
                loose = scratch_dir / "loose"
                loose.mkdir(parents=True, exist_ok=True)
                (loose / "one-off.md").write_text(
                    "# One-off\n\nA file outside every vault.\n", encoding="utf-8"
                )
                (loose / "second.md").write_text(
                    "# Second\n\nAnother one-off file.\n", encoding="utf-8"
                )
            actions = scenario_actions(args.scenario, dest, scratch_dir)
            # Start every capture from a clean slate. A stale log from an earlier run could make a
            # log-marker assertion pass even when this run clicked nothing (found during the D171 pass).
            for pattern in ("*.png", "manifest.json", "timings.json", "saved-*"):
                for old in out.glob(pattern):
                    if old.is_file():
                        old.unlink()
            app_log = out / "app-log"
            if app_log.exists():
                for old in app_log.iterdir():
                    if old.is_file():
                        old.unlink()
            app_log.mkdir(exist_ok=True)
            sway_cm = (nullcontext(BATCH["sway"]) if BATCH is not None else
                       wayland.HeadlessSway(sway_bin, scratch_dir / "runtime", out))
            timing("vault_copy", time.perf_counter() - copy_started)
            sway_started = time.perf_counter()
            with sway_cm as sway:
                timing("sway_start", time.perf_counter() - sway_started)
                count_children(sway)
                if BATCH is not None:
                    display = BATCH["display"]
                    xdotool = BATCH["xdotool"]
                    identify = BATCH["identify"]
                    graphicsmagick = BATCH["gm"]
                    xclip = BATCH["xclip"]
                else:
                    display = session_display(sway, xdotool)
                    print("Xwayland display:", display, flush=True)
                resize_output(sway, xdotool, display, window_size(args.scenario))
                env = app_environment(sway.env, display, state_dir, args.pdfium)
                portal_processes: list[subprocess.Popen] = []
                gtk_portal_pid = None
                try:
                    if args.portal:
                        # GPUI's prompt_for_paths uses org.freedesktop.portal.FileChooser through ashpd. A private
                        # D-Bus session plus the distribution's portals is enough headlessly; GTK needs DISPLAY, so
                        # they are started only after sway's Xwayland exists.
                        # A socket unique to this run keeps parallel or earlier sessions apart. Run the
                        # bus in the foreground so it is a tracked child (no --fork orphans) and read its
                        # printed address with a timeout.
                        socket = scratch_dir / "print-dbus.sock"
                        bus = subprocess.Popen(
                            ["dbus-daemon", "--session", f"--address=unix:path={socket}",
                             "--nofork", "--print-address=1"],
                            stdout=subprocess.PIPE,
                            stderr=(out / "dbus.log").open("w", encoding="utf-8"),
                            text=True, bufsize=1, start_new_session=True,
                        )
                        portal_processes.append(bus)
                        ready, _, _ = select.select([bus.stdout], [], [], 10)
                        if not ready:
                            raise RuntimeError("dbus-daemon did not print its session address")
                        address = bus.stdout.readline().strip()
                        env.update(DBUS_SESSION_BUS_ADDRESS=address, XDG_CURRENT_DESKTOP="GNOME",
                                   XDG_SESSION_DESKTOP="GNOME", XDG_DATA_DIRS="/usr/share:/usr/local/share")

                        def bus_name(name: str, timeout: float = 10.0) -> bool:
                            """Wait until a service owns its well-known name on the private bus."""
                            gdbus = wayland.find_tool("GDBUS_BIN", "gdbus")
                            if not gdbus:
                                time.sleep(2)
                                return True
                            deadline = time.monotonic() + timeout
                            while time.monotonic() < deadline:
                                result = subprocess.run(
                                    [gdbus, "call", "--address", address,
                                     "--dest", "org.freedesktop.DBus",
                                     "--object-path", "/org/freedesktop/DBus",
                                     "--method", "org.freedesktop.DBus.GetNameOwner", name],
                                    capture_output=True, text=True,
                                )
                                if result.returncode == 0:
                                    return True
                                time.sleep(0.2)
                            return False

                        # The chooser gets a home of its own (D360). It writes what it opened to the person's
                        # recent files, and a path that loses its first letters while it is typed is taken
                        # from the home folder: one run printed into `~/kspace/...`.
                        portal_home = scratch_dir / "portal-home"
                        portal_home.mkdir(exist_ok=True)
                        portal_env = dict(env, DISPLAY=display, HOME=str(portal_home),
                                          XDG_DATA_HOME=str(portal_home / "data"),
                                          XDG_CONFIG_HOME=str(portal_home / "config"),
                                          XDG_CACHE_HOME=str(portal_home / "cache"),
                                          # Local files only (0.5.4). There is no gvfsd here, and GTK waited up to
                                          # 20 s for it with the chooser already on screen but deaf to clicks.
                                          GIO_USE_VFS="local", GIO_USE_VOLUME_MONITOR="unix")

                        # The backend must own its name before the front-end starts. Otherwise the
                        # front-end activates the backend through the bus, whose activation
                        # environment has no DISPLAY: the chooser then cannot map a window and the
                        # print scenario types the path into the app instead (failed eighth/ninth
                        # gate print test, "Failed to open X11 display" in dbus.log).
                        gtk_portal_pid = None
                        backend = "/usr/libexec/xdg-desktop-portal-gtk"
                        if pathlib.Path(backend).is_file():
                            # GTK loads its icons in a bubblewrap sandbox, and bubblewrap refuses to start
                            # in a process that was given capabilities without being root, as a Podman
                            # container does. The dialog then aborts before it opens (D360). The dialog
                            # needs none of them.
                            drop = shutil.which("setpriv")
                            plain = [drop, "--ambient-caps=-all", "--inh-caps=-all"] if drop else []
                            portal = subprocess.Popen(
                                [*plain, backend], env=portal_env,
                                stdout=(out / "xdg-desktop-portal-gtk.log").open("w", encoding="utf-8"),
                                stderr=subprocess.STDOUT, start_new_session=True,
                            )
                            portal_processes.append(portal)
                            gtk_portal_pid = portal.pid
                            if not bus_name("org.freedesktop.impl.portal.desktop.gtk"):
                                raise RuntimeError("the GTK portal backend did not register")
                        frontend = "/usr/libexec/xdg-desktop-portal"
                        if pathlib.Path(frontend).is_file():
                            portal = subprocess.Popen(
                                [frontend], env=portal_env,
                                stdout=(out / "xdg-desktop-portal.log").open("w", encoding="utf-8"),
                                stderr=subprocess.STDOUT, start_new_session=True,
                            )
                            portal_processes.append(portal)
                            if not bus_name("org.freedesktop.portal.Desktop"):
                                raise RuntimeError("the desktop portal front-end did not register")
                        time.sleep(0.5)
                        print("XDG portal started on", address, flush=True)

                    def run(args_, extra_env=None):
                        return sway.run(args_, env=dict(env, **(extra_env or {})))

                    def move(x, y):
                        run([xdotool, "mousemove", str(x), str(y)])
                        pause(0.4)
                        location = run([xdotool, "getmouselocation"]).stdout.strip()
                        print("pointer:", location, flush=True)

                    clipboard: list[str] = []
                    # The compositor can present an older frame than the app's state: the eighth
                    # gate's graph-list capture was byte-identical to the map although the app had
                    # logged the list view and answered a row click in it. Capturing straight after
                    # the log line wrote that stale frame into the evidence. Retry while the log has
                    # grown but the picture has not changed; a warning names the step if it never
                    # does, and the scenario's Rust test can then fail on the identical bytes.
                    last_shot = {"data": None, "log": 0}

                    def shot(name, expect_change=True):
                        path = out / f"{name}.png"
                        shot_started = time.perf_counter()
                        deadline = time.monotonic() + 5.0
                        while True:
                            check_deadline()
                            time.sleep(0.05 * PACE)
                            sway.capture(path)
                            data = path.read_bytes()
                            changed = last_shot["data"] is None or data != last_shot["data"]
                            grew = log_size(app_log) != last_shot["log"]
                            # A `wait` action logs the thing it waited for; it does not promise a
                            # repaint, and the picture may legitimately be the one already shown.
                            # Retrying it for five seconds was the single largest harness cost (D222).
                            if changed or not grew or not expect_change or time.monotonic() >= deadline:
                                if not changed and grew and expect_change:
                                    print(
                                        f"warning: {name} kept the previous frame after a logged "
                                        "action; see the app log",
                                        flush=True,
                                    )
                                break
                            time.sleep(0.4 * PACE)
                        last_shot["data"] = data
                        last_shot["log"] = log_size(app_log)
                        identify_started = time.perf_counter()
                        colours = wayland.colour_count(path, identify, graphicsmagick)
                        timing("identify", time.perf_counter() - identify_started)
                        count_process("identify")
                        entry = {"name": name, "path": str(path),
                                 "colours": colours,
                                 "bytes": path.stat().st_size}
                        if clipboard:
                            entry["clipboard"] = clipboard[-1]
                        manifest.append(entry)
                        timing("shot", time.perf_counter() - shot_started)
                        print(f"captured {name} ({entry['colours']} colours)", flush=True)

                    def portal_windows():
                        if not gtk_portal_pid:
                            return []
                        found = run([xdotool, "search", "--onlyvisible",
                                     "--pid", str(gtk_portal_pid)])
                        return found.stdout.split()

                    def focus_portal_window():
                        windows = portal_windows()
                        if windows:
                            run([xdotool, "windowactivate", "--sync", windows[-1]])
                            run([xdotool, "windowfocus", "--sync", windows[-1]])
                        return windows

                    def portal_region_state(region: str) -> bytes | None:
                        path = out / ".portal-region.ppm"
                        result = sway.run([wayland.GRIM, "-g", region, "-t", "ppm",
                                           str(path)])
                        data = path.read_bytes() if result.returncode == 0 and path.is_file() else None
                        path.unlink(missing_ok=True)
                        return data

                    def wait_portal_region_change(region: str, before: bytes | None,
                                                  timeout: float = 3.0) -> bool:
                        if before is None:
                            return True
                        deadline = time.monotonic() + timeout
                        while time.monotonic() < deadline:
                            check_deadline()
                            current = portal_region_state(region)
                            if current is not None and current != before:
                                return True
                            time.sleep(0.2 * PACE)
                        return False

                    def wait_portal_closed(timeout: float = 3.0) -> bool:
                        deadline = time.monotonic() + timeout
                        while time.monotonic() < deadline:
                            check_deadline()
                            if not portal_windows():
                                return True
                            time.sleep(0.2 * PACE)
                        return False

                    def portal_return_state() -> tuple[bytes | None, bytes | None]:
                        return (portal_region_state(PORTAL_BUTTON_REGION),
                                portal_region_state(PORTAL_LIST_REGION))

                    def portal_return_changed(before) -> bool:
                        if before is None:
                            return True
                        current = portal_return_state()
                        return (current[0] is not None and current[1] is not None
                                and current != before)

                    def wait_portal_return(before, timeout: float = 3.0) -> bool:
                        """Return is delivered when the chooser closes (a file was chosen), the
                        Select button enables for a typed folder, or the folder listing changes."""
                        deadline = time.monotonic() + timeout
                        while time.monotonic() < deadline:
                            check_deadline()
                            if not portal_windows():
                                return True
                            if portal_return_changed(before):
                                return True
                            time.sleep(0.2 * PACE)
                        return False

                    launch = LAUNCH_ARG.get(args.scenario, ".")
                    positional = (
                        [] if launch is None
                        else [str(work_vault)] if launch == "."
                        else [str(work_vault / launch)]
                    )
                    vault_before = vault_files(work_vault) if any(a[0] == "changed" for a in actions) else {}
                    process = subprocess.Popen(
                        [str(app), *positional, "--log-dir", str(app_log)],
                        stdin=subprocess.DEVNULL,
                        stdout=(out / "app.log").open("w", encoding="utf-8"),
                        stderr=subprocess.STDOUT,
                        env=env,
                        cwd=app_cwd,
                        start_new_session=True,
                    )
                    app_started = time.perf_counter()
                    try:
                        def has_window():
                            return bool(app_windows(run, xdotool, process.pid))
                        if not wayland.wait_for(has_window, 30, "the app window"):
                            raise RuntimeError(f"the app did not map an X11 window; see {out / 'app.log'}")
                        timing("app_start", time.perf_counter() - app_started)
                        ready_started = time.perf_counter()
                        # D192: readiness is real time, not an interaction pause. The `app_ready`
                        # loop below waits for the note marker and a painted frame, so this sleep
                        # only has to cover Xwayland's seat setup, not GPUI's first paint (D222).
                        time.sleep(0.5)
                        # The first XTEST motion is swallowed while Xwayland sets up the seat; a warm-up
                        # pair makes every later click land where it was aimed.
                        move(640, 360)
                        move(1000, 300)
                        # D192: focus only after the window has painted and the seat is warm. Doing it
                        # immediately after `has_window` sometimes left the previous scenario's window
                        # holding the X focus, and a whole scenario's clicks reached no app at all.
                        focus_app(run, xdotool, process.pid)
                        # A fixed sleep is not readiness: under a loaded batch the note can open
                        # seconds after the window maps, and the first clicks/captures are then
                        # swallowed against a black frame. Wait for both the log marker and a real
                        # painted frame before touching the window (D193).
                        probe = out / "_ready.png"
                        deadline = time.monotonic() + 20
                        while time.monotonic() < deadline:
                            if app_ready(app_log, args.scenario):
                                sway.capture(probe)
                                colours = wayland.colour_count(probe, identify, graphicsmagick)
                                if colours > 1 or colours == -1:
                                    break
                            time.sleep(0.2 * PACE)
                        else:
                            probe.unlink(missing_ok=True)
                            raise RuntimeError(
                                f"the app never painted a frame in {out}; see {app_log}"
                            )
                        probe.unlink(missing_ok=True)
                        timing("app_ready", time.perf_counter() - ready_started)
                        shot("00-before")
                        # Once a chooser maps, the pointer and keyboard are the portal's: its
                        # process writes nothing to the app log, so the delivery receipt below
                        # does not apply and those actions fall back to a settle (D234).
                        in_portal = False
                        for action in actions:
                            verb = action[0]
                            action_started = time.perf_counter()
                            if verb in ("click", "clickright"):
                                _, name, x, y = action
                                move(x, y)
                                # xdotool's one-shot click can collapse both edges under load in
                                # Xwayland; keep them separate and observable (D181 harness fix).
                                button = "3" if verb == "clickright" else "1"
                                width, height = (int(v) for v in window_size(args.scenario).split())
                                geometry = click_probe_region(x, y, width, height)
                                probe_before = out / "_click-before.ppm"
                                probe_after = out / "_click-after.ppm"

                                def probe(path: pathlib.Path) -> bool:
                                    result = sway.run([
                                        wayland.GRIM, "-o", OUTPUT, "-g", geometry,
                                        "-t", "ppm", str(path),
                                    ])
                                    return result.returncode == 0 and path.is_file()

                                before_bytes = log_size(app_log)
                                # Every press the window receives is logged in the capture
                                # phase (D234); that line is the receipt, not any log growth or
                                # pixel change (a PDF still painting produced both while its
                                # first click had been swallowed).
                                ack = "pointer  down " + ("right" if button == "3" else "left")
                                acked = log_count(app_log, ack)
                                home_before = None
                                if in_portal and (x, y) == ANCHORS.get("portal.home"):
                                    home_before = portal_region_state(PORTAL_BUTTON_REGION)
                                probe(probe_before)
                                run([xdotool, "mousedown", button])
                                time.sleep(0.1)
                                run([xdotool, "mouseup", button])
                                # A click that only moves the keyboard focus inside the editor
                                # changes neither the log nor necessarily a pixel; naming it here
                                # keeps it from paying the full delivery window.
                                focus_only = name.startswith(("refocus", "focus-editor"))
                                if in_portal or focus_only:
                                    settle_app(app_log)
                                    if in_portal and (x, y) == ANCHORS.get("portal.home"):
                                        # The first press on a newly mapped GTK dialog can be
                                        # swallowed (or only hover the row and show its tooltip,
                                        # which fooled the old pixel-diff receipt in context-print).
                                        # The Select button changing from greyed to dark is the
                                        # real receipt; its region does not include the pointer.
                                        def home_changed() -> bool:
                                            if home_before is None:
                                                return True
                                            current = portal_region_state(PORTAL_BUTTON_REGION)
                                            return current is not None and current != home_before

                                        if not wait_portal_region_change(
                                            PORTAL_BUTTON_REGION, home_before, 3.0
                                        ):
                                            for _ in range(2):
                                                if home_changed():
                                                    break
                                                print("retrying lost portal click:", name, flush=True)
                                                focus_portal_window()
                                                move(x, y)
                                                time.sleep(0.2 * PACE)
                                                run([xdotool, "mousedown", button])
                                                time.sleep(0.1)
                                                run([xdotool, "mouseup", button])
                                                settle_app(app_log)
                                                if wait_portal_region_change(
                                                    PORTAL_BUTTON_REGION, home_before, 3.0
                                                ):
                                                    break
                                            else:
                                                if not home_changed():
                                                    raise RuntimeError(
                                                        f"the portal Home click {name!r} did not "
                                                        f"change the chooser's Select button; "
                                                        f"see {out}"
                                                    )
                                    elif in_portal and (x, y) == ANCHORS.get("portal.select"):
                                        # The chooser's Select button closes the portal dialog;
                                        # retry a swallowed press until the window is gone.
                                        def closed() -> bool:
                                            return wait_portal_closed(4.0)

                                        if not closed():
                                            for _ in range(2):
                                                print("retrying lost portal click:", name, flush=True)
                                                focus_portal_window()
                                                move(x, y)
                                                time.sleep(0.2 * PACE)
                                                run([xdotool, "mousedown", button])
                                                time.sleep(0.1)
                                                run([xdotool, "mouseup", button])
                                                settle_app(app_log)
                                                if closed():
                                                    break
                                            else:
                                                raise RuntimeError(
                                                    f"the portal Select click {name!r} did not "
                                                    f"close the chooser; see {out}"
                                                )
                                else:
                                    # D234: a press that is merely late must not be repeated: a
                                    # second click toggles a menu shut, and that is how the
                                    # `print` scenario lost its File menu. Only a press that left
                                    # no trace at all is resent. The delivery window covers the
                                    # worst stall measured under four parallel shards (~10 s);
                                    # at 6 s `menu-settings` was resent and closed its own menu.
                                    if not wait_input(app_log, ack, acked, 15.0):
                                        print("retrying lost click:", name, flush=True)
                                        focus_app(run, xdotool, process.pid)
                                        move(x, y)
                                        run([xdotool, "mousedown", button])
                                        time.sleep(0.1)
                                        run([xdotool, "mouseup", button])
                                        wait_effect(
                                            app_log, before_bytes, probe_before, probe,
                                            probe_after, 15.0,
                                        )
                                    settle_app(app_log)
                                if (x, y) == ANCHORS.get("portal.select"):
                                    # The chooser's Select button closes the portal dialog; the
                                    # next scenario step talks to the app again (D358).
                                    in_portal = False
                                # D224: a right-click's popup paints a frame or two later, and at
                                # the batch pace the next row click used to arrive before it was
                                # there (one menu click went nowhere). Wait for the popup to
                                # actually change the pixels around the pointer, bounded.
                                if verb == "clickright" and probe_before.is_file():
                                    popup_deadline = time.monotonic() + 2.0
                                    while time.monotonic() < popup_deadline:
                                        if probe(probe_after) and pixels_differ(
                                            probe_before, probe_after
                                        ):
                                            break
                                        time.sleep(0.1)
                                probe_before.unlink(missing_ok=True)
                                probe_after.unlink(missing_ok=True)
                            elif verb in ("drag", "drag2"):
                                # `drag2` (slice 2) is button 2 with the same delivery care:
                                # a middle-press pan's receipt is `pointer  down middle`.
                                _, name, x1, y1, x2, y2 = action
                                button = "2" if verb == "drag2" else "1"
                                ack = "pointer  down " + ("middle" if verb == "drag2" else "left")
                                move(x1, y1)
                                press_acked = log_count(app_log, ack)
                                run([xdotool, "mousedown", button])
                                time.sleep(0.15)
                                # D234 for drags: a press that left no trace at all in the app
                                # log is resent once, as a lost click is. The first press of a
                                # session is sometimes swallowed (found on the PDF selection drag).
                                if not wait_input(app_log, ack, press_acked, 2.0):
                                    print("retrying lost press:", name, flush=True)
                                    run([xdotool, "mouseup", button])
                                    focus_app(run, xdotool, process.pid)
                                    move(x1, y1)
                                    run([xdotool, "mousedown", button])
                                    time.sleep(0.15)
                                # The press handler logs (tear-off, divider, canvas); let it run
                                # before the motion, or a busy UI thread sees no drag at all.
                                settle_app(app_log, timeout=1.5)
                                move((x1 + x2) // 2, (y1 + y2) // 2)
                                move(x2, y2)
                                time.sleep(0.15)
                                run([xdotool, "mouseup", button])
                                settle_app(app_log)
                            elif verb == "doubleclick":
                                # Two presses inside the double-click interval (D260: a property value).
                                _, name, x, y = action
                                move(x, y)
                                run([xdotool, "click", "--repeat", "2", "--delay", "90", "1"])
                                settle_app(app_log)
                            elif verb == "move":
                                # A hover: the pointer moves and nothing is pressed (D259).
                                _, name, x, y = action
                                move(x, y)
                                settle_app(app_log)
                            elif verb == "wheel":
                                _, name, x, y, count = action
                                move(x, y)
                                run([xdotool, "click", "--repeat", str(count), "--delay", "120", "5"])
                                settle_app(app_log)
                            elif verb == "wheelctrl":
                                # Slice 2: ctrl held across button-5 clicks (ctrl+wheel zoom).
                                # xdotool keydown delivery under Xwayland is unproven until
                                # the run (recorded in the slice-2 report).
                                _, name, x, y, count = action
                                move(x, y)
                                run([xdotool, "keydown", "ctrl"])
                                time.sleep(0.15)
                                run([xdotool, "click", "--repeat", str(count), "--delay", "120", "5"])
                                run([xdotool, "keyup", "ctrl"])
                                settle_app(app_log)
                            elif verb in ("keydown", "keyup"):
                                # Slice 2: one edge of a held chord (space across a drag).
                                _, name, chord = action
                                run([xdotool, verb, chord])
                                settle_app(app_log)
                            elif verb == "key":
                                _, name, chord = action
                                # D234: the window logs every keystroke it receives, on arrival.
                                # A key that is merely late must not be pressed twice: several
                                # bindings toggle a mode. Only a key the app never received is
                                # sent again, after the focus is put back on the window.
                                seen = log_count(app_log, "resolved ")
                                portal_before = None
                                if in_portal and chord == "ctrl+l":
                                    portal_before = portal_region_state(PORTAL_LOCATION_REGION)
                                elif in_portal and chord == "Return":
                                    portal_before = portal_return_state()
                                run([xdotool, "key", chord])
                                if in_portal:
                                    # This key went to the portal; it has no app receipt, so the
                                    # chooser's own pixels are the receipt: the location entry
                                    # opening after ctrl+l, and the Select button or listing
                                    # changing or the dialog closing after Return (D360).
                                    settle_app(app_log, timeout=2.0)
                                    if chord == "ctrl+l":
                                        def location_opened() -> bool:
                                            if portal_before is None:
                                                return True
                                            current = portal_region_state(PORTAL_LOCATION_REGION)
                                            return current is not None and current != portal_before

                                        if not wait_portal_region_change(
                                            PORTAL_LOCATION_REGION, portal_before, 5.0
                                        ):
                                            for _ in range(2):
                                                if location_opened():
                                                    break
                                                print("retrying lost portal key:", name, flush=True)
                                                focus_portal_window()
                                                time.sleep(0.2 * PACE)
                                                run([xdotool, "key", chord])
                                                settle_app(app_log, timeout=2.0)
                                                if wait_portal_region_change(
                                                    PORTAL_LOCATION_REGION, portal_before, 5.0
                                                ):
                                                    break
                                            else:
                                                if not location_opened():
                                                    raise RuntimeError(
                                                        f"the portal key {name!r} did not open "
                                                        f"the location entry; see {out}"
                                                    )
                                        # The entry is open; give GTK the moment to focus it so
                                        # the first typed character is not lost.
                                        time.sleep(0.3 * PACE)
                                    elif chord == "Return":
                                        def return_taken() -> bool:
                                            if not portal_windows():
                                                return True
                                            return portal_return_changed(portal_before)

                                        if not wait_portal_return(portal_before, 5.0):
                                            for _ in range(2):
                                                if return_taken():
                                                    break
                                                print("retrying lost portal key:", name, flush=True)
                                                focus_portal_window()
                                                time.sleep(0.2 * PACE)
                                                run([xdotool, "key", chord])
                                                settle_app(app_log, timeout=2.0)
                                                if wait_portal_return(portal_before, 5.0):
                                                    break
                                            else:
                                                if not return_taken():
                                                    raise RuntimeError(
                                                        f"the portal key {name!r} did not change "
                                                        f"the chooser; see {out}"
                                                    )
                                else:
                                    if not wait_input(app_log, "resolved ", seen, 6.0):
                                        print("retrying lost key:", name, flush=True)
                                        focus_app(run, xdotool, process.pid)
                                        run([xdotool, "key", chord])
                                        wait_input(app_log, "resolved ", seen, 6.0)
                                    settle_app(app_log, timeout=2.0)
                                if chord == "ctrl+alt+p" and gtk_portal_pid:
                                    # The GTK portal can miss the first FileChooser request right after it
                                    # registers. Check that it actually mapped a window before typing a path
                                    # into the note by mistake; retry once if it did not.
                                    def dialog_up():
                                        found = run([xdotool, "search", "--pid", str(gtk_portal_pid)])
                                        return bool(found.stdout.strip())
                                    if not wayland.wait_for(dialog_up, 20, "the portal dialog"):
                                        print("portal dialog did not map; pressing Print again", flush=True)
                                        run([xdotool, "key", chord])
                                        wayland.wait_for(dialog_up, 20, "the portal dialog after retry")
                                if chord == "ctrl+c" and xclip:
                                    def read_clipboard() -> str:
                                        deadline = time.monotonic() + 1.0
                                        while True:
                                            contents = run(
                                                [xclip, "-o", "-selection", "clipboard"]
                                            ).stdout
                                            if contents or time.monotonic() >= deadline:
                                                return contents
                                            time.sleep(0.1)

                                    contents = read_clipboard()
                                    if not contents:
                                        # Under a busy batch the key can arrive before the editor
                                        # owns the selection; press it once more, then read again.
                                        run([xdotool, "key", chord])
                                        settle_app(app_log)
                                        time.sleep(0.2 * PACE)
                                        contents = read_clipboard()
                                    clipboard.append(contents)
                                    print("clipboard:", repr(contents), flush=True)
                            elif verb == "type":
                                _, name, text = action
                                seen = log_count(app_log, "resolved ")
                                if in_portal:
                                    # Click the location entry explicitly before typing: the entry
                                    # can be visible before GTK has focused it, and a dropped portal
                                    # path then makes Return look lost. The portal has no app log for
                                    # its entry field. Clicking also focuses the chooser window. Read
                                    # the entry back through the clipboard (xclip, installed in CI):
                                    # under a stalled Xwayland the click or keys can be swallowed and
                                    # a partial path would leave Return looking lost with no way to
                                    # recover. Re-focus and retype until the whole path is in the
                                    # entry.
                                    def portal_entry_matches(contents: str) -> bool:
                                        return (
                                            contents.strip().rstrip("/")
                                            == text.strip().rstrip("/")
                                        )

                                    def read_portal_entry() -> str:
                                        deadline = time.monotonic() + 3.0
                                        contents = ""
                                        while True:
                                            contents = run(
                                                [xclip, "-o", "-selection", "clipboard"]
                                            ).stdout
                                            if portal_entry_matches(contents):
                                                return contents
                                            if time.monotonic() >= deadline:
                                                return contents
                                            time.sleep(0.1)

                                    last_entry = ""
                                    for _ in range(4):
                                        focus_portal_window()
                                        move(*PORTAL_LOCATION_ENTRY_POINT)
                                        run([xdotool, "click", "1"])
                                        time.sleep(0.2 * PACE)
                                        run([xdotool, "key", "ctrl+a"])
                                        run([xdotool, "type", "--delay", "60", "--", text])
                                        settle_app(app_log)
                                        if not xclip:
                                            break
                                        run([xdotool, "key", "ctrl+a"])
                                        time.sleep(0.15 * PACE)
                                        run([xdotool, "key", "ctrl+c"])
                                        last_entry = read_portal_entry()
                                        if portal_entry_matches(last_entry):
                                            # Collapse the verification selection so the entry is
                                            # left with the caret at the end as after typing.
                                            run([xdotool, "key", "End"])
                                            break
                                    else:
                                        raise RuntimeError(
                                            f"the portal destination {name!r} did not reach the "
                                            f"chooser's location entry (clipboard read {last_entry!r}); "
                                            f"see {out}"
                                        )
                                else:
                                    run([xdotool, "type", "--delay", "60", "--", text])
                                    # Typed characters are keystrokes too; the app logs each one.
                                    wait_input(app_log, "resolved ", seen, 6.0)
                                    settle_app(app_log)
                            elif verb == "clip":
                                _, name, mime, path = action
                                if not xclip:
                                    raise RuntimeError("the clip step needs xclip")
                                source = ROOT / path
                                data = source.read_bytes()
                                if mime == "UTF8_STRING":
                                    data = f"{source.as_uri()}\r\n".encode()
                                # xclip stays behind to answer requests, so its pipes are not kept.
                                subprocess.run([xclip, "-selection", "clipboard", "-t", mime],
                                               input=data, env=env, stdout=subprocess.DEVNULL,
                                               stderr=subprocess.DEVNULL, timeout=10, check=True)
                                time.sleep(0.3)
                            elif verb == "holds":
                                _, name, rel, text = action
                                wanted, text = holds_text(text)
                                deadline = time.monotonic() + 5
                                while True:
                                    held = (work_vault / rel).read_text(encoding="utf-8")
                                    if (text in held) == wanted:
                                        break
                                    if time.monotonic() > deadline:
                                        raise RuntimeError(f"{name}: {rel} is wrong about {text!r}: {held[:300]!r}")
                                    time.sleep(0.1)
                            elif verb == "changed":
                                _, name, wanted = action
                                deadline = time.monotonic() + 5
                                while (now := changed_files(vault_before, vault_files(work_vault))) != wanted:
                                    if time.monotonic() > deadline:
                                        raise RuntimeError(f"{name}: changed in the vault: {now}, wanted {wanted}")
                                    time.sleep(0.1)
                                print(f"vault {name}: changed {now or 'nothing'}", flush=True)
                            elif verb == "write":
                                # An external write while the app is open: the watcher reloads the note
                                # and the document goes into conflict (REQ-VLT-5).
                                _, name, rel, text = action
                                target = work_vault / rel
                                target.parent.mkdir(parents=True, exist_ok=True)
                                target.write_text(text, encoding="utf-8")
                                settle_app(app_log)
                            elif verb == "launch":
                                # D279: a second launch hands its request to the running instance and
                                # exits. Its own output is not the app under test; the primary logs.
                                _, name, paths = action
                                result = subprocess.run(
                                    [str(app), *paths, "--log-dir", str(app_log)],
                                    stdin=subprocess.DEVNULL,
                                    stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE,
                                    env=env,
                                    cwd=app_cwd,
                                    timeout=60,
                                )
                                if result.returncode != 0:
                                    raise RuntimeError(
                                        f"the second launch exited {result.returncode}: "
                                        f"{result.stderr.decode(errors='replace')}"
                                    )
                                settle_app(app_log)
                            elif verb == "waitwin":
                                # A portal chooser is another process's window: a fixed sleep typed
                                # the path into the app when it had not mapped (ninth gate). Wait for
                                # the GTK portal to own a *viewable* window (a window that exists but
                                # has not been mapped yet is not clickable), then give it the focus
                                # explicitly: under load the compositor's focus change lags behind
                                # the map, and the next `ctrl+l` then reaches the app instead of the
                                # chooser (the theme-portal failure in the 20261204-163903 gate).
                                _, name, seconds = action
                                in_portal = True
                                if gtk_portal_pid:
                                    def dialog_windows() -> list[str]:
                                        found = run([xdotool, "search", "--onlyvisible",
                                                     "--pid", str(gtk_portal_pid)])
                                        return found.stdout.split()

                                    if not wayland.wait_for(lambda: bool(dialog_windows()),
                                                            float(seconds), "the portal dialog"):
                                        raise RuntimeError(
                                            f"the portal dialog for {name} did not map; see {out}"
                                        )
                                    windows = dialog_windows()
                                    if windows:
                                        run([xdotool, "windowactivate", "--sync", windows[-1]])
                                        run([xdotool, "windowfocus", "--sync", windows[-1]])
                                        print(f"portal dialog {windows[-1]} focused", flush=True)
                                    settle_app(app_log)
                            elif verb == "wait":
                                _, name, seconds = action
                                # A scenario's wait is a chosen duration (a tooltip's 500 ms show),
                                # not mechanical overhead: PACE must not shorten it (D222).
                                time.sleep(float(seconds))
                            elif verb == "waitlog":
                                # A work whose duration depends on the machine (OCR loads two model
                                # files and runs) must not be raced by a fixed sleep: poll the app
                                # log for the marker the Rust suite asserts anyway.
                                _, name, marker, timeout = action
                                # An app-side marker means the chooser is done and the app owns the
                                # pointer/keyboard again (D358).
                                in_portal = False
                                deadline = time.monotonic() + timeout
                                while True:
                                    check_deadline()
                                    text = "".join(
                                        entry.read_text(encoding="utf-8", errors="replace")
                                        for entry in app_log.glob("*.log")
                                    )
                                    if marker in text:
                                        break
                                    if time.monotonic() >= deadline:
                                        raise RuntimeError(
                                            f"{marker!r} did not appear in the app log within "
                                            f"{timeout:.0f}s"
                                        )
                                    time.sleep(0.2)
                                settle_app(app_log)
                            action_seconds = time.perf_counter() - action_started
                            shot_started = time.perf_counter()
                            shot(name, verb != "wait")
                            record_action(verb, name, action_seconds,
                                          time.perf_counter() - shot_started)
                        if args.scenario == "loose-file":
                            # REQ-WIN-12: the edit was written back to the loose file, and the
                            # folder gained no `.regolith` (no session, index or layout was made).
                            loose = scratch_dir / "loose"
                            if (loose / ".regolith").exists():
                                raise RuntimeError("a loose file created a .regolith folder")
                            saved = (loose / "one-off.md").read_text(encoding="utf-8")
                            if "EDITED" not in saved:
                                raise RuntimeError(
                                    f"the edit was not saved into the loose file: {saved!r}"
                                )
                            (out / "saved-loose.md").write_text(saved, encoding="utf-8")
                        if args.scenario in ("pdf-edit", "pdf-form"):
                            # Item 17 / D170: keep the file the app actually wrote, not just a screenshot.
                            # D358: copies are written beside the original, so search the tree.
                            name = "pages-edited.pdf" if args.scenario == "pdf-edit" else "form-edited.pdf"
                            edited = next(iter(work_vault.rglob(name)), None)
                            if edited is None or not edited.is_file():
                                raise RuntimeError("the app did not write the edited PDF copy")
                            data = edited.read_bytes()
                            if not data.startswith(b"%PDF-"):
                                raise RuntimeError("the edited copy is not a PDF")
                            (out / name).write_bytes(data)
                            print(f"edited PDF: {len(data)} bytes, header {data[:8]!r}", flush=True)
                        if args.scenario == "image-editor":
                            # D148: keep the actual JPEG XL file the app wrote, not just a screenshot.
                            # D358: copies are written beside the original, so search the tree.
                            jxls = list(work_vault.rglob("*-edited.jxl"))
                            if not jxls:
                                raise RuntimeError("the app did not write a JPEG XL copy")
                            jxl_data = jxls[0].read_bytes()
                            if not (jxl_data.startswith(b"\xff\x0a") or jxl_data[4:8] == b"JXL "):
                                raise RuntimeError(f"the copy is not JPEG XL: {jxl_data[:8]!r}")
                            (out / jxls[0].name).write_bytes(jxl_data)
                            print(f"JPEG XL: {jxls[0].name}, {len(jxl_data)} bytes", flush=True)
                        if args.scenario in ("formatting", "properties"):
                            # D292 (F1/F2): keep the file the app actually wrote, like
                            # loose-file/pdf-edit above; the scratch vault is deleted, so a
                            # log marker alone was the only disk evidence until now.
                            rel = ("notes/Tables.md" if args.scenario == "formatting"
                                   else "Welcome.md")
                            saved = (work_vault / rel).read_text(encoding="utf-8")
                            pristine = (vault / rel).read_text(encoding="utf-8")
                            if saved == pristine:
                                raise RuntimeError(
                                    f"the {args.scenario} edit was not saved into {rel}")
                            (out / f"saved-{pathlib.Path(rel).name}").write_text(
                                saved, encoding="utf-8")
                        if args.scenario == "canvas-create":
                            # Canvas C4: keep BOTH boards the prompt created. Canvas.canvas is
                            # the empty board the atomic create wrote (closed untouched, so its
                            # bytes are the create's own); Created board.canvas carries the
                            # picker and dragged file cards the Rust suite reads back.
                            for board in ("Canvas.canvas", "Created board.canvas"):
                                saved = (work_vault / board).read_text(encoding="utf-8")
                                (out / f"saved-{board}").write_text(saved, encoding="utf-8")
                        if args.scenario in ("canvas-file", "canvas-face", "canvas-wheel", "canvas-viewport", "canvas-edges", "canvas-groups", "canvas-group-bg", "canvas-link", "canvas-colours", "canvas-export", "canvas-locate"):
                            # Canvas C2 (D292 pattern): keep the board the app actually
                            # wrote, like formatting/properties above; the Rust suite asserts
                            # node a's text is "Rewritten card" (canvas-file) / the checkbox
                            # flip and untouched tall+block texts (canvas-face) / unchanged
                            # node rects after pan+zoom (canvas-wheel) / moved and resized
                            # rects at 125 % zoom (canvas-viewport) in this copy.
                            board_name = {"canvas-file": "Board.canvas",
                                          "canvas-wheel": "Board.canvas",
                                          "canvas-viewport": "Board.canvas",
                                          "canvas-edges": "Board.canvas",
                                          "canvas-groups": "Board.canvas",
                                          "canvas-group-bg": "Board.canvas",
                                          "canvas-link": "Board.canvas",
                                          "canvas-colours": "Board.canvas",
                                          "canvas-export": "Board.canvas",
                                          "canvas-locate": "Board.canvas"}.get(
                                              args.scenario, "FaceProof.canvas")
                            saved = (work_vault / board_name).read_text(encoding="utf-8")
                            (out / f"saved-{board_name}").write_text(saved, encoding="utf-8")
                            if args.scenario == "canvas-export":
                                # D339: the exported PNG beside the board, byte-copied for
                                # the Rust suite's magic/IHDR asserts.
                                png = work_vault / "Board.png"
                                (out / "saved-Board.png").write_bytes(png.read_bytes())
                    finally:
                        teardown_started = time.perf_counter()
                        if process.poll() is None:
                            stop_processes([process])
                        wait_window_gone(run, xdotool, process.pid)
                        timing("teardown", time.perf_counter() - teardown_started)
                finally:
                    stop_processes(portal_processes)
    finally:
        wayland.sway_config = original_config

    (out / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    if TIMINGS is not None:
        TIMINGS["total"] = round(time.monotonic() - TIMINGS["started"], 3)
        phases = TIMINGS["phases"]
        actions_total = round(sum(a["seconds"] for a in TIMINGS["actions"]), 3)
        TIMINGS["actions_total"] = actions_total
        TIMINGS["slowest_actions"] = sorted(
            TIMINGS["actions"], key=lambda a: -(a["seconds"] + a["shot_seconds"])
        )[:5]
        startup = (phases.get("sway_start", 0.0) + phases.get("app_start", 0.0)
                   + phases.get("app_ready", 0.0))
        other = (TIMINGS["total"] - startup - phases.get("vault_copy", 0.0)
                 - phases.get("shot", 0.0) - actions_total
                 - phases.get("teardown", 0.0))
        TIMINGS["startup_total"] = round(startup, 3)
        TIMINGS["other"] = round(other, 3)
        (out / "timings.json").write_text(json.dumps(TIMINGS, indent=2), encoding="utf-8")
        processes = ", ".join(f"{name} {count}"
                              for name, count in sorted(TIMINGS["processes"].items()))
        print(
            f"timing {args.scenario}: total {TIMINGS['total']:.1f} s = "
            f"startup {startup:.1f} (sway {phases.get('sway_start', 0.0):.1f}, "
            f"app {phases.get('app_start', 0.0):.1f}, ready {phases.get('app_ready', 0.0):.1f}) + "
            f"vault {phases.get('vault_copy', 0.0):.1f} + "
            f"actions {actions_total:.1f} ({len(TIMINGS['actions'])}) + "
            f"shots {phases.get('shot', 0.0):.1f} ({len(manifest)}) + "
            f"teardown {phases.get('teardown', 0.0):.1f} + other {other:.1f}; "
            f"children: {processes}",
            flush=True,
        )
        for slow in TIMINGS["slowest_actions"][:3]:
            print(
                f"timing {args.scenario}: slowest {slow['verb']} {slow['name']}: "
                f"action {slow['seconds']:.2f} s + shot {slow['shot_seconds']:.2f} s",
                flush=True,
            )
    return {"manifest": manifest, "display": display, "out": str(out), "dest": str(dest)}


def run_all(args) -> int:
    """One Python process, one sway/Xwayland session, one app process per scenario. Each scenario
    gets a fresh vault and state directory, so the assertions see exactly what a single run would
    produce without paying for a fresh compositor and display probe on every test.

    With `--shards N --shard I` this is one of N such processes, each with its own sway seat and
    its own disjoint slice of the scenarios (D221)."""
    global BATCH, PACE, CURRENT_SCENARIO, SCENARIO_DEADLINE, SCENARIO_BUDGET
    PACE = args.pace
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    wanted = args.scenarios.split(",") if args.scenarios else sorted(SCENARIOS)
    shards = getattr(args, "shards", 1) or 1
    index = getattr(args, "shard", 0) or 0
    # A scenario's action count predicts its run time (r = 0.97 over a full run), so it is the
    # cost the shards are balanced by; unknown names fall back to zero.
    costs = {name: len(SCENARIOS[name]) for name in wanted if name in SCENARIOS}
    names = shard_names(wanted, shards, index, costs)
    SCENARIO_BUDGET = getattr(args, "scenario_budget", 240.0)
    if not names:
        print(f"shard {index}: nothing to run (fewer scenarios than shards)", flush=True)
        return 0
    with tempfile.TemporaryDirectory(prefix="regolith-x11-batch-", dir=TMP_ROOT) as scratch:
        scratch_dir = pathlib.Path(scratch)
        sway_bin = wayland.find_tool("SWAY_BIN", "sway", wayland.LOCAL_SWAY)
        wayland.SWAYMSG = wayland.find_tool("SWAYMSG_BIN", "swaymsg", wayland.LOCAL_SWAY.with_name("swaymsg"))
        wayland.GRIM = wayland.find_tool("GRIM_BIN", "grim")
        xdotool = wayland.find_tool("XDOTOOL_BIN", "xdotool")
        identify = wayland.find_tool("IDENTIFY_BIN", "identify")
        graphicsmagick = wayland.find_tool("GM_BIN", "gm")
        xclip = wayland.find_tool("XCLIP_BIN", "xclip")
        if not all((sway_bin, wayland.SWAYMSG, wayland.GRIM, xdotool)):
            raise RuntimeError("missing sway, swaymsg, grim or xdotool; see --help")
        base = pathlib.Path(args.out).resolve()
        base.mkdir(parents=True, exist_ok=True)
        original_config = wayland.sway_config
        wayland.sway_config = sway_config
        try:
            with contextlib.ExitStack() as stack:
                log_name = "sway.log" if index == 0 else f"sway-{index}.log"
                sway = stack.enter_context(wayland.HeadlessSway(
                    sway_bin, scratch_dir / "runtime", base, log_name))
                display = session_display(sway, xdotool)
                print(f"Xwayland display: {display}"
                      + (f" (shard {index + 1}/{shards})" if shards > 1 else ""), flush=True)
                count_children(sway)
                BATCH = {"scratch": scratch_dir, "sway": sway, "display": display,
                         "xdotool": xdotool, "identify": identify, "gm": graphicsmagick,
                         "xclip": xclip}
                failed: list[str] = []
                try:
                    for i, scenario in enumerate(names, 1):
                        one = copy.copy(args)
                        one.scenario = scenario
                        # `--all` always uses the per-scenario sibling, even for a one-name
                        # subset, so a single failed scenario can be re-run alone and the Rust
                        # assertions find the same paths the full suite reads.
                        one.out = str(out_for(scenario, str(base), True))
                        one.portal = args.portal
                        if scenario in ("print", "print-pdf", "context-print"):
                            one.dest = str(pathlib.Path(one.out) / "print-dest")
                        elif scenario == "vault-portal":
                            one.dest = str(pathlib.Path(one.out) / "vault-portal-dest")
                        elif scenario == "picker-portal":
                            one.dest = str(pathlib.Path(one.out) / "picker-portal-dest")
                        elif scenario == "theme-portal":
                            one.dest = str(pathlib.Path(one.out) / "theme-dest")
                        print(f"=== scenario {i}/{len(names)}: {scenario}"
                              + (f" (shard {index + 1}/{shards})" if shards > 1 else "")
                              + " ===", flush=True)
                        CURRENT_SCENARIO = scenario
                        SCENARIO_DEADLINE = time.monotonic() + SCENARIO_BUDGET
                        started = time.monotonic()
                        (pathlib.Path(one.out) / "FAILED").unlink(missing_ok=True)
                        try:
                            run_capture(one)
                        except Exception as error:
                            # The others still run (D360): one failure used to end the shard, and the
                            # rest of its scenarios were never seen.
                            failed.append(f"scenario {scenario!r} failed after "
                                          f"{time.monotonic() - started:.1f} s: {error}")
                            print(f"x11_capture: {failed[-1]}", flush=True)
                            # The Rust suite reads this and fails the tests of this scenario.
                            folder = pathlib.Path(one.out)
                            folder.mkdir(parents=True, exist_ok=True)
                            (folder / "FAILED").write_text(failed[-1], encoding="utf-8")
                            if sway.process.poll() is not None:
                                raise RuntimeError(
                                    "the compositor stopped; the scenarios after "
                                    f"{scenario!r} did not run") from error
                            continue
                        finally:
                            CURRENT_SCENARIO = None
                            SCENARIO_DEADLINE = None
                        print(f"=== scenario {scenario} done in "
                              f"{time.monotonic() - started:.1f} s ===", flush=True)
                    if failed:
                        raise RuntimeError(f"{len(failed)} of {len(names)} scenarios failed:\n"
                                           + "\n".join(failed))
                finally:
                    BATCH = None
        finally:
            wayland.sway_config = original_config
    return 0


def print_steps(names: list[str] | None = None) -> int:
    """Print every scenario's resolved steps, one line each (D249). The output is the migration's
    proof: the same lines before and after a numeric step becomes an anchored one."""
    for scenario in names or list(SCENARIOS):
        for action in SCENARIOS[scenario]:
            print(f"{scenario}\t{parse_action(action)!r}")
    return 0


def sweep_dest(dest: pathlib.Path) -> None:
    """Empty the destination of an earlier run. A folder this harness did not name is never emptied: with
    `--dest` it can be anyone's (D360)."""
    if dest.exists() and any(dest.iterdir()):
        if not dest.name.endswith("-dest"):
            raise ValueError(f"--dest {dest} is not empty; name a new or empty folder")
        shutil.rmtree(dest)
    dest.mkdir(parents=True, exist_ok=True)


def update_references(args) -> int:
    """Run the reference scenarios in one session and copy each capture to its reference (D262)."""
    import compare_references

    out = pathlib.Path(args.out or (TMP_ROOT / "reference-captures" / "x11-screenshots"))
    scenarios = sorted({s for s, _ in compare_references.REFERENCES.values()})
    # Only the captures of an earlier run go. The folder around them can hold anything: deleting it whole
    # cost a folder of audit reports (D360).
    for scenario in scenarios:
        shutil.rmtree(out.parent / f"x11-screenshots-{scenario}", ignore_errors=True)
    out.parent.mkdir(parents=True, exist_ok=True)
    args.out = str(out)
    args.all = True
    args.scenarios = ",".join(scenarios)
    try:
        run_all(args)
    except (RuntimeError, ValueError) as error:
        print(f"x11_capture: {error}", file=sys.stderr)
        return 1
    compare_references.REFERENCE_DIR.mkdir(parents=True, exist_ok=True)
    for name, (scenario, file) in sorted(compare_references.REFERENCES.items()):
        capture = out.parent / f"x11-screenshots-{scenario}" / file
        if not capture.is_file():
            print(f"x11_capture: the {name} capture is missing: {capture}", file=sys.stderr)
            return 1
        shutil.copy(capture, compare_references.REFERENCE_DIR / f"{name}.png")
        print(f"reference {name} <- {capture}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=None,
                        help="directory for PNGs, logs and manifest.json (not needed with "
                             "--print-steps)")
    parser.add_argument("--vault", default=str(ROOT / "test_vaults" / "test_vault_primary"))
    parser.add_argument("--app", default=str(ROOT / "target/debug/regolith"))
    parser.add_argument("--app-cwd", default=None,
                        help="folder the app (and a second launch) runs in; default is the "
                             "harness's own folder. The release smoke passes an empty folder "
                             "outside the repository and install directory")
    parser.add_argument("--scenario", default="appearance-all", choices=sorted(SCENARIOS))
    parser.add_argument("--all", action="store_true",
                        help="run every scenario in one sway session instead of one process each "
                             "(with --shards, in N parallel sway sessions)")
    parser.add_argument("--scenarios", default=None,
                        help="comma-separated scenario names for --all (default: all scenarios)")
    parser.add_argument("--settle", type=float, default=1.0)
    parser.add_argument("--pace", type=float, default=1.0,
                        help="scale mechanical interaction sleeps (pointer motion, click edges); "
                             "a scenario's `wait` durations are not scaled; batch runs use 0.25")
    parser.add_argument("--shards", type=int, default=1,
                        help="split --all into N parallel processes, each with its own sway "
                             "seat and a disjoint slice of the scenarios (D221)")
    parser.add_argument("--shard", type=int, default=0,
                        help="which of --shards this process is, 0-based")
    parser.add_argument("--scenario-budget", type=float, default=240.0,
                        help="seconds a single scenario may run before it fails by name "
                             "(default: 240)")
    parser.add_argument("--pdfium", default=os.environ.get("REGOLITH_PDFIUM"),
                        help="path to libpdfium.so; also seeds the saved PDF tab")
    parser.add_argument("--portal", action="store_true",
                        help="start a private D-Bus session and the XDG portals (needed for print)")
    parser.add_argument("--dest", default=None,
                        help=f"folder for the print scenario's PDF (default: {TMP_ROOT}/print-dest)")
    parser.add_argument("--update-references", action="store_true",
                        help="run the six reference scenarios and copy their captures into "
                             "fixtures/visual-reference/x11/ (D262); name the change that moved them "
                             "in the version changelog")
    parser.add_argument("--print-steps", action="store_true",
                        help="print each scenario's resolved pointer steps and exit (D249)")
    args = parser.parse_args()
    if args.print_steps:
        return print_steps(sorted(args.scenarios.split(",")) if args.scenarios else None)
    if args.update_references:
        return update_references(args)
    if args.out is None:
        parser.error("--out is required unless --print-steps is given")
    if not args.all and (args.shards != 1 or args.shard != 0):
        print("x11_capture: --shards/--shard only apply to --all", file=sys.stderr)
        return 2
    try:
        if args.all:
            run_all(args)
        else:
            run_capture(args)
    except (RuntimeError, ValueError) as error:
        print(f"x11_capture: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
