#!/usr/bin/env python3
"""Pure tests of the formatting-row inventory check. Run with: python3 scripts/test_inventory_buttons.py"""

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import inventory_buttons as inv  # noqa: E402

CONTRACT = """\
//! a comment naming id: "not.a.button"
pub const FORMAT_BUTTONS: &[FormatButton] = &[
    FormatButton { id: "format.bold", .. },
    FormatButton { id: "format.math_block", .. },
];

pub fn format_button_command(id: &str) -> Option<TransformCommand> { None }
"""

SCENARIOS = """\
SCENARIOS = {
    "formatting": [
        "click:10,20=format-bold",
        "click:30,20=format-math-block",
    ],
    "other": [
        "click:1,2=unrelated",
    ],
}
"""

RUST_SUITE = """\
#[test]
fn every_formatting_button_is_reachable_by_mouse() {
    let buttons = regolith_markdown_app_ui::format_buttons();
    let marker = format!("formatting {}", b.id);
}
"""


class InventoryTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        self.write(inv.CONTRACT, CONTRACT)
        self.write(inv.SCENARIOS, SCENARIOS)
        self.write(inv.RUST_SUITE, RUST_SUITE)

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, relative, text):
        (self.root / relative).write_text(text, encoding="utf-8")

    def test_ids_come_from_the_model_not_from_every_id_in_the_file(self):
        self.assertEqual(
            inv.formatting_button_ids(self.root), ["format.bold", "format.math_block"]
        )

    def test_every_button_with_a_click_is_covered(self):
        self.assertEqual(inv.uncovered(self.root), [])

    def test_a_button_without_a_click_is_reported(self):
        self.write(inv.SCENARIOS, SCENARIOS.replace('        "click:30,20=format-math-block",\n', ""))
        self.assertEqual(inv.uncovered(self.root), ["format.math_block"])

    def test_a_lost_log_assertion_uncovers_every_button(self):
        self.write(inv.RUST_SUITE, "#[test]\nfn something_else() {}\n")
        self.assertEqual(
            inv.uncovered(self.root), ["format.bold", "format.math_block"]
        )

    def test_duplicate_ids_are_rejected(self):
        self.write(
            inv.CONTRACT,
            CONTRACT.replace('"format.math_block"', '"format.bold"'),
        )
        with self.assertRaises(AssertionError):
            inv.formatting_button_ids(self.root)


if __name__ == "__main__":
    unittest.main()
