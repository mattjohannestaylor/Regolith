#!/usr/bin/env python3
"""Pure tests of the formatting-row inventory check. Run with: python3 scripts/test_inventory_buttons.py"""

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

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
    "insert-files": [
        "click:50,20=insert-pdf",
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
            &[
                ("menu.new_tab", |t, w, c| t.new_tab(w, c)),
                ("menu.save", |t, _, c| t.save(c)),
            ],
        ),
    ]
}

/// The visible menu bar (A2).
fn menu_bar() {}
}
"""


class InventoryTests(unittest.TestCase):
    def setUp(self):
        (inv.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        self.write(inv.CONTRACT, CONTRACT)
        self.write(inv.SCENARIOS, SCENARIOS)
        self.write(inv.RUST_SUITE, RUST_SUITE)
        self.write(inv.WINDOW, WINDOW)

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
            self.root / inv.CONTRACT,
            CONTRACT.replace('"format.math_block"', '"format.bold"'),
        )
        with self.assertRaises(AssertionError):
            inv.formatting_button_ids(self.root)


MENU_SCENARIOS = """\
SCENARIOS: dict[str, list[str]] = {
    "menu-rows": [
        "click:10,20=file-new-tab",
        "click:10,30=file-save",
        "click:10,40=format-undo",
        "click:10,50=pdf-zoom-in",
    ],
}
"""

MENU_RUST = """\
#[test]
fn menus() {
    let markers = ["menu item menu.new_tab", "menu item menu.save", "menu item format.undo",
                   "menu item menu.pdf_zoom_in"];
}
"""


class MenuInventoryTests(unittest.TestCase):
    def setUp(self):
        (inv.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        (self.root / inv.WINDOW).write_text(WINDOW, encoding="utf-8")
        (self.root / inv.SCENARIOS).write_text(MENU_SCENARIOS, encoding="utf-8")
        (self.root / inv.RUST_SUITE).write_text(MENU_RUST, encoding="utf-8")

    def tearDown(self):
        self._tmp.cleanup()

    @staticmethod
    def mappings():
        return {
            "menu.new_tab": ("menu-rows", "file-new-tab"),
            "menu.save": ("menu-rows", "file-save"),
            "format.undo": ("menu-rows", "format-undo"),
            "menu.pdf_zoom_in": ("menu-rows", "pdf-zoom-in"),
        }

    def test_rows_come_from_the_menu_definitions(self):
        self.assertEqual(
            inv.menu_row_ids(self.root),
            ["menu.new_tab", "menu.save", "menu.pdf_zoom_in", "format.undo"],
        )

    def test_submenu_rows_are_read_too(self):
        # MENU-3: a leaf inside the Insert submenus is a row and must be gated like a top-level one.
        self.assertIn("format.undo", inv.menu_row_ids(self.root))

    def test_all_mapped_rows_pass(self):
        with mock.patch.dict(inv.MENU_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.MENU_NOT_RUN, {}, clear=True):
            self.assertEqual(inv.menu_problems(self.root), [])

    def test_a_new_row_without_a_click_is_reported(self):
        mapping = {"menu.new_tab": ("menu-rows", "file-new-tab")}
        with mock.patch.dict(inv.MENU_CLICKS, mapping, clear=True), \
                mock.patch.dict(inv.MENU_NOT_RUN, {}, clear=True):
            self.assertEqual(
                inv.menu_problems(self.root),
                [
                    "UNMAPPED_MENU menu.save",
                    "UNMAPPED_MENU menu.pdf_zoom_in",
                    "UNMAPPED_MENU format.undo",
                ],
            )

    def test_a_deleted_click_is_reported(self):
        (self.root / inv.SCENARIOS).write_text(
            MENU_SCENARIOS.replace('        "click:10,30=file-save",\n', ""),
            encoding="utf-8",
        )
        with mock.patch.dict(inv.MENU_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.MENU_NOT_RUN, {}, clear=True):
            self.assertEqual(
                inv.menu_problems(self.root),
                ["MISSING_CLICK menu.save -> menu-rows / file-save"],
            )

    def test_an_assertion_is_required(self):
        (self.root / inv.RUST_SUITE).write_text("fn nothing() {}\n", encoding="utf-8")
        with mock.patch.dict(inv.MENU_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.MENU_NOT_RUN, {}, clear=True):
            self.assertIn("MISSING_MENU_ASSERTION", inv.menu_problems(self.root))

    def test_a_not_run_row_needs_a_reason(self):
        with mock.patch.dict(inv.MENU_CLICKS, {}, clear=True), \
                mock.patch.dict(
                    inv.MENU_NOT_RUN,
                    {"menu.new_tab": "", "menu.save": "needs a system dialog"},
                    clear=True,
                ):
            self.assertEqual(
                inv.menu_problems(self.root),
                [
                    "EMPTY_REASON menu.new_tab",
                    "UNMAPPED_MENU menu.pdf_zoom_in",
                    "UNMAPPED_MENU format.undo",
                ],
            )


if __name__ == "__main__":
    unittest.main()
