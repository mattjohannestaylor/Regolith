#!/usr/bin/env python3
"""Drive the real Regolith window with a mouse in a Podman container (D137, D138).

A container gets no host pointer: Podman has to be given `/dev/input/*` or `/dev/uinput`
explicitly, and no Wayland protocol lets one compositor inject input into another
compositor's seat. The portable route inside a nested session is X11's XTEST extension:
sway's Xwayland maps XTEST events onto its seat, and GPUI's X11 backend listens for XI2
events on all device groups, so `xdotool` clicks and keys reach the actual window.

Run sway with Xwayland **enabled** (unlike `wayland_capture.py`, which disables it), launch
the app with `DISPLAY` set and `WAYLAND_DISPLAY` removed so GPUI picks its X11 backend, and
capture the sway output with grim. Scratch files live in `/workspace/tmp`, never `/tmp`
(AGENTS.md rule 12). Nothing is installed system-wide and the repository's vault is copied.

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
import json
import os
import re
import select
import signal
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
from contextlib import nullcontext

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import wayland_capture as wayland

ROOT = pathlib.Path(__file__).resolve().parent.parent
TMP_ROOT = pathlib.Path(os.environ.get("REGOLITH_TMP", "/workspace/tmp"))
OUTPUT = "HEADLESS-1"
SIZE = "1280 720"
# Every scenario starts on the same note. The source vault's layout file is mutable test state,
# so it must not decide what the capture opens (D193).
STARTUP_LAYOUT = (
    "# Regolith window layout. Written by the application.\n\n"
    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n'
    '[[node]]\nkind = "leaf"\nactive = 0\n\n'
    '[[tab]]\npath = "blocks/Rich blocks.md"\nmode = "live"\n'
    'selections = "0:0"\nscroll = 0.0\nfolds = ""\n'
)

# In --all mode one sway/Xwayland session is shared by every scenario; each scenario still gets its
# own app process, vault copy and state directory, so no scenario can see another's changes.
BATCH = None
PACE = 1.0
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


def app_ready(app_log: pathlib.Path) -> bool:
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
        except OSError:
            pass
    return False


def focus_app(run, xdotool: str, pid: int) -> None:
    """A previous scenario's window can still own the X focus when the next app maps. Give the
    fresh app's window focus explicitly before sending any clicks or keys (D187)."""
    found = run([xdotool, "search", "--pid", str(pid)]).stdout.split()
    if found:
        run([xdotool, "windowactivate", "--sync", found[-1]])
        run([xdotool, "windowfocus", "--sync", found[-1]])
        # Xwayland reports the focus before GPUI has handled it; a key sent in that gap is lost.
        time.sleep(0.15 * PACE)


def wait_window_gone(run, xdotool: str, pid: int, timeout: float = 3.0) -> None:
    """Do not start the next scenario while the previous app's window is still mapped."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not run([xdotool, "search", "--pid", str(pid)]).stdout.strip():
            return
        time.sleep(0.1)


def out_for(scenario: str, base: str, many: bool) -> pathlib.Path:
    """Where a scenario's PNGs and app log go. Keep the historical single-run layout, and the
    `x11-screenshots-<scenario>` siblings the Rust assertions already read in batch mode."""
    base = pathlib.Path(base)
    if not many:
        return base
    return base.with_name(f"x11-screenshots-{scenario}")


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
    window maps, so a solid-colour capture means nothing drew."""
    return "xwayland enable\noutput HEADLESS-1 mode 1280x720\n"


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


def parse_action(action: str) -> tuple:
    """Parse `click:X,Y`, `clickright:X,Y`, `drag:X1,Y1,X2,Y2`, `wheel:X,Y,N`, `key:CHORD`,
    `type:TEXT`, `wait:SECONDS`, `waitlog:MARKER|TIMEOUT`, `waitwin:NAME|TIMEOUT`,
    `write:PATH|TEXT`, and the D249 anchored forms `click:@NAME~DX,DY`, `drag:@A>@B` and
    `wheel:@NAME,N`.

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
    if verb == "waitlog":
        # `waitlog:MARKER|TIMEOUT=NAME`: the marker is literal text the app logged; the timeout in
        # seconds is optional and defaults to a minute.
        payload, _, name = rest.rpartition("=")
        if "|" in payload:
            marker, _, seconds = payload.rpartition("|")
        else:
            marker, seconds = payload, "60"
        return ("waitlog", name, marker, float(seconds))
    payload, sep, name = rest.partition("=")
    if not sep:
        name = action.replace(":", "-").replace(",", "-")
    if verb in ("click", "clickright"):
        if payload.startswith("@"):
            x, y = anchor_point(payload)
        else:
            x, y = (int(v) for v in payload.split(","))
        return (verb, name, x, y)
    if verb == "drag":
        if payload.startswith("@"):
            start, _, end = payload.partition(">")
            if not end:
                raise ValueError(f"drag needs @START>@END: {action!r}")
            x1, y1 = anchor_point(start)
            x2, y2 = anchor_point(end)
        else:
            x1, y1, x2, y2 = (int(v) for v in payload.split(","))
        return (verb, name, x1, y1, x2, y2)
    if verb == "wheel":
        if payload.startswith("@"):
            point, _, count = payload.rpartition(",")
            x, y = anchor_point(point)
        else:
            x, y, count = (int(v) for v in payload.split(","))
        return (verb, name, x, y, int(count))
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


def scenario_actions(scenario: str, dest: pathlib.Path) -> list[tuple]:
    """Build a scenario's actions, substituting the print destination into `type:{dest}/`."""
    return [parse_action(action.replace("{dest}", str(dest))) for action in SCENARIOS[scenario]]


def display_answers(run, xdotool: str, display: str) -> bool:
    """Does this display answer with the headless output's geometry?"""
    try:
        # A display left over from another session can hang instead of answering;
        # skip it rather than aborting the whole capture with TimeoutExpired.
        result = run([xdotool, "getdisplaygeometry"], env={"DISPLAY": display})
    except subprocess.TimeoutExpired:
        print(f"display {display} did not answer geometry probe, skipping", flush=True)
        return False
    return result.returncode == 0 and result.stdout.strip() == SIZE


def size_displays(run, xdotool: str) -> list[str]:
    """Every display that currently answers with this session's headless geometry."""
    return [f":{number}" for number in range(10)
            if display_answers(run, xdotool, f":{number}")]


def xwayland_display(run, xdotool: str) -> str | None:
    """sway's Xwayland asks the kernel for a free display. Probe the candidates with xdotool
    and take the one with the headless output's geometry; :0 and :1 may already be taken by
    the host's KDE session and visible through the shared network namespace."""
    # Stops at the first match: a probe of a dead display can burn its whole timeout.
    for number in range(10):
        display = f":{number}"
        if display_answers(run, xdotool, display):
            return display
    return None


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


def claim_display(run, xdotool: str, before: list[str], claimed: list[str],
                  timeout: float = 20.0) -> str:
    """The display this shard's Xwayland just opened (D221).

    Xwayland takes the first free display number, so with several shards starting at once the
    geometry probe alone cannot tell whose display answered. A display that already answered
    before this shard's sway started, or that another live shard has claimed, is not ours."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        for number in range(10):
            display = f":{number}"
            if display in before or display in claimed:
                continue
            if display_answers(run, xdotool, display):
                return display
        time.sleep(0.2)
    raise RuntimeError(
        "this shard's Xwayland never answered with the headless geometry; "
        f"displays taken before it started: {before}, claimed by other shards: {claimed}")


def read_claimed_displays(path: pathlib.Path) -> list[str]:
    if not path.is_file():
        return []
    return [line.strip() for line in path.read_text(encoding="utf-8").split() if line.strip()]


def write_claimed_displays(path: pathlib.Path, displays: list[str]) -> None:
    # Rewritten rather than appended so a crashed shard's claim is pruned by the next one.
    path.write_text("".join(f"{display}\n" for display in sorted(set(displays))),
                    encoding="utf-8")


@contextlib.contextmanager
def display_lock(path: pathlib.Path):
    """Serialise the sway start and display probe across shards (D221).

    Only this short window is locked: the shards' scenarios then run in parallel. Without it two
    shards can probe the same newly opened display and one clicks into the other's window."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(lock, fcntl.LOCK_UN)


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
}


def recent_lines(scenario: str, scratch: pathlib.Path, work_vault: pathlib.Path) -> list[str] | None:
    """The `recent.txt` a scenario starts with (D251), or None for none. Paths point into the
    scenario's scratch folder; a missing folder is never created."""
    missing = scratch / f"missing-vault-{scenario}"
    if scenario == "picker-recent":
        # The newest entry is gone, so the next one, the work vault, must reopen.
        return [f"2026-12-03T09:00:00\t{missing}", f"2026-12-02T09:00:00\t{work_vault}"]
    if scenario == "picker-choose":
        return [f"2026-11-28T10:00:00\t{missing}"]
    if scenario in ("vault-recent-menu", "vault-switch"):
        other = scratch / f"vault-b-{scenario}"
        other.mkdir(parents=True, exist_ok=True)
        (other / "Other.md").write_text("# Other vault\n\nA second vault.\n", encoding="utf-8")
        return [f"2026-12-03T09:00:00\t{other}"]
    return None


# D249: every screen point the scenarios use, by name, at the 1280x720 harness window.
# Measure from a capture of the named state. Comment = what is under the point.
ANCHORS: dict[str, tuple[int, int]] = {
    "tb.undo": (20, 127),  # format-undo (click 20,127)
    "tb.redo": (43, 127),  # format-redo (click 43,127)
    "tb.clear": (66, 127),  # format-clear (click 66,127)
    "tb.bold": (90, 127),  # format-bold (click 90,127)
    "tb.italic": (113, 127),  # format-italic (click 113,127)
    "tb.strike": (136, 127),  # format-strike (click 136,127)
    "tb.underline": (159, 127),  # format-underline (click 159,127)
    "tb.highlight": (182, 127),  # format-highlight (click 182,127)
    "tb.code": (205, 127),  # format-code (click 205,127)
    "tb.fence": (228, 127),  # format-fence (click 228,127)
    "tb.math": (251, 127),  # format-math (click 251,127)
    "tb.math_block": (274, 127),  # format-math-block (click 274,127)
    "tb.link": (297, 127),  # format-link (click 297,127)
    "tb.wikilink": (320, 127),  # format-wikilink (click 320,127)
    "tb.image": (343, 127),  # format-image (click 343,127)
    "tb.footnote": (366, 127),  # format-footnote (click 366,127)
    "tb.h1": (390, 127),  # format-h1 (click 390,127)
    "tb.h2": (413, 127),  # format-h2 (click 413,127)
    "tb.h3": (436, 127),  # format-h3 (click 436,127)
    "tb.h4": (459, 127),  # format-h4 (click 459,127)
    "tb.h5": (482, 127),  # format-h5 (click 482,127)
    "tb.h6": (505, 127),  # format-h6 (click 505,127)
    "tb.paragraph": (528, 127),  # format-paragraph (click 528,127)
    "tb.bullet": (552, 127),  # format-bullet (click 552,127)
    "tb.numbered": (575, 127),  # format-numbered (click 575,127)
    "tb.task": (598, 127),  # format-task (click 598,127)
    "tb.quote": (621, 127),  # format-quote (click 621,127)
    "tb.callout": (644, 127),  # format-callout (click 644,127)
    "tb.divider": (667, 127),  # format-divider (click 667,127)
    "tb.indent": (690, 127),  # format-indent (click 690,127)
    "tb.outdent": (713, 127),  # format-outdent (click 713,127)
    "tb.table": (737, 127),  # format-table (click 737,127)
    "tb.table_row_above": (760, 127),  # format-table-row-above (click 760,127)
    "tb.table_row_below": (783, 127),  # format-table-row-below (click 783,127)
    "tb.table_col_left": (806, 127),  # format-table-col-left (click 806,127)
    "tb.table_col_right": (829, 127),  # format-table-col-right (click 829,127)
    "tb.table_delete_row": (852, 127),  # format-table-delete-row (click 852,127)
    "tb.table_delete_col": (875, 127),  # format-table-delete-col (click 875,127)
    "tb.convert_table": (898, 127),  # format-convert-table (click 898,127)
    "tb.table_move_row_up": (921, 127),  # format-table-move-row-up (click 921,127)
    "tb.table_move_row_down": (944, 127),  # format-table-move-row-down (click 944,127)
    "tb.table_move_col_left": (967, 127),  # format-table-move-col-left (click 967,127)
    "tb.table_move_col_right": (990, 127),  # format-table-move-col-right (click 990,127)
    "tb.table_align_none": (1013, 127),  # format-table-align-none (click 1013,127)
    "tb.table_align_left": (1036, 127),  # format-table-align-left (click 1036,127)
    "tb.table_align_center": (1059, 127),  # format-table-align-center (click 1059,127)
    "tb.table_align_right": (1082, 127),  # format-table-align-right (click 1082,127)
    "tb.table_sort_asc": (1105, 127),  # format-table-sort-asc (click 1105,127)
    "tb.table_sort_desc": (1128, 127),  # format-table-sort-desc (click 1128,127)
    "tb.table_format": (1151, 127),  # format-table-format (click 1151,127)
    "tb.block.chart": (1175, 127),  # block-chart (click 1175,127)
    "tb.block.query": (1198, 127),  # block-query (click 1198,127)
    "tb.block.svg": (1221, 127),  # block-svg (click 1221,127)
    "tb.block.html": (1244, 127),  # block-html (click 1244,127)
    "tb.date": (1267, 127),  # format-date (click 1267,127)
    "menu.note": (238, 41),  # menu title, CommitMono (D253)
    "menurow.note.history": (288, 69),  # note-history (click 288,69)
    "menurow.note.properties": (288, 217),  # note-properties (click 288,217)
    "menu.settings": (397, 41),  # menu title, CommitMono (D253)
    "menurow.settings.page": (436, 69),  # settings-page (click 436,69)
    "menu.edit": (106, 41),  # menu title, CommitMono (D253)
    "menurow.edit.formatting": (130, 180),  # edit-formatting (click 130,180)
    "menu.file": (41, 41),  # menu title, CommitMono (D253)
    "menurow.file.new_tab": (78, 69),  # file-new-tab (click 78,69)
    "menu.view": (172, 41),  # menu title, CommitMono (D253)
    "menurow.view.bases": (214, 325),  # view-bases (click 214,325)
    "menurow.note.templates": (288, 180),  # note-templates (click 288,180)
    "menurow.note.monthly": (288, 328),  # note-monthly (click 288,328)
    "menurow.file.save": (78, 106),  # file-save (click 78,106)
    "menurow.file.close_tab": (78, 180),  # file-close-tab (click 78,180)
    "side.outline.row": (1100, 213),  # menu-copy-link (clickright 1100,213)
    "menurow.context.copy_link": (930, 360),  # copy-link (click 930,360)
    "menurow.context.reveal": (930, 430),  # reveal (click 930,430)
    "menurow.context.insert_link": (930, 464),  # insert-link (click 930,464)
    "menurow.context.copy_heading": (930, 601),  # copy-heading (click 930,601)
    "menurow.context.open_tab": (930, 263),  # open-note-tab (click 930,263)
    "menurow.context.fold": (930, 498),  # fold-heading (click 930,498)
    "menurow.context.history": (930, 637),  # history (click 930,637)
    "side.outline.row.2": (1100, 194),  # menu-jump (clickright 1100,194)
    "menurow.context.jump": (930, 211),  # context-jump (click 930,211)
    "menurow.context.split_right": (930, 277),  # context-split-right (click 930,277)
    "menurow.context.split_below": (930, 310),  # context-split-below (click 930,310)
    "menurow.context.rename": (930, 508),  # context-rename (click 930,508)
    "menurow.context.trash": (930, 640),  # context-trash-note (click 930,640)
    "menurow.edit.search": (130, 110),  # edit-search (click 130,110)
    "ovl.refocus": (400, 300),  # refocus-search (click 400,300)
    "menurow.view.graph": (214, 73),  # view-graph (click 214,73)
    "menurow.view.split_down": (214, 143),  # view-split-down (click 214,143)
    "menurow.note.today": (288, 254),  # note-today (click 288,254)
    "menu.vault": (308, 41),  # menu title, CommitMono (D253)
    "menurow.vault.close": (362, 143),  # vault-close-row (click 362,143)
    # D251: the picker (no vault) and the Vault menu's Recent block. Measured from picker-empty,
    # picker-choose and vault-recent-menu captures.
    "picker.open": (458, 215),  # Open folder as vault...
    "picker.create": (651, 215),  # Create new vault...
    "picker.row0": (600, 315),  # first recent row
    "picker.row0.remove": (903, 315),  # its Remove from list button
    "picker.back": (400, 160),  # Switch mode: Back to <vault>
    "tab.first.flat": (340, 128),  # first tab while a non-note tab shows (no toolbar)
    "tab.second": (488, 159),  # second tab while a note shows (toolbar above the strip)
    "settings.font.commitmono": (420, 385),  # Settings: CommitMono (default) radio
    "settings.font.serif": (420, 437),  # Settings: System serif radio
    "settings.font.custom": (420, 463),  # Settings: Custom... radio
    "settings.font.apply": (617, 496),  # Settings: Apply beside the Custom... box
    "settings.vault.open_another": (416, 403),  # Settings: Open another vault..., page wheeled 4 steps
    "settings.vault.reveal": (630, 403),  # Settings: Reveal in file manager, page wheeled 4 steps
    "settings.vault.remove_recent": (845, 403),  # Settings: Remove from recents, page wheeled 4 steps
    "settings.vault.reveal_log": (921, 433),  # Settings: the log's Reveal, page wheeled 4 steps
    "menurow.vault.recent0": (362, 210),  # first Recent row in the Vault menu
    "menurow.vault.switch": (362, 255),  # Switch vault...
    "menurow.edit.rename": (130, 72),  # rename-row (click 130,72)
    "menurow.edit.insert_block": (130, 215),  # insert-block-row (click 130,215)
    "menurow.view.backlinks": (222, 217),  # view-backlinks (click 222,217)
    "menurow.view.tags": (222, 253),  # view-tags (click 222,253)
    "menurow.view.tasks": (222, 289),  # view-tasks (click 222,289)
    "menurow.view.canvas": (222, 361),  # view-canvas (click 222,361)
    "menurow.view.mermaid": (222, 397),  # view-mermaid (click 222,397)
    "menurow.view.excalidraw": (222, 433),  # view-excalidraw (click 222,433)
    "menurow.view.drawio": (222, 469),  # view-drawio (click 222,469)
    "menurow.note.trash_move": (288, 140),  # note-trash-move (click 288,140)
    "menurow.note.trash": (288, 105),  # note-trash (click 288,105)
    "menurow.note.weekly": (288, 280),  # note-weekly (click 288,280)
    "tab.title": (340, 169),  # tab-title-clicked (click 340,169)
    "tab.new": (441, 169),  # tab-new-for-close (click 441,169)
    "tab.close": (532, 159),  # close on the second tab (Untitled), CommitMono widths
    "menurow.view.split_right": (214, 106),  # split-right-again (click 214,106)
    "tab.other_pane": (330, 154),  # the left (unfocused) pane's first tab after Split right
    "tab.tear_off.from": (330, 159),  # the left pane's first tab once it has focus
    "tab.tear_off.to": (700, 500),  # tear-off-tab drag end (drag 300,169,700,500)
    "tree.welcome": (70, 464),  # open-welcome (click 70,464)
    "side.backlinks.row": (400, 170),  # backlinks-row (click 400,170)
    "side.backlinks.open": (795, 230),  # panel-open (click 795,230)
    "side.tasks.row": (400, 170),  # tasks-row (click 400,170)
    "side.tasks.toggle": (795, 288),  # panel-task-toggle (click 795,288)
    "tree.chevron": (14, 230),  # tree-expand (click 14,230)
    "tree.folder": (60, 235),  # tree-folder (click 60,235)
    "side.outline.chevron": (1034, 188),  # outline row chevron, 260 px panel and PanelTitle header (D254)
    "side.outline.text": (1080, 188),  # outline row text
    "settings.autosave.2000": (420, 563),  # Autosave after 2000 ms (D253 layout)
    "settings.autosave.15000": (420, 615),  # Autosave after 15000 ms (D253 layout)
    "settings.scroll": (700, 500),  # settings-scrolled (wheel 700,500 x15)
    "settings.retention.7_days": (400, 199),  # 7 days, page scrolled to its bottom
    "settings.retention.1_year": (400, 243),  # 1 year, page scrolled to its bottom
    "tab.note": (350, 169),  # note-tab-for-local-graph (click 350,169)
    "graph.open": (1162, 84),  # graph-open (click 1162,84)
    "graph.view.list": (303, 211),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.row": (300, 309),  # first list row (Welcome)
    "diagram.mermaid.select_start": (337, 281),  # the Start node, below the two toolbar rows
    "diagram.mermaid.export.svg": (454, 169),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.export.png": (570, 169),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.properties": (587, 211),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.label": (450, 664),  # the label box, bottom row of the Mermaid pane
    "diagram.mermaid.rename": (969, 664),  # Rename, bottom row of the Mermaid pane
    "pdf.outline.toggle": (798, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.outline.item": (950, 343),  # outline-item (click 950,343)
    "menurow.edit.find_pdf": (130, 145),  # find-pdf-row (click 130,145)
    "graph.filter.orphans": (435, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.filter.attachments": (546, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.filter.unresolved": (670, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.filter.folder": (795, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.filter.tags": (906, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.view.map": (981, 171),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "graph.node.point": (638, 501),  # the Welcome node after Orphans off, Filters and Map
    "graph.scope.local": (373, 211),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "ovl.search.row": (100, 156),  # search-row-clicked (click 100,156)
    "ovl.palette.row": (100, 156),  # palette-row-clicked (click 100,156)
    "ovl.switch.row": (100, 156),  # switch-row-clicked (click 100,156)
    "ovl.slash.row": (100, 156),  # slash-row-clicked (click 100,156)
    "graph.depth.less": (438, 171),  # local-graph header row (D254 layout)
    "graph.depth.more": (586, 171),  # local-graph header row (D254 layout)
    "graph.direction": (675, 171),  # local-graph header row (D254 layout)
    "graph.pin": (759, 171),  # local-graph header row (D254 layout)
    "graph.scope.whole": (798, 211),  # local-graph header row (D254 layout)
    "graph.close": (448, 211),  # graph header, 260 px right panel (D254); wraps to two rows until Phase 9
    "header.appearance": (1070, 84),  # appearance-open (click 1070,84)
    "header.appearance.settings": (1200, 130),  # appearance-settings (click 1200,130)
    "settings.reset": (560, 326),  # settings-reset (click 560,326)
    "header.save": (1231, 84),  # save-clicked (click 1231,84)
    "pdf.select_text.from": (560, 402),  # just left of "Goodbye, world!" on page 1
    "pdf.select_text.to": (690, 402),  # just right of it
    "pdf.highlight.add": (708, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.zoom.out": (881, 171),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.zoom.in": (967, 171),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.fit_width": (321, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.page.next": (555, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.page.prev": (437, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "ovl.find.toggle": (632, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "ovl.find.box": (404, 327),  # PDF find box, below the edit row
    "ovl.find.prev": (892, 327),  # PDF find Previous
    "ovl.find.next": (976, 327),  # PDF find Next
    "pdf.highlight.remove": (878, 479),  # Remove highlight in the PDF side column (D254 layout)
    "pdf.close": (870, 207),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "menurow.vault.open": (362, 69),  # vault-open-row-click (click 362,69)
    "portal.home": (100, 58),  # open-home (click 100,58)
    "portal.select": (1143, 694),  # open-select (click 1143,694)
    "menurow.vault.new": (362, 105),  # vault-new-row-click (click 362,105)
    "img.open": (649, 514),  # Edit image on hello.png, preview fitted to the pane (D254)
    "settings.load_theme": (373, 326),  # load-theme (click 373,326)
    "editor.conflict": (640, 300),  # conflict-editor (click 640,300)
    "editor.conflict.keep_mine": (543, 236),  # Keep my text, conflict bar wrapped in CommitMono (D253)
    "editor.conflict.take_theirs": (713, 236),  # Use the file on disk
    "editor.conflict.save_copy": (915, 236),  # Save mine as a copy
    "menurow.file.print": (78, 142),  # file-print (click 78,142)
    "side.history.row": (400, 180),  # history-version (click 400,180)
    "side.history.restore": (700, 240),  # history-restore (click 700,240)
    "pdf.page.rotate": (616, 171),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.save_copy": (755, 171),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.page.delete": (422, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.page.more": (491, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.page.crop": (500, 309),  # crop-page (click 500,309)
    "pdf.markup.highlight": (637, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.markup.more": (715, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.markup.text": (713, 308),  # add-text (click 713,308)
    "pdf.markup.ink": (713, 345),  # add-ink (click 713,345)
    "pdf.markup.square": (713, 380),  # add-square (click 713,380)
    "pdf.markup.underline": (713, 416),  # add-underline (click 713,416)
    "pdf.markup.popup": (713, 452),  # add-popup (click 713,452)
    "pdf.objects.more": (894, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.objects.delete": (875, 309),  # delete-annotation (click 875,309)
    "pdf.objects.flatten": (843, 250),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.objects.detach": (875, 380),  # detach (click 875,380)
    "pdf.objects.form_fields": (330, 287),  # PDF toolbar beside the 260 px sidebar, CommitMono (D253/D254); Phase 9 regroups it
    "pdf.objects.attach": (875, 344),  # attach-file (click 875,344)
    "pdf.page.copy": (500, 344),  # copy-pages (click 500,344)
    "pdf.form.input": (570, 355),  # the form field's value box under the edit rows (D254)
    "pdf.form.set": (730, 355),  # its Set button
    "editor.crossvault.link": (320, 216),  # cv-note-click (click 320,216)
    "attachment.extract_text": (649, 566),  # Extract text (OCR) on hello.png (D254)
    "img.open.2": (648, 344),  # edit-button (click 648,344)
    "img.rotate.right": (452, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.flip.h": (551, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.scale.double": (761, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.tool.line": (829, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.line.from": (632, 486),  # stroke on the image, now centred near (640,494)
    "img.draw.line.to": (648, 502),  # stroke on the image, now centred near (640,494)
    "img.tool.rectangle": (909, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.rectangle.from": (630, 484),  # stroke on the image, now centred near (640,494)
    "img.draw.rectangle.to": (650, 504),  # stroke on the image, now centred near (640,494)
    "img.tool.ellipse": (314, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.ellipse.from": (630, 486),  # stroke on the image, now centred near (640,494)
    "img.draw.ellipse.to": (650, 504),  # stroke on the image, now centred near (640,494)
    "img.tool.pen": (381, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.pen.from": (632, 486),  # stroke on the image, now centred near (640,494)
    "img.draw.pen.to": (648, 500),  # stroke on the image, now centred near (640,494)
    "img.tool.highlighter": (466, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.highlighter.from": (632, 500),  # stroke on the image, now centred near (640,494)
    "img.draw.highlighter.to": (648, 504),  # stroke on the image, now centred near (640,494)
    "img.tool.soften": (564, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.soften.from": (634, 488),  # stroke on the image, now centred near (640,494)
    "img.draw.soften.to": (648, 500),  # stroke on the image, now centred near (640,494)
    "img.tool.pixelate": (649, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.pixelate.from": (634, 496),  # stroke on the image, now centred near (640,494)
    "img.draw.pixelate.to": (648, 504),  # stroke on the image, now centred near (640,494)
    "img.tool.marker": (734, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.draw.marker.from": (638, 492),  # stroke on the image, now centred near (640,494)
    "img.draw.marker.to": (642, 496),  # stroke on the image, now centred near (640,494)
    "img.rotate.left": (331, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.flip.v": (627, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.scale.half": (694, 172),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.undo": (801, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.redo": (859, 210),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.save_jxl": (470, 248),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.save_copy": (331, 248),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.text.tool": (578, 248),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "img.text.place": (640, 520),  # placed-text (click 640,520)
    "img.text.select": (645, 512),  # select-text (click 645,512)
    "img.text.drag.from": (645, 512),  # drag-text drag start (drag 645,512,655,525)
    "img.text.drag.to": (655, 525),  # drag-text drag end (drag 645,512,655,525)
    "img.text.bigger": (303, 293),  # text-bigger (click 303,293)
    "img.text.smaller": (370, 293),  # text-smaller (click 370,293)
    "img.text.white": (455, 293),  # text-white-action (click 455,293)
    "img.text.yellow": (557, 293),  # text-yellow-action (click 557,293)
    "img.replace": (690, 248),  # image editor toolbar, three rows beside the 260 px sidebar (D254)
    "canvas.add_card": (322, 172),  # add-card (click 322,172)
    "canvas.move_card.from": (396, 293),  # move-card drag start (drag 396,293,600,400)
    "canvas.move_card.to": (600, 400),  # move-card drag end (drag 396,293,600,400)
    "canvas.select.first": (396, 293),  # select-first (click 396,293)
    "canvas.link.start": (399, 172),  # link-start (click 399,172)
    "canvas.select.second": (605, 291),  # select-second (click 605,291)
    "canvas.link.finish": (399, 172),  # link-finish (click 399,172)
    "canvas.delete": (489, 172),  # delete-card (click 489,172)
    "diagram.mermaid.add_node": (677, 169),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.source.edit": (466, 211),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.source.apply": (942, 664),  # Apply source, bottom row of the Mermaid pane
    "diagram.mermaid.add_edge": (775, 169),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.delete_node": (886, 169),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.mermaid.direction": (337, 211),  # Mermaid toolbar, wrapped to two rows beside the 260 px sidebar (D254)
    "diagram.excalidraw.export.svg": (430, 168),  # excalidraw-export-svg (click 430,168)
    "diagram.excalidraw.rectangle_tool": (530, 225),  # rectangle-tool (click 530,225)
    "diagram.excalidraw.draw.rectangle.from": (430, 400),  # drew-rectangle drag start (drag 430,400,650,510)
    "diagram.excalidraw.draw.rectangle.to": (650, 510),  # drew-rectangle drag end (drag 430,400,650,510)
    "diagram.excalidraw.save_scene": (700, 168),  # save-scene (click 700,168)
    "diagram.excalidraw.open_scene": (80, 433),  # open-saved-scene (click 80,433)
    "diagram.excalidraw.export.png": (555, 168),  # export-png (click 555,168)
    "diagram.drawio.export.png": (545, 168),  # drawio-export-png (click 545,168)
    "editor.query.row": (325, 561),  # the Welcome row of the notes table
    "editor.query.task": (301, 342),  # the first task's box in the query list (CommitMono line height)
    "menurow.view.close_split": (222, 180),  # close-split (click 222,180)
    "graph.filter.name": (375, 251),  # Filter by name box, under the two header rows
    "tab.split_divider.from": (643, 400),  # the 1 px divider in its 6 px hit area, centre of the panes
    "tab.split_divider.to": (743, 400),  # 100 px to the right
    "editor.other_pane": (800, 300),  # other-pane (click 800,300)
    "editor.own_pane": (400, 300),  # other-pane-back (click 400,300)
    "tab.close_split": (620, 169),  # close-split (click 620,169)
    "side.properties.row": (400, 180),  # select-property (click 400,180)
    "tpl.row": (400, 180),  # select-template (click 400,180)
    "tpl.insert": (815, 230),  # insert-template (click 815,230)
    "tpl.new_note": (815, 285),  # note-created (click 815,285)
    "tree.attachments.chevron": (14, 204),  # expand-attachments (click 14,204)
    "tree.attachments.file": (80, 230),  # open-attachment (click 80,230)
    "trash.row": (300, 180),  # select-trashed (click 300,180)
    "trash.restore": (730, 240),  # restore-trashed (click 730,240)
    "tree.readme": (70, 398),  # select-readme (click 70,398)
    "trash.delete": (797, 285),  # delete-forever (click 797,285)
    "menurow.context.copy_path": (930, 395),  # copy-path (click 930,395)
    "editor.callout.header": (400, 133),  # refocus (click 400,133)
    "editor.body": (600, 300),  # focus-editor (click 600,300)
}

SCENARIOS: dict[str, list[str]] = {
    # D192: every button on the single icon row, clicked by mouse. Each logs `click formatting <id>`.
    # The centres were measured from a real 1280x720 capture of the 55-button row: the box
    # spans y=114..131, so y=122 lands inside every button. They stay correct only while the
    # compact 18px, 4px-gap layout in `formatting_bar` is unchanged.
    "formatting": [
        "click:@tb.undo=format-undo",
        "click:@tb.redo=format-redo",
        "click:@tb.clear=format-clear",
        "click:@tb.bold=format-bold",
        "click:@tb.italic=format-italic",
        "click:@tb.strike=format-strike",
        "click:@tb.underline=format-underline",
        "click:@tb.highlight=format-highlight",
        "click:@tb.code=format-code",
        "click:@tb.fence=format-fence",
        "click:@tb.math=format-math",
        "click:@tb.math_block=format-math-block",
        "click:@tb.link=format-link",
        "click:@tb.wikilink=format-wikilink",
        "click:@tb.image=format-image",
        "click:@tb.footnote=format-footnote",
        "click:@tb.h1=format-h1",
        "click:@tb.h2=format-h2",
        "click:@tb.h3=format-h3",
        "click:@tb.h4=format-h4",
        "click:@tb.h5=format-h5",
        "click:@tb.h6=format-h6",
        "click:@tb.paragraph=format-paragraph",
        "click:@tb.bullet=format-bullet",
        "click:@tb.numbered=format-numbered",
        "click:@tb.task=format-task",
        "click:@tb.quote=format-quote",
        "click:@tb.callout=format-callout",
        "click:@tb.divider=format-divider",
        "click:@tb.indent=format-indent",
        "click:@tb.outdent=format-outdent",
        "click:@tb.table=format-table",
        "click:@tb.table_row_above=format-table-row-above",
        "click:@tb.table_row_below=format-table-row-below",
        "click:@tb.table_col_left=format-table-col-left",
        "click:@tb.table_col_right=format-table-col-right",
        "click:@tb.table_delete_row=format-table-delete-row",
        "click:@tb.table_delete_col=format-table-delete-col",
        "click:@tb.convert_table=format-convert-table",
        "click:@tb.table_move_row_up=format-table-move-row-up",
        "click:@tb.table_move_row_down=format-table-move-row-down",
        "click:@tb.table_move_col_left=format-table-move-col-left",
        "click:@tb.table_move_col_right=format-table-move-col-right",
        "click:@tb.table_align_none=format-table-align-none",
        "click:@tb.table_align_left=format-table-align-left",
        "click:@tb.table_align_center=format-table-align-center",
        "click:@tb.table_align_right=format-table-align-right",
        "click:@tb.table_sort_asc=format-table-sort-asc",
        "click:@tb.table_sort_desc=format-table-sort-desc",
        "click:@tb.table_format=format-table-format",
        "click:@tb.block.chart=block-chart",
        "click:@tb.block.query=block-query",
        "click:@tb.block.svg=block-svg",
        "click:@tb.block.html=block-html",
        "click:@tb.date=format-date",
        # The pointer stays on the last button; give GPUI time to show its hover label.
        "wait:8=format-tooltip",
        "wait:1=format-last",
    ],
    # GUI audit: the remaining visible menu rows, all driven by real mouse clicks. The Vault rows
    # raise portal folder dialogs; they are driven by the `vault-portal` scenario below.
    "menu-rows": [
        # History first: it needs the note that is open at launch, before New tab creates an empty one.
        "click:@menu.note=menu-note",
        "click:@menurow.note.history=note-history",
        "wait:1=history-tab",
        "click:@menu.note=menu-note-again",
        "click:@menurow.note.properties=note-properties",
        "wait:1=properties-tab",
        "click:@menu.settings=menu-settings",
        "click:@menurow.settings.page=settings-page",
        "wait:1=settings-open",
        "click:@menu.edit=menu-edit",
        "click:@menurow.edit.formatting=edit-formatting",
        "wait:1=formatting-toggled",
        "click:@menu.file=menu-file",
        "click:@menurow.file.new_tab=file-new-tab",
        "wait:1=new-tab",
    ],
    # GUI audit: more File/View/Note dropdown rows. The Vault rows (vault-portal) and Rename
    # (menu-edit-rest) have their own scenarios.
    "menu-rows-more": [
        "click:@menu.view=menu-view",
        "click:@menurow.view.bases=view-bases",
        "wait:1=bases-open",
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
    # The outline row in the current test vault spans y=179..208; right-click its centre at 194.
    # The menu rows then start at 194, so each row click is 19px above the old capture's values.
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
        "click:@menu.edit=menu-edit-final",
        "click:@menurow.edit.search=edit-search",
        "wait:1=search-opened",
        "click:@ovl.refocus=refocus-search",
        "click:@menu.view=menu-view-final",
        "click:@menurow.view.graph=view-graph",
        "wait:1=graph-opened",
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
        "click:@menurow.edit.insert_block=insert-block-row",
        "wait:1=slash-menu",
        "key:Escape=slash-closed",
    ],
    # GUI audit: the View rows that open a panel or a tab. The menu bar stays at the top, so each
    # row can be clicked in turn; the diagram tabs need the extra second to initialise.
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
        "click:@menu.view=view-menu-canvas",
        "click:@menurow.view.canvas=view-canvas",
        "wait:1=canvas-menu-open",
        "click:@menu.view=view-menu-mermaid",
        "click:@menurow.view.mermaid=view-mermaid",
        "wait:2=mermaid-menu-open",
        "click:@menu.view=view-menu-excalidraw",
        "click:@menurow.view.excalidraw=view-excalidraw",
        "wait:2=excalidraw-menu-open",
        "click:@menu.view=view-menu-drawio",
        "click:@menurow.view.drawio=view-drawio",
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
        "key:ctrl+t=note-tab-back",
        "wait:1=note-active",
        "key:ctrl+alt+s=settings-again",
        "wait:1=settings-focused",
        "key:ctrl+alt+k=backlinks-open",
        "wait:1=backlinks-opened",
        "key:ctrl+t=note-tab-back-2",
        "wait:1=note-active-2",
        "key:ctrl+alt+k=backlinks-again",
        "wait:1=backlinks-focused",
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
    # GUI audit: the rows and buttons of the Backlinks and Tasks panels.
    "panel-controls": [
        "click:@tree.welcome=open-welcome",
        "wait:1=welcome-open",
        "key:ctrl+alt+k=backlinks-open",
        "wait:1=backlinks-settled",
        "click:@side.backlinks.row=backlinks-row",
        "wait:1=row-selected",
        "click:@side.backlinks.open=panel-open",
        "wait:1=row-opened",
        "key:ctrl+alt+j=tasks-open",
        "wait:1=tasks-settled",
        "click:@side.tasks.row=tasks-row",
        "click:@side.tasks.toggle=panel-task-toggle",
        "wait:1=task-toggled",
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
    # GUI audit: the Settings page's editor controls and the controls below the fold.
    "settings-controls": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settings-open",
        "click:@settings.autosave.2000=autosave-2000",
        "wait:1=autosave-set",
        "click:@settings.autosave.15000=autosave-15000",
        "wait:1=autosave-set-2",
        # The Help section makes the page taller; scroll to the clamped bottom, where the last
        # retention rows stay at fixed positions (radio pitch 25 px: y 210 for 7 days, 255 for 1 year).
        "wheel:@settings.scroll,15=settings-scrolled",
        "wait:1=lower-settings",
        "click:@settings.retention.7_days=retention-7-days",
        "wait:1=retention-set",
        "click:@settings.retention.1_year=retention-1-year",
        "wait:1=retention-set-2",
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
        "click:@graph.open=graph-open",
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
        "click:@menu.edit=edit-menu-pdf",
        "click:@menurow.edit.find_pdf=find-pdf-row",
        "wait:1=find-toggled",
    ],
    # GUI audit: graph header controls. Each click now emits a `graph ...` app-log line (REQ-GRPH-8).
    "graph-controls": [
        "click:@graph.open=graph-open",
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
        # Opening a node closes the graph tab; do this last in this scenario.
        "drag:@graph.node.point>@graph.node.point=node-press",
        "wait:1=note-opened",
    ],
    # Small, deterministic graph scenarios: the header's button positions move when the view changes,
    # so each of these starts from a freshly opened graph instead of chaining several view switches.
    "graph-views": [
        "click:@graph.open=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.view.list=list-view",
        "wait:1=list-shown",
    ],
    "graph-local": [
        "click:@graph.open=graph-open",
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
        "wait:1=slash-shown",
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
    ],
    # REQ-GRPH-2: the four controls that only appear for a local graph.
    "graph-local-controls": [
        "click:@graph.open=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.scope.local=local-scope",
        "wait:1=local-shown",
        # The local header wraps: Less/Depth/More/Both ways/Pin on the first row, the view
        # switches on the second. CommitMono keeps "Depth N" the same width as N changes.
        "click:@graph.depth.less=less-depth",
        "wait:1=depth-less",
        "click:@graph.depth.more=more-depth",
        "wait:1=depth-more",
        "click:@graph.direction=direction-changed",
        "wait:1=direction-set",
        "click:@graph.pin=pin-toggled",
        "wait:1=pinned",
        "click:@graph.scope.whole=whole-vault",
        "wait:1=whole-shown",
    ],
    "graph-close": [
        "click:@graph.open=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.close=graph-close",
        "wait:1=graph-closed",
    ],
    # GUI audit: the appearance summary, its Settings shortcut, and the built-in theme reset.
    "appearance-all": [
        "click:@header.appearance=appearance-open",
        "click:@header.appearance.settings=appearance-settings",
        "wait:1=settings-open",
        "click:@settings.reset=settings-reset",
        "wait:1=settings-reset-done",
    ],
    # GUI audit: the Save button in the window header (not just the Ctrl+S binding).
    "save-button": [
        "click:@header.save=save-clicked",
        "wait:1=saved",
    ],
    # Item 5: every PDF-view tool logged. The toolbar is in the PDF tab, not an overlay.
    "pdf-tools": [
        # Coordinates from a 1280x720 capture after the two-row edit bar was added.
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
        "click:@ovl.find.toggle=find-open",
        "wait:1=find-bar",
        "click:@ovl.find.box=find-box",
        "type:world=find-typed",
        "wait:1=find-results",
        "click:@ovl.find.prev=find-previous",
        "click:@ovl.find.next=find-next",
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
        "wait:2=opened-another-vault",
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
        # The bar wraps the message onto its own lines, so all three buttons stay on screen:
        # Keep my text, Use the file on disk, Save mine as a copy.
        "click:@editor.conflict.keep_mine=keep-mine",
        "wait:1=mine-kept",
        "click:@editor.conflict=conflict-editor-2",
        "type:second local change=conflict-typed-2",
        "write:Welcome.md|# Welcome\\n\\nChanged again on disk.\\n=conflict-disk-2",
        "wait:1=conflict-watch-2",
        "key:ctrl+s=conflict-save-2",
        "wait:2=conflict-bar-2",
        "click:@editor.conflict.take_theirs=take-theirs",
        "wait:1=theirs-taken",
        "click:@editor.conflict=conflict-editor-3",
        "type:third local change=conflict-typed-3",
        "write:Welcome.md|# Welcome\\n\\nChanged a third time.\\n=conflict-disk-3",
        "wait:1=conflict-watch-3",
        "key:ctrl+s=conflict-save-3",
        "wait:2=conflict-bar-3",
        "click:@editor.conflict.save_copy=save-copy",
        "wait:1=copy-saved",
    ],
    # Requires --portal: a private D-Bus session and the system's xdg-desktop-portal(-gtk).
    # Ctrl+L in the GTK folder dialog accepts an absolute destination; Return navigates into it
    # and the bottom-right Select button confirms the folder (the coordinates are from a 1280x720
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
    # D139: a note's ctrl-c must reach the editor, not the PDF action. xdotool's key syntax uses
    # `+` between modifiers; `ctrl-shift+z` is the redo binding in editor-engine.
    # The dedicated settings page, reached with ctrl-alt-s (item 6).
    "settings": [
        "key:ctrl+alt+s=settings-page",
        "wait:1=settle",
        # The Help section sits below the retention rows; scroll to it and capture the page end.
        "wheel:@settings.scroll,15=settings-help",
        "wait:1=help-visible",
    ],
    # The per-note version history, reached with ctrl-alt-h (item 1). The setup seeds a git repo with two
    # versions of Welcome.md so the list has real entries to preview and restore.
    "history": [
        "key:ctrl+alt+h=history-page",
        "wait:1=settle",
        # Select the most recent entry and preview it (the first row is at y 170..210, x 265..620).
        "click:@side.history.row=history-version",
        "wait:1=previewed",
        # Restore the selected version into the note (the button is at x 646..787, y 214..280).
        "click:@side.history.restore=history-restore",
        "wait:1=restored",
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
        # Coordinates from the 1280x720 capture: Rotate page and Save edited copy are in the header.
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
    "canvas": [
        "key:ctrl+alt+shift+c=canvas-open",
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
    ],
    # Bases view (item 13): a table of every note with its frontmatter properties.
    "bases": [
        "key:ctrl+alt+shift+b=bases-view",
        "wait:2=bases-open",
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
    # taken from a 1280x720 capture: the tab bar is at y=128 and the diagram toolbar at y=168.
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
        "wait:1=edge-added",
        "click:@diagram.mermaid.delete_node=delete-node",
        "wait:1=node-deleted",
        "click:@diagram.mermaid.direction=direction",
        "wait:1=direction-set",
        "click:@diagram.mermaid.properties=properties",
        "wait:1=properties-open",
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
        "click:@graph.open=graph-open",
        "wait:2=graph-canvas",
        "click:@graph.filter.tags=filters",
        "wait:1=filter-row",
        "click:@graph.filter.name=name-box",
        "type:Rich=filter-typed",
        "wait:1=filtered",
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
    "properties": [
        "key:ctrl+alt+y=properties",
        "wait:1=settle",
        "click:@side.properties.row=select-property",
        "wait:1=selected",
        "key:ctrl+a=select-value",
        "type:Renamed=typed-value",
        "key:Return=apply-property",
        "wait:1=applied",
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
    # Attachments open in their own tab, not as notes (item 4). Expand the attachments folder and click the SVG.
    "attachment": [
        "click:@tree.attachments.chevron=expand-attachments",
        "wait:1=expanded",
        "click:@tree.attachments.file=open-attachment",
        "wait:1=attachment-tab",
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
    ],
    # VAULT-5: the Settings vault actions. Reveal runs the harness's no-op opener; Remove takes this
    # vault off the recent list; Open another vault shows the picker over it, and Back returns.
    "settings-vault": [
        "key:ctrl+alt+s=settings-open",
        "wheel:@settings.scroll,4=settings-scrolled-vault",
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
        "click:@tab.first.flat=note-in-serif",
        "wait:1=note-serif",
        "click:@tab.second=back-to-settings",
        "wait:1=settings-again",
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
        # Restore is the first button in the detail pane.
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
        "click:@trash.delete=delete-forever",
        "wait:1=purged",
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
    "callouts": [
        "key:ctrl+alt+o=opened",
        "wait:1=settle-opened",
        # Autosave after the first edit can leave the focus elsewhere; click back on the header.
        "click:@editor.callout.header=refocus",
        "key:ctrl+alt+c=collapsed",
        "wait:1=settle-collapsed",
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
    out = pathlib.Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    global TIMINGS
    TIMINGS = {"scenario": args.scenario, "phases": {}, "processes": {},
               "actions": [], "shots": [], "started": time.monotonic()}
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    dest = pathlib.Path(args.dest).resolve() if args.dest else TMP_ROOT / "print-dest"
    if args.scenario in ("print", "vault-portal", "theme-portal", "picker-portal"):
        # Printing and the file/folder rows open a chooser; only the D-Bus portals can show one headlessly.
        args.portal = True
        dest.mkdir(parents=True, exist_ok=True)
    if args.scenario == "theme-portal":
        # A valid token file (the same one app-model's acceptance test uses) for the picker to load.
        (dest / "paper.toml").write_text(THEME_FILE, encoding="utf-8")
    if args.scenario == "vault-portal":
        (dest / "open-vault").mkdir(exist_ok=True)
        (dest / "new-vault").mkdir(exist_ok=True)
    actions = scenario_actions(args.scenario, dest)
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
            # A benchmark opens one file per run instead of navigating to it (D248). No normal
            # scenario passes `tab`, so the per-scenario layouts below still win where they apply.
            if getattr(args, "tab", None):
                startup_layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{args.tab}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            state_dir = scratch_dir / f"state{suffix}"
            settings = state_dir / "regolith" / "settings.toml"
            settings.parent.mkdir(parents=True)
            settings.write_text('[appearance]\ntheme = "light"\n', encoding="utf-8")
            recent = recent_lines(args.scenario, scratch_dir, work_vault)
            if recent is not None:
                (settings.parent / "recent.txt").write_text(
                    "".join(f"{line}\n" for line in recent), encoding="utf-8")
            if args.scenario == "picker-portal":
                (dest / "open-vault").mkdir(parents=True, exist_ok=True)
                (dest / "new-vault").mkdir(parents=True, exist_ok=True)
            if args.scenario in ("context-menu", "context-actions"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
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
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "LinkNote.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("diagram", "diagram-lower"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                note = "blocks/Embedded.md" if args.scenario == "diagram-lower" else "blocks/Diagrams.md"
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{note}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario in ("query-open", "query-toggle"):
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "blocks/Queries.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "properties":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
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
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "conflict":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    '[[tab]]\npath = "Welcome.md"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            if args.scenario == "trash":
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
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
                (work_vault / "Welcome.md").write_text("# Welcome\n\nFirst version.\n", encoding="utf-8")
                git("add", "Welcome.md")
                git("commit", "-q", "-m", "first version")
                (work_vault / "Welcome.md").write_text("# Welcome\n\nSecond version.\n", encoding="utf-8")
                git("add", "Welcome.md")
                git("commit", "-q", "-m", "second version")
                if args.scenario == "history-refused":
                    git("config", "filter.offline.clean", "program-that-must-not-run")
                    (work_vault / ".gitattributes").write_text(
                        "*.md filter=offline\n", encoding="utf-8"
                    )
                layout = work_vault / ".regolith" / "state.toml"
                layout.parent.mkdir(parents=True, exist_ok=True)
                layout.write_text(
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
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
            if args.scenario in ("pdf-form", "pdf-tools", "pdf-edit", "pdf-edit-all",
                                 "pdf-outline-click", "callouts", "image-editor", "ocr",
                                 "attachment-edit"):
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
                elif args.scenario in ("pdf-tools", "pdf-edit", "pdf-edit-all"):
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
                    '[[window]]\ngeometry = "0,0,1280,800,false"\n\n[[node]]\nkind = "leaf"\nactive = 0\n\n'
                    f'[[tab]]\npath = "{path}"\nmode = "live"\nselections = "0:0"\n'
                    'scroll = 0.0\nfolds = ""\n',
                    encoding="utf-8",
                )
            # Start every capture from a clean slate. A stale log from an earlier run could make a
            # log-marker assertion pass even when this run clicked nothing (found during the D171 pass).
            for old in out.glob("*.png"):
                old.unlink()
            app_log = out / "app-log"
            if app_log.exists():
                for old in app_log.iterdir():
                    if old.is_file():
                        old.unlink()
            app_log.mkdir(exist_ok=True)
            if args.scenario == "print":
                # Start clean here, not in the Rust test: in a batch that test runs after the PDF
                # has already been written and would delete the file it is about to assert on.
                dest.mkdir(parents=True, exist_ok=True)
                for old in dest.iterdir():
                    if old.is_file():
                        old.unlink()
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
                    display = xwayland_display(sway.run, xdotool)
                    if display is None:
                        raise RuntimeError("sway started Xwayland but no display answered with the headless geometry")
                    print("Xwayland display:", display, flush=True)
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

                        # The backend must own its name before the front-end starts. Otherwise the
                        # front-end activates the backend through the bus, whose activation
                        # environment has no DISPLAY: the chooser then cannot map a window and the
                        # print scenario types the path into the app instead (failed eighth/ninth
                        # gate print test, "Failed to open X11 display" in dbus.log).
                        gtk_portal_pid = None
                        backend = "/usr/libexec/xdg-desktop-portal-gtk"
                        if pathlib.Path(backend).is_file():
                            portal = subprocess.Popen(
                                [backend], env=dict(env, DISPLAY=display),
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
                                [frontend], env=dict(env, DISPLAY=display),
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

                    launch = LAUNCH_ARG.get(args.scenario, ".")
                    positional = (
                        [] if launch is None
                        else [str(work_vault)] if launch == "."
                        else [str(work_vault / launch)]
                    )
                    process = subprocess.Popen(
                        [str(app), *positional, "--log-dir", str(app_log)],
                        stdin=subprocess.DEVNULL,
                        stdout=(out / "app.log").open("w", encoding="utf-8"),
                        stderr=subprocess.STDOUT,
                        env=env,
                        start_new_session=True,
                    )
                    app_started = time.perf_counter()
                    try:
                        def has_window():
                            result = run([xdotool, "search", "--pid", str(process.pid)])
                            return bool(result.stdout.strip())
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
                            if app_ready(app_log):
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
                                width, height = (int(v) for v in SIZE.split())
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
                                else:
                                    # D234: a press that is merely late must not be repeated: a
                                    # second click toggles a menu shut, and that is how the
                                    # `print` scenario lost its File menu. Only a press that left
                                    # no trace at all is resent.
                                    if not wait_input(app_log, ack, acked, 6.0):
                                        print("retrying lost click:", name, flush=True)
                                        focus_app(run, xdotool, process.pid)
                                        move(x, y)
                                        run([xdotool, "mousedown", button])
                                        time.sleep(0.1)
                                        run([xdotool, "mouseup", button])
                                        wait_effect(
                                            app_log, before_bytes, probe_before, probe,
                                            probe_after, 6.0,
                                        )
                                    settle_app(app_log)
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
                            elif verb == "drag":
                                _, name, x1, y1, x2, y2 = action
                                move(x1, y1)
                                press_acked = log_count(app_log, "pointer  down left")
                                run([xdotool, "mousedown", "1"])
                                time.sleep(0.15)
                                # D234 for drags: a press that left no trace at all in the app
                                # log is resent once, as a lost click is. The first press of a
                                # session is sometimes swallowed (found on the PDF selection drag).
                                if not wait_input(app_log, "pointer  down left", press_acked, 2.0):
                                    print("retrying lost press:", name, flush=True)
                                    run([xdotool, "mouseup", "1"])
                                    focus_app(run, xdotool, process.pid)
                                    move(x1, y1)
                                    run([xdotool, "mousedown", "1"])
                                    time.sleep(0.15)
                                # The press handler logs (tear-off, divider, canvas); let it run
                                # before the motion, or a busy UI thread sees no drag at all.
                                settle_app(app_log, timeout=1.5)
                                move((x1 + x2) // 2, (y1 + y2) // 2)
                                move(x2, y2)
                                time.sleep(0.15)
                                run([xdotool, "mouseup", "1"])
                                settle_app(app_log)
                            elif verb == "wheel":
                                _, name, x, y, count = action
                                move(x, y)
                                run([xdotool, "click", "--repeat", str(count), "--delay", "120", "5"])
                                settle_app(app_log)
                            elif verb == "key":
                                _, name, chord = action
                                # D234: the window logs every keystroke it receives, on arrival.
                                # A key that is merely late must not be pressed twice: several
                                # bindings toggle a mode. Only a key the app never received is
                                # sent again, after the focus is put back on the window.
                                seen = log_count(app_log, "resolved ")
                                run([xdotool, "key", chord])
                                if in_portal:
                                    # This key went to the portal; it has no app receipt.
                                    settle_app(app_log, timeout=2.0)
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
                                run([xdotool, "type", "--delay", "60", text])
                                if in_portal:
                                    # The portal's entry field is not in the app log.
                                    settle_app(app_log)
                                else:
                                    # Typed characters are keystrokes too; the app logs each one.
                                    wait_input(app_log, "resolved ", seen, 6.0)
                                    settle_app(app_log)
                            elif verb == "write":
                                # An external write while the app is open: the watcher reloads the note
                                # and the document goes into conflict (REQ-VLT-5).
                                _, name, rel, text = action
                                target = work_vault / rel
                                target.parent.mkdir(parents=True, exist_ok=True)
                                target.write_text(text, encoding="utf-8")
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
                        if args.scenario in ("pdf-edit", "pdf-form"):
                            # Item 17 / D170: keep the file the app actually wrote, not just a screenshot.
                            name = "pages-edited.pdf" if args.scenario == "pdf-edit" else "form-edited.pdf"
                            edited = work_vault / name
                            if not edited.is_file():
                                raise RuntimeError("the app did not write the edited PDF copy")
                            data = edited.read_bytes()
                            if not data.startswith(b"%PDF-"):
                                raise RuntimeError("the edited copy is not a PDF")
                            (out / name).write_bytes(data)
                            print(f"edited PDF: {len(data)} bytes, header {data[:8]!r}", flush=True)
                        if args.scenario == "image-editor":
                            # D148: keep the actual JPEG XL file the app wrote, not just a screenshot.
                            jxls = list(work_vault.glob("*-edited.jxl"))
                            if not jxls:
                                raise RuntimeError("the app did not write a JPEG XL copy")
                            jxl_data = jxls[0].read_bytes()
                            if not (jxl_data.startswith(b"\xff\x0a") or jxl_data[4:8] == b"JXL "):
                                raise RuntimeError(f"the copy is not JPEG XL: {jxl_data[:8]!r}")
                            (out / jxls[0].name).write_bytes(jxl_data)
                            print(f"JPEG XL: {jxls[0].name}, {len(jxl_data)} bytes", flush=True)
                    finally:
                        teardown_started = time.perf_counter()
                        if process.poll() is None:
                            process.terminate()
                            try:
                                process.wait(timeout=5)
                            except subprocess.TimeoutExpired:
                                process.kill()
                                process.wait(timeout=5)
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
        claims_path = TMP_ROOT / "x11_capture.displays"
        lock_path = TMP_ROOT / "x11_capture.displays.lock"
        try:
            with contextlib.ExitStack() as stack:
                log_name = "sway.log" if index == 0 else f"sway-{index}.log"
                if shards > 1:
                    # Only sway's start and the display probe take the lock: shards must not
                    # mistake one another's Xwayland for their own, but once each has its display
                    # they run their scenarios in parallel.
                    with display_lock(lock_path):
                        def probe(cmd, env=None):
                            return subprocess.run(cmd, env=env or {}, capture_output=True,
                                                  text=True, timeout=30)

                        # A claim from a shard that died is dropped: only displays still answering
                        # are kept, so the claim file never grows past the live sessions.
                        claimed = [display for display in read_claimed_displays(claims_path)
                                   if display_answers(probe, xdotool, display)]
                        before = size_displays(probe, xdotool)
                        sway = stack.enter_context(wayland.HeadlessSway(
                            sway_bin, scratch_dir / "runtime", base, log_name))
                        display = claim_display(sway.run, xdotool, before, claimed)
                        write_claimed_displays(claims_path, claimed + [display])
                else:
                    sway = stack.enter_context(wayland.HeadlessSway(
                        sway_bin, scratch_dir / "runtime", base, log_name))
                    display = xwayland_display(sway.run, xdotool)
                if display is None:
                    raise RuntimeError("sway started Xwayland but no display answered with the headless geometry")
                print(f"Xwayland display: {display}"
                      + (f" (shard {index + 1}/{shards})" if shards > 1 else ""), flush=True)
                count_children(sway)
                BATCH = {"scratch": scratch_dir, "sway": sway, "display": display,
                         "xdotool": xdotool, "identify": identify, "gm": graphicsmagick,
                         "xclip": xclip}
                try:
                    for i, scenario in enumerate(names, 1):
                        one = copy.copy(args)
                        one.scenario = scenario
                        # `--all` always uses the per-scenario sibling, even for a one-name
                        # subset, so a single failed scenario can be re-run alone and the Rust
                        # assertions find the same paths the full suite reads.
                        one.out = str(out_for(scenario, str(base), True))
                        one.portal = args.portal
                        if scenario == "print":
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
                        try:
                            run_capture(one)
                        except Exception as error:
                            raise RuntimeError(
                                f"scenario {scenario!r} failed after "
                                f"{time.monotonic() - started:.1f} s: {error}") from error
                        finally:
                            CURRENT_SCENARIO = None
                            SCENARIO_DEADLINE = None
                        print(f"=== scenario {scenario} done in "
                              f"{time.monotonic() - started:.1f} s ===", flush=True)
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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=None,
                        help="directory for PNGs, logs and manifest.json (not needed with "
                             "--print-steps)")
    parser.add_argument("--vault", default=str(ROOT / "test-vault"))
    parser.add_argument("--app", default=str(ROOT / "target/debug/regolith"))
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
    parser.add_argument("--print-steps", action="store_true",
                        help="print each scenario's resolved pointer steps and exit (D249)")
    args = parser.parse_args()
    if args.print_steps:
        return print_steps(sorted(args.scenarios.split(",")) if args.scenarios else None)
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
