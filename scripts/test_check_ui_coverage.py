#!/usr/bin/env python3
"""Pure tests of the UI-coverage gate. Run with: python3 scripts/test_check_ui_coverage.py"""

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import check_ui_coverage as cov  # noqa: E402
import inventory_buttons as inv  # noqa: E402

CONTRACT = """\
pub const FORMAT_BUTTONS: &[FormatButton] = &[
    FormatButton { id: "format.bold", .. },
];

pub fn format_button_command(id: &str) -> Option<TransformCommand> { None }
"""

HARNESS = """\
ANCHORS: dict[str, tuple[int, int]] = {
    "tb.bold": (10, 20),
    "menu.file": (10, 20),
    "menurow.file.new_tab": (10, 30),
}

SCENARIOS: dict[str, list[str]] = {
    "formatting": [
        "click:@tb.bold=format-bold",
    ],
    "insert-files": [
        "click:@tb.bold=insert-pdf",
    ],
    "smoke": [
        "click:@menu.file=appearance-open",
        "click:@menurow.file.new_tab=menu-new-tab",
    ],
}
"""

WINDOW = """\
static VIEW_PDF: &[MenuRow] = &[
    ("menu.pdf_zoom_in", |t, _, c| t.pdf_zoom_in(c)),
];

static INSERT_HISTORY: &[MenuRow] = &[
    ("format.undo", run),
];

impl RootView {
fn menu_definitions() -> [MenuDef; 1] {
    [
        (
            MenuId::File,
            "menu.file",
            &[("menu.new_tab", |t, w, c| t.new_tab(w, c))],
        ),
    ]
}

/// The visible menu bar (A2).
fn menu_bar() {}
}
"""

RUST = """\
const SCENARIOS: &[&str] = &[
    "formatting",
    "insert-files",
    "smoke",
];

#[test]
fn every_formatting_button_is_reachable_by_mouse() {
    let out = out_dir().with_file_name("x11-screenshots-smoke");
    let _other = out_dir().with_file_name("x11-screenshots-formatting");
    let _files = out_dir().with_file_name("x11-screenshots-insert-files");
    let buttons = regolith_markdown_app_ui::format_buttons();
    let marker = format!("formatting {}", b.id);
    let menu = "menu item menu.new_tab";
    let pdf = "menu item menu.pdf_zoom_in";
    let insert = "menu item format.undo";
}
"""


class CoverageTests(unittest.TestCase):
    def setUp(self):
        (inv.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        self.write(inv.CONTRACT, CONTRACT)
        self.write(inv.SCENARIOS, HARNESS)
        self.write(inv.RUST_SUITE, RUST)
        self.write(inv.WINDOW, WINDOW)

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, relative, text):
        (self.root / relative).write_text(text, encoding="utf-8")

    def report(self, controls=None):
        # The fixture has three menu rows (one top-level, one PDF submenu row and one Insert
        # submenu row); each maps onto a click the smoke scenario already makes. Keep the real
        # 34-row mapping out of it. The control inventory has its own fixture tests
        # (test_inventory_controls.py); here it is replaced so this file tests only
        # scenario/menu drift.
        problems = [] if controls is None else controls
        with mock.patch.dict(
            inv.MENU_CLICKS,
            {
                "menu.new_tab": ("smoke", "menu-new-tab"),
                "menu.pdf_zoom_in": ("smoke", "menu-new-tab"),
                "format.undo": ("smoke", "menu-new-tab"),
            },
            clear=True,
        ), mock.patch.dict(inv.MENU_NOT_RUN, {}, clear=True), mock.patch.object(
            cov.inventory_controls, "control_problems", lambda root: problems
        ):
            return cov.report(self.root)

    def test_a_complete_fixture_has_no_problems(self):
        self.assertEqual(self.report(), [])

    def test_a_scenario_only_in_python_is_drift(self):
        self.write(inv.SCENARIOS, HARNESS.replace('    "smoke": [', '    "extra": [\n        "click:@menu.file=x",\n    ],\n    "smoke": ['))
        self.assertIn("MISSING_FROM_RUST extra", self.report())

    def test_a_scenario_only_in_rust_is_drift(self):
        self.write(inv.RUST_SUITE, RUST.replace('"smoke",', '"smoke",\n    "ghost",'))
        self.assertIn("EXTRA_IN_RUST ghost", self.report())

    def test_a_scenario_with_no_assertion_is_reported(self):
        self.write(inv.RUST_SUITE, RUST.replace("x11-screenshots-smoke", "x11-screenshots-other"))
        self.assertIn("NO_ASSERTION smoke", self.report())

    def test_a_name_only_in_a_comment_is_not_an_assertion(self):
        self.write(inv.RUST_SUITE, RUST.replace("x11-screenshots-smoke", "x11-screenshots-other") + "\n// smoke\n")
        self.assertIn("NO_ASSERTION smoke", self.report())

    def test_an_empty_scenario_is_reported(self):
        self.write(
            inv.SCENARIOS,
            HARNESS.replace(
                '        "click:@menu.file=appearance-open",\n'
                '        "click:@menurow.file.new_tab=menu-new-tab",\n',
                "",
            ),
        )
        self.assertIn("EMPTY_SCENARIO smoke", self.report())

    def test_a_control_without_a_click_is_reported(self):
        self.assertIn(
            "UNCOVERED_CONTROL UNMAPPED_CONTROL extra",
            self.report(["UNMAPPED_CONTROL extra"]),
        )

    def test_a_formatting_button_without_a_click_is_reported(self):
        self.write(inv.CONTRACT, CONTRACT.replace('"format.bold"', '"format.italic"'))
        self.assertIn("UNCOVERED_BUTTON format.italic", self.report())

    # --- D249: the anchor table --------------------------------------------------------------
    def test_an_unused_anchor_is_reported(self):
        self.write(inv.SCENARIOS, HARNESS.replace(
            '    "menu.file": (10, 20),',
            '    "menu.file": (10, 20),\n    "side.unused": (5, 5),',
        ))
        self.assertIn("UNUSED_ANCHOR side.unused", self.report())

    def test_a_step_naming_a_missing_anchor_is_reported(self):
        self.write(inv.SCENARIOS, HARNESS.replace("click:@menu.file=", "click:@menu.gone="))
        self.assertIn("MISSING_ANCHOR menu.gone", self.report())

    def test_a_numeric_step_inside_a_scenario_is_reported(self):
        self.write(inv.SCENARIOS, HARNESS.replace(
            '"click:@menu.file=appearance-open"', '"click:10,20=appearance-open"'))
        self.assertTrue(any(problem.startswith("NUMERIC_STEP smoke")
                            for problem in self.report()))

    def test_an_anchor_outside_the_window_is_reported(self):
        self.write(inv.SCENARIOS, HARNESS.replace(
            '"menu.file": (10, 20)', '"menu.file": (2000, 20)'))
        self.assertIn("OFF_WINDOW menu.file", self.report())

    def test_a_portal_anchor_may_sit_outside_the_window(self):
        self.write(inv.SCENARIOS, HARNESS.replace(
            '"menu.file": (10, 20)', '"portal.home": (2000, 20)').replace(
            "click:@menu.file=", "click:@portal.home="))
        self.assertNotIn("OFF_WINDOW portal.home", self.report())


class ComputedSteps(unittest.TestCase):
    """A step may repeat or join constant text; anything that has to be run is refused."""

    def tables(self, step: str) -> tuple[dict, dict]:
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            path = root / cov.HARNESS
            path.parent.mkdir(parents=True)
            path.write_text(
                "ANCHORS: dict = {}\nSCENARIOS: dict = {'one': [" + step + "]}\n", encoding="utf-8"
            )
            return cov.harness_tables(root)

    def test_joined_and_repeated_text_is_read(self) -> None:
        _, scenarios = self.tables("'write:A.md|' + 'ab ' * 3 + 'end=made'")
        self.assertEqual(scenarios, {"one": ["write:A.md|ab ab ab end=made"]})

    def test_a_name_or_a_call_is_refused(self) -> None:
        for step in ("'a' + other", "str(1)", "'a' * count"):
            with self.assertRaises(ValueError):
                self.tables(step)


if __name__ == "__main__":
    unittest.main()
