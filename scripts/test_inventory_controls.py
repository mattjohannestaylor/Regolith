#!/usr/bin/env python3
"""Pure tests of the clickable-control inventory. Run with: python3 scripts/test_inventory_controls.py"""

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import inventory_controls as inv  # noqa: E402

WINDOW = """\
pub fn bar() {
    div()
        .id("alpha")
        .on_click(cx.listener(|this, _, _, cx| this.alpha(cx)));
    div()
        .id("long")
        .on_mouse_move(cx.listener(|this, ev, _, cx| {
            this.move_it(ev, cx);
        }))
        .on_click(cx.listener(|this, _, _, cx| this.long(cx)));
    div()
        .id("drag")
        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.drag(cx)));
    div()
        .id(format!("property-row-{i}"))
        .on_click(cx.listener(|this, _, _, cx| this.row(i, cx)));
    div()
        .id(("pair", i))
        .on_click(cx.listener(|this, _, _, cx| this.pair(i, cx)));
    div()
        .id(id)
        .on_click(cx.listener(|this, _, _, cx| this.helper(cx)));
    div()
        .id(SharedString::from(format!("pdf-edit-{:?}", op)))
        .on_click(cx.listener(|this, _, _, cx| this.edit(cx)));
    bar.child(button(
        "img-one",
        label,
        action,
    ));
}

fn buttons() {
    self.pdf_edit_button(PdfEditOp::DeletePage, label, SharedString::from(format!(
        "pdf-edit-{:?}",
        PdfEditOp::DeletePage
    )));
    self.pdf_cluster_chevron(cluster, SharedString::from(format!(
        "pdf-tool-{:?}-more",
        PdfToolCluster::Page
    )));
}
"""

SCENARIO_FILE = """\
SCENARIOS: dict[str, list[str]] = {
    "alpha": [
        "click:10,20=alpha-press",
    ],
    "rows": [
        "click:10,20=row-press",
    ],
}
"""

RUST = """\
#[test]
fn clicks() {
    for marker in [
        "alpha happened",
        "long happened",
        "drag happened",
        "row happened",
        "pair happened",
        "pdf-edit DeletePage happened",
    ] {
        assert!(logs.contains(marker));
    }
    let _ = ("img-one happened", "pdf toolbar Page");
}
"""


class ControlInventoryTests(unittest.TestCase):
    def setUp(self):
        (inv.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / "crates/app-ui/src").mkdir(parents=True)
        (self.root / "crates/app-ui/tests").mkdir(parents=True)
        (self.root / "scripts").mkdir()
        (self.root / inv.WINDOW).write_text(WINDOW, encoding="utf-8")
        (self.root / inv.SCENARIOS).write_text(SCENARIO_FILE, encoding="utf-8")
        (self.root / inv.RUST_SUITE).write_text(RUST, encoding="utf-8")

    def tearDown(self):
        self._tmp.cleanup()

    @staticmethod
    def mappings():
        return {
            "alpha": ("alpha", "alpha happened"),
            "long": ("rows", "long happened"),
            "drag": ("rows", "drag happened"),
            "property-row": ("rows", "row happened"),
            "pair": ("rows", "pair happened"),
            "img-one": ("alpha", "img-one happened"),
            "pdf-edit-DeletePage": ("alpha", "pdf-edit DeletePage happened"),
            "pdf-tool-Page-more": ("alpha", "pdf toolbar Page"),
        }

    def test_ids_come_from_mouse_handlers_and_helper_call_sites(self):
        self.assertEqual(
            inv.control_ids(self.root),
            [
                "alpha",
                "drag",
                "img-one",
                "long",
                "pair",
                "pdf-edit-DeletePage",
                "pdf-tool-Page-more",
                "property-row",
            ],
        )

    def test_a_complete_map_passes(self):
        with mock.patch.dict(inv.CONTROL_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            self.assertEqual(inv.control_problems(self.root), [])

    def test_a_new_control_without_a_click_is_reported(self):
        mapping = self.mappings()
        del mapping["pair"]
        with mock.patch.dict(inv.CONTROL_CLICKS, mapping, clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            self.assertEqual(inv.control_problems(self.root), ["UNMAPPED_CONTROL pair"])

    def test_a_press_only_control_is_inventoried(self):
        mapping = self.mappings()
        del mapping["drag"]
        with mock.patch.dict(inv.CONTROL_CLICKS, mapping, clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            self.assertEqual(inv.control_problems(self.root), ["UNMAPPED_CONTROL drag"])

    def test_a_deleted_click_is_reported(self):
        (self.root / inv.SCENARIOS).write_text(
            SCENARIO_FILE.replace('    "rows": [\n        "click:10,20=row-press",\n    ],\n', ""),
            encoding="utf-8",
        )
        with mock.patch.dict(inv.CONTROL_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            self.assertIn(
                "UNKNOWN_SCENARIO property-row -> rows",
                inv.control_problems(self.root),
            )

    def test_a_marker_only_in_a_comment_is_not_an_assertion(self):
        (self.root / inv.RUST_SUITE).write_text(
            "// alpha happened and row happened and img-one happened\nfn nothing() {}\n",
            encoding="utf-8",
        )
        with mock.patch.dict(inv.CONTROL_CLICKS, self.mappings(), clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            problems = inv.control_problems(self.root)
        self.assertIn(
            "MISSING_CONTROL_ASSERTION alpha -> 'alpha happened'", problems
        )

    def test_a_stale_mapping_is_reported(self):
        mapping = self.mappings()
        mapping["gone"] = ("alpha", "alpha happened")
        with mock.patch.dict(inv.CONTROL_CLICKS, mapping, clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {}, clear=True):
            self.assertEqual(inv.control_problems(self.root), ["STALE_CONTROL gone"])

    def test_a_not_run_control_needs_a_reason(self):
        mapping = self.mappings()
        del mapping["pair"]
        with mock.patch.dict(inv.CONTROL_CLICKS, mapping, clear=True), \
                mock.patch.dict(inv.CONTROL_NOT_RUN, {"pair": "  "}, clear=True):
            self.assertEqual(inv.control_problems(self.root), ["EMPTY_REASON pair"])


class MarkerLogTests(unittest.TestCase):
    def test_a_marker_absent_from_the_scenario_log_is_reported(self):
        (inv.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=inv.ROOT.parent / "tmp") as scratch:
            run = pathlib.Path(scratch)
            log = run / "x11-screenshots-alpha" / "app-log"
            log.mkdir(parents=True)
            (log / "app.log").write_text("alpha happened\n", encoding="utf-8")
            with mock.patch.dict(
                inv.CONTROL_CLICKS,
                {"alpha": ("alpha", "alpha happened"), "property-row": ("rows", "row happened")},
                clear=True,
            ):
                problems = inv.marker_missing(inv.ROOT, run)
        # A scenario with no log at all gets one reason; a log without the marker gets another.
        self.assertEqual(problems, ["NO_LOG property-row -> rows"])


if __name__ == "__main__":
    unittest.main()
