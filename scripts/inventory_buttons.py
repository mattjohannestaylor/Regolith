#!/usr/bin/env python3
"""REQ-QC-1: every button in `FORMAT_BUTTONS` has a real XTEST click.

This covers the 55-button formatting row built for D192. The button list is read from the model in
`crates/app-ui/src/contract.rs` and the clicks from the `formatting` scenario in
`scripts/x11_capture.py`; nothing is copied by hand. The real-window assertion side lives in
`crates/app-ui/tests/x11_capture.rs::every_formatting_button_is_reachable_by_mouse`, which reads the
same model and requires each click's `formatting <id>` app-log line. This script checks that the
scenario still clicks every button, so a missing click fails before a 17-minute window run.

The remaining app surfaces (menus, PDF toolbar, graph, settings, side panels) are NOT covered yet;
progress.md carries that as open Phase 2 work. Do not describe this script as a whole-app inventory.

    python3 scripts/inventory_buttons.py
    python3 scripts/test_inventory_buttons.py

It prints TOTAL n, COVERED id, UNCOVERED id and ASSERTION present|missing lines and exits 0 when it
could read the sources; the Rust test in `crates/app-ui/tests/` owns the pass/fail verdict.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

CONTRACT = "crates/app-ui/src/contract.rs"
SCENARIOS = "scripts/x11_capture.py"
RUST_SUITE = "crates/app-ui/tests/x11_capture.rs"


def normalized(name: str) -> str:
    """The scenario labels dots as hyphens (`format.undo` is `format-undo`); underscores too."""
    return name.replace(".", "-").replace("_", "-")


def formatting_button_ids(root: pathlib.Path = ROOT) -> list[str]:
    """The ids declared in `FORMAT_BUTTONS`, in row order, and nothing else from the file."""
    text = (root / CONTRACT).read_text(encoding="utf-8")
    start = text.index("pub const FORMAT_BUTTONS")
    end = text.index("pub fn format_button_command", start)
    ids = re.findall(r'\bid:\s*"([^"]+)"', text[start:end])
    assert ids, f"no buttons found in FORMAT_BUTTONS of {CONTRACT}"
    assert len(ids) == len(set(ids)), f"duplicate button id in {CONTRACT}: {ids}"
    return ids


def clicked_names(root: pathlib.Path = ROOT) -> list[str]:
    """The labels of the click actions in the `formatting` scenario, in order."""
    text = (root / SCENARIOS).read_text(encoding="utf-8")
    block = re.search(r'"formatting":\s*\[(.*?)\]', text, re.S)
    assert block, f"no formatting scenario in {SCENARIOS}"
    names = re.findall(r'click(?:right)?:[0-9]+,[0-9]+=([^\s",]+)', block.group(1))
    assert names, f"no click actions in the formatting scenario of {SCENARIOS}"
    return names


def rust_assertion_present(root: pathlib.Path = ROOT) -> bool:
    """The real-window suite must assert every model button's marker, not a hand-written subset."""
    text = (root / RUST_SUITE).read_text(encoding="utf-8")
    return "fn every_formatting_button_is_reachable_by_mouse" in text and (
        "format_buttons()" in text and '"formatting {}"' in text
    )


def uncovered(root: pathlib.Path = ROOT) -> list[str]:
    """Buttons with no click in the scenario, or every button when the log assertion was lost."""
    buttons = formatting_button_ids(root)
    if not rust_assertion_present(root):
        return buttons
    clicked = {normalized(name) for name in clicked_names(root)}
    return [button for button in buttons if normalized(button) not in clicked]


def main() -> int:
    buttons = formatting_button_ids()
    missing = set(uncovered())
    print(f"TOTAL {len(buttons)}")
    print(f"ASSERTION {'present' if rust_assertion_present() else 'missing'}")
    for button in buttons:
        print(("UNCOVERED " if button in missing else "COVERED ") + button)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
