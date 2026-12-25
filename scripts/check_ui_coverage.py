#!/usr/bin/env python3
"""Structural completeness gate for the real-window (XTEST) suite (REQ-QC-2).

Checks, from the sources only:

1. `scripts/x11_capture.py` and `crates/app-ui/tests/x11_capture.rs` declare the same scenarios.
2. Every scenario has at least one step. A wait-only scenario is allowed only as a capture of a
   rendered surface (the diagram scenarios); it must still be asserted below.
3. Every scenario name is referenced outside the Rust scenario list, i.e. some test asserts its
   screenshots or app-log markers. The Rust test file is the only assertion side; a scenario that no
   test reads would run without anyone checking it.
4. Every row of the nine top-level menus (including the diagram and graph rows) is mouse-clicked
   by a named scenario, or listed with a reason in `inventory_buttons.MENU_NOT_RUN` (currently
   empty). The 55 formatting buttons are fully clicked too (delegated to `inventory_buttons.py`).
5. Every clickable control in `window.rs` (buttons, tabs, rows, toolbar entries) is mouse-clicked by
   a named scenario with an asserted log marker, or listed with a reason in
   `inventory_controls.CONTROL_NOT_RUN` (delegated to `inventory_controls.py`).

This is the cheap static half of "run once and validate everything": it cannot prove a click landed,
but it fails when a scenario or button can silently escape the automated run. The runtime half is
`cargo test -p regolith-markdown-app-ui --features x11-capture --test x11_capture`.

    python3 scripts/check_ui_coverage.py
"""

import ast
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

import inventory_buttons  # noqa: E402
import inventory_controls  # noqa: E402
import check_components  # noqa: E402

HARNESS = "scripts/x11_capture.py"
RUST_SUITE = "crates/app-ui/tests/x11_capture.rs"


def python_scenarios(root: pathlib.Path = ROOT) -> dict[str, list[str]]:
    text = (root / HARNESS).read_text(encoding="utf-8")
    body = re.search(r"SCENARIOS: dict\[str, list\[str\]\] = \{(.*)\n\}", text, re.S)
    assert body, f"no SCENARIOS table in {HARNESS}"
    scenarios: dict[str, list[str]] = {}
    block = body.group(1)
    matches = list(re.finditer(r'^    "([a-z0-9-]+)": \[(.*?)^    \],', block, re.S | re.M))
    for match in matches:
        scenarios[match.group(1)] = re.findall(r'"([^"]+)"', match.group(2))
    assert scenarios, f"no scenarios parsed from {HARNESS}"
    return scenarios


def rust_scenarios(root: pathlib.Path = ROOT) -> list[str]:
    text = (root / RUST_SUITE).read_text(encoding="utf-8")
    body = re.search(r"const SCENARIOS: &\[&str\] = &\[(.*?)\];", text, re.S)
    assert body, f"no SCENARIOS list in {RUST_SUITE}"
    return re.findall(r'"([a-z0-9-]+)"', body.group(1))


def assertion_references(root: pathlib.Path = ROOT) -> set[str]:
    """Scenario names referenced from a `#[test]` function body, where the assertions live.

    D358: a name in a comment, in a free helper or in a non-test string is not coverage. Only the
    text of test functions counts, and comments (line and block) are removed first.
    """
    text = (root / RUST_SUITE).read_text(encoding="utf-8")
    text = re.sub(r"const SCENARIOS: &\[&str\] = &\[.*?\];", "", text, flags=re.S)
    # Strip block comments before line comments so `/* ... */` prose cannot satisfy a scenario.
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    text = re.sub(r"//[^\n]*", "", text)
    names: set[str] = set()
    for segment in text.split("#[test]")[1:]:
        body = re.split(r"\n#\[test\]", segment, maxsplit=1)[0]
        names |= set(re.findall(r'"([a-z0-9-]+)"', body))
        names |= set(re.findall(r"x11-screenshots-([a-z0-9-]+)", body))
    return names


def uncovered_buttons(root: pathlib.Path = ROOT) -> list[str]:
    return inventory_buttons.uncovered(root)


POINTER_VERBS = ("click", "clickright", "drag", "drag2", "wheel", "wheelctrl", "move", "doubleclick")
ANCHOR_NAME = re.compile(r"@([a-z0-9_.-]+)")


class FoldConstants(ast.NodeTransformer):
    """Folds `+` and `*` between constants, so a long step can be written as `"word " * 60`.

    Everything else (a name, a call) stays as it is and is refused by `literal_eval`.
    """

    def visit_BinOp(self, node: ast.BinOp) -> ast.AST:
        self.generic_visit(node)
        left, right = node.left, node.right
        if isinstance(left, ast.Constant) and isinstance(right, ast.Constant):
            if isinstance(node.op, ast.Add) and isinstance(left.value, str) and isinstance(right.value, str):
                return ast.copy_location(ast.Constant(left.value + right.value), node)
            if isinstance(node.op, ast.Mult) and isinstance(left.value, str) and isinstance(right.value, int):
                return ast.copy_location(ast.Constant(left.value * right.value), node)
        return node


def harness_tables(root: pathlib.Path = ROOT) -> tuple[dict, dict]:
    """The ANCHORS table and SCENARIOS dict, read as literals from the harness source (D249)."""
    text = (root / HARNESS).read_text(encoding="utf-8")
    values: dict[str, object] = {}
    for node in ast.parse(text).body:
        if isinstance(node, ast.AnnAssign) and getattr(node.target, "id", None) in (
            "ANCHORS",
            "SCENARIOS",
        ):
            values[node.target.id] = ast.literal_eval(FoldConstants().visit(node.value))
    return values.get("ANCHORS", {}), values.get("SCENARIOS", {})


def window_size(root: pathlib.Path = ROOT) -> tuple[int, int]:
    text = (root / HARNESS).read_text(encoding="utf-8")
    match = re.search(r'^SIZE = "(\d+) (\d+)"', text, re.MULTILINE)
    return (int(match.group(1)), int(match.group(2))) if match else (1920, 1080)


def anchor_problems(root: pathlib.Path = ROOT) -> list[str]:
    """D249: every scenario pointer step names an anchor, and every anchor is used and on screen."""
    anchors, scenarios = harness_tables(root)
    width, height = window_size(root)
    problems: list[str] = []
    used: set[str] = set()
    for scenario, actions in scenarios.items():
        for action in actions:
            verb, _, rest = action.partition(":")
            if verb not in POINTER_VERBS:
                continue
            payload = rest.partition("=")[0]
            if not payload.startswith("@"):
                problems.append(f"NUMERIC_STEP {scenario} {action}")
                continue
            names = ANCHOR_NAME.findall(payload)
            if not names:
                problems.append(f"MISSING_ANCHOR {payload}")
            for name in names:
                used.add(name)
                if name not in anchors:
                    problems.append(f"MISSING_ANCHOR {name}")
    for name, (x, y) in anchors.items():
        if name not in used:
            problems.append(f"UNUSED_ANCHOR {name}")
        if not name.startswith("portal.") and not (0 <= x < width and 0 <= y < height):
            problems.append(f"OFF_WINDOW {name}")
    return problems


def report(root: pathlib.Path = ROOT) -> list[str]:
    py = python_scenarios(root)
    rust = rust_scenarios(root)
    refs = assertion_references(root)
    problems: list[str] = []
    for name in sorted(set(py) - set(rust)):
        problems.append(f"MISSING_FROM_RUST {name}")
    for name in sorted(set(rust) - set(py)):
        problems.append(f"EXTRA_IN_RUST {name}")
    for name, actions in py.items():
        if not actions:
            problems.append(f"EMPTY_SCENARIO {name}")
        if name not in refs and name in rust:
            problems.append(f"NO_ASSERTION {name}")
    for button in uncovered_buttons(root):
        problems.append(f"UNCOVERED_BUTTON {button}")
    for problem in inventory_buttons.menu_problems(root):
        problems.append(f"UNCOVERED_MENU {problem}")
    for problem in inventory_controls.control_problems(root):
        problems.append(f"UNCOVERED_CONTROL {problem}")
    problems.extend(anchor_problems(root))
    return problems


def main() -> int:
    py = python_scenarios()
    problems = report()
    # D255: the component ban runs with the coverage gate, so `verify` runs it.
    problems.extend(check_components.problems())
    print(f"SCENARIOS {len(py)}")
    print(f"FORMATTING_BUTTONS {len(inventory_buttons.formatting_button_ids())}")
    print(f"MENU_ROWS {len(inventory_buttons.menu_row_ids())}")
    print(f"CONTROLS {len(inventory_controls.control_ids())}")
    for problem in problems:
        print(problem)
    if problems:
        print(f"UI COVERAGE FAILED: {len(problems)} problem(s)")
        return 1
    print("UI COVERAGE OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
