#!/usr/bin/env python3
"""The component ban (D255): every interactive element of the window is built in
`crates/app-ui/src/window/components.rs`. Elsewhere in `window/` (and the head file `window.rs`)
these fail, one line each as `BANNED <file>:<line> <pattern>`:

- `on_click(` — callers pass a closure to a component instead;
- `Role::Button` — a hand-built button;
- `text_size(px(` — a size outside the type roles (D254);
- a six-digit hex literal — a colour outside the palette;
- `kit_action_button(` / `kit_header_button(` — the old seam the component set replaced.

A file that cannot avoid a pattern is listed in `ALLOWED` with a written reason; an empty reason
fails (`EMPTY_REASON`). Exit 0 when nothing is banned."""
from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WINDOW = "crates/app-ui/src/window.rs"
WINDOW_DIR = "crates/app-ui/src/window"
# The component set itself, and the palette/metrics module that defines the tokens it uses.
EXEMPT = {"components.rs", "state.rs"}

PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("on_click(", re.compile(r"\bon_click\(")),
    ("Role::Button", re.compile(r"Role::Button\b")),
    ("text_size(px(", re.compile(r"text_size\(px\(")),
    ("hex literal", re.compile(r"0x[0-9a-fA-F]{6}\b")),
    ("kit_action_button(", re.compile(r"\bkit_action_button\(")),
    ("kit_header_button(", re.compile(r"\bkit_header_button\(")),
]

# file name -> {pattern name: reason}. Keep this short; every entry is a known exception.
ALLOWED: dict[str, dict[str, str]] = {
    "capture.rs": {
        "hex literal": "the headless capture rig's fixed test colours, not window chrome",
    },
    "diagram.rs": {
        "hex literal": "the example Excalidraw/draw.io scene's own element colours (document data)",
    },
}


def files(root: pathlib.Path = ROOT) -> list[pathlib.Path]:
    out = [root / WINDOW]
    out += sorted((root / WINDOW_DIR).glob("*.rs"))
    return [p for p in out if p.is_file()]


def problems(root: pathlib.Path = ROOT) -> list[str]:
    found: list[str] = []
    for file, reasons in sorted(ALLOWED.items()):
        for pattern, reason in reasons.items():
            if not reason.strip():
                found.append(f"EMPTY_REASON {file} {pattern}")
    for path in files(root):
        if path.name in EXEMPT and path.parent.name == "window":
            continue
        allowed = ALLOWED.get(path.name, {})
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            code = line.split("//", 1)[0]
            for name, pattern in PATTERNS:
                if name in allowed:
                    continue
                if pattern.search(code):
                    rel = path.relative_to(root).as_posix()
                    found.append(f"BANNED {rel}:{number} {name}")
    return found


def main(argv: list[str]) -> int:
    root = pathlib.Path(argv[1]) if len(argv) > 1 else ROOT
    found = problems(root)
    for line in found:
        print(line)
    if found:
        print(f"COMPONENT CHECK FAILED: {len(found)} problem(s)")
        return 1
    print("COMPONENT CHECK OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
