#!/usr/bin/env python3
"""Pure tests of the UI-coverage gate. Run with: python3 scripts/test_check_ui_coverage.py"""

import pathlib
import sys
import tempfile
import unittest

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
SCENARIOS: dict[str, list[str]] = {
    "formatting": [
        "click:10,20=format-bold",
    ],
    "smoke": [
        "click:10,20=appearance-open",
    ],
}
"""

RUST = """\
const SCENARIOS: &[&str] = &[
    "formatting",
    "smoke",
];

#[test]
fn every_formatting_button_is_reachable_by_mouse() {
    let out = out_dir().with_file_name("x11-screenshots-smoke");
    let _other = out_dir().with_file_name("x11-screenshots-formatting");
    let buttons = regolith_markdown_app_ui::format_buttons();
    let marker = format!("formatting {}", b.id);
}
"""


class CoverageTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        self.write(inv.CONTRACT, CONTRACT)
        self.write(inv.SCENARIOS, HARNESS)
        self.write(inv.RUST_SUITE, RUST)

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, relative, text):
        (self.root / relative).write_text(text, encoding="utf-8")

    def test_a_complete_fixture_has_no_problems(self):
        self.assertEqual(cov.report(self.root), [])

    def test_a_scenario_only_in_python_is_drift(self):
        self.write(inv.SCENARIOS, HARNESS.replace('    "smoke": [', '    "extra": [\n        "click:1,1=x",\n    ],\n    "smoke": ['))
        self.assertIn("MISSING_FROM_RUST extra", cov.report(self.root))

    def test_a_scenario_only_in_rust_is_drift(self):
        self.write(inv.RUST_SUITE, RUST.replace('"smoke",', '"smoke",\n    "ghost",'))
        self.assertIn("EXTRA_IN_RUST ghost", cov.report(self.root))

    def test_a_scenario_with_no_assertion_is_reported(self):
        self.write(inv.RUST_SUITE, RUST.replace("x11-screenshots-smoke", "x11-screenshots-other"))
        self.assertIn("NO_ASSERTION smoke", cov.report(self.root))

    def test_a_name_only_in_a_comment_is_not_an_assertion(self):
        self.write(inv.RUST_SUITE, RUST.replace("x11-screenshots-smoke", "x11-screenshots-other") + "\n// smoke\n")
        self.assertIn("NO_ASSERTION smoke", cov.report(self.root))

    def test_an_empty_scenario_is_reported(self):
        self.write(inv.SCENARIOS, HARNESS.replace('        "click:10,20=appearance-open",\n', ""))
        self.assertIn("EMPTY_SCENARIO smoke", cov.report(self.root))

    def test_a_formatting_button_without_a_click_is_reported(self):
        self.write(inv.CONTRACT, CONTRACT.replace('"format.bold"', '"format.italic"'))
        self.assertIn("UNCOVERED_BUTTON format.italic", cov.report(self.root))


if __name__ == "__main__":
    unittest.main()
