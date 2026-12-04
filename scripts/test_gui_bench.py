"""Tests of the GUI benchmark's parsing and verdicts (no compositor needed).

    python3 -m unittest scripts.test_gui_bench
"""

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gui_bench as g  # noqa: E402


LOG = """\
2026-12-04 21:48:55.176 perf     action open blocks/Rich blocks.md in 3.9 ms
2026-12-04 21:48:55.182 perf     first frame after 9 ms
2026-12-04 21:49:04.608 perf     action edit in 1.2 ms
2026-12-04 21:49:05.866 perf     action edit in 1.3 ms
2026-12-04 21:49:09.831 perf     action edit in 1.3 ms
2026-12-04 21:49:12.412 perf     action save in 0.2 ms
2026-12-04 21:49:14.000 perf     window 83 frames in 10.0 s: 81 drawn in 9.67 active s \
(8.4 fps), build avg 0.3 ms, max 0.5 ms, gap max 300.7 ms, input max 16 ms, slow 0, \
budget 16 ms, rss 260 MB
[shape] 60 lines at 712 px in 2.1 ms
[shape] 60 lines at 712 px in 2.2 ms
[shape] 60 lines at 712 px in 2.0 ms
"""


def row(name, *, open_ms=1.0, edits=3, median=2.0, shapes=3, frames=10, slow=0,
        loaded=True):
    return {
        "scenario": name, "tab": "Note.md", "loaded": loaded, "open_ms": open_ms,
        "edits": edits,
        "edit_median": median, "edit_max": median, "shapes": shapes, "shape_median": 2.0,
        "frames": frames, "build_avg": 0.3, "build_max": 0.5, "slow": slow, "rss": 260,
    }


class GuiBenchTests(unittest.TestCase):
    def test_the_app_lines_are_parsed_into_the_numbers_the_report_needs(self):
        parsed = g.parse_log(LOG)
        self.assertEqual(parsed["opens"], [3.9])
        self.assertEqual(parsed["edits"], [1.2, 1.3, 1.3])
        self.assertEqual(len(parsed["shapes"]), 3)
        self.assertEqual(len(parsed["summaries"]), 1)
        summary = parsed["summaries"][0]
        self.assertEqual((summary["frames"], summary["slow"], summary["rss"]), (83, 0, 260))
        report = g.row_for("bench-note", "blocks/Rich blocks.md",
                           "action open blocks/Rich blocks.md", LOG, parsed)
        self.assertTrue(report["loaded"])
        self.assertEqual(report["open_ms"], 3.9)
        self.assertEqual(report["edits"], 3)
        self.assertEqual(report["edit_median"], 1.3)
        self.assertEqual(report["shapes"], 3)
        self.assertEqual(report["slow"], 0)

    def test_an_idle_or_separate_frame_summary_is_not_counted_as_a_pacing_window(self):
        text = ("perf     window idle for 10.0 s, no frames, rss 250 MB\n"
                "perf     window 2 separate frames in 10.0 s (no continuous drawing), "
                "build max 0.4 ms, rss 250 MB\n")
        self.assertEqual(g.parse_log(text)["summaries"], [])

    def test_one_shape_per_edit_passes_and_many_shapes_per_edit_fails(self):
        good = [row("bench-note", edits=30, shapes=34), row("bench-vault-1", edits=30, shapes=34),
                row("bench-vault-2k", edits=30, shapes=34)]
        self.assertEqual(g.problems(good, 320.0), [])
        bad = [row("bench-note", edits=10, shapes=45), row("bench-vault-1", edits=10, shapes=11),
               row("bench-vault-2k", edits=10, shapes=11)]
        found = g.problems(bad, 320.0)
        self.assertTrue(any("45 shapes for 10 edits" in problem for problem in found), found)

    def test_a_lost_shape_record_is_a_failure_not_a_pass(self):
        rows = [row("bench-note", edits=30, shapes=2), row("bench-vault-1", edits=30, shapes=31),
                row("bench-vault-2k", edits=30, shapes=31)]
        found = g.problems(rows, 320.0)
        self.assertTrue(any("REGOLITH_SHAPE_DEBUG" in problem for problem in found), found)

    def test_the_shape_time_is_held_to_the_keystroke_budget_too(self):
        rows = [dict(row("bench-note"), shape_median=40.0), row("bench-vault-1"),
                row("bench-vault-2k")]
        found = g.problems(rows, 16.0)
        self.assertTrue(any("shape median 40.0 ms" in problem for problem in found), found)

    def test_an_edit_over_the_budget_is_named_with_its_number(self):
        bad = [row("bench-note", median=25.0), row("bench-vault-1", median=1.0),
               row("bench-vault-2k", median=1.0)]
        found = g.problems(bad, 16.0)
        self.assertTrue(any("edit median 25.0 ms" in problem for problem in found), found)

    def test_typing_in_a_large_vault_may_not_cost_twice_the_small_one(self):
        rows = [row("bench-note"), row("bench-vault-1"), dict(row("bench-vault-2k"),
                                                              shape_median=9.0)]
        rows[1]["shape_median"] = 2.0
        rows[0]["shape_median"] = 2.0
        found = g.problems(rows, 320.0)
        self.assertTrue(any("2,000-note vault" in problem for problem in found), found)
        rows[-1]["shape_median"] = 5.9  # exactly at 2 x 2.0 + 2.0
        self.assertEqual(g.problems(rows, 320.0), [])

    def test_a_run_that_never_opened_its_file_is_a_failure(self):
        found = g.problems([row("bench-pdf", loaded=False, open_ms=None, edits=0, shapes=0)], 16.0)
        self.assertTrue(any("never logged that it loaded" in problem for problem in found), found)

    def test_a_run_without_a_pacing_summary_is_a_failure(self):
        found = g.problems([row("bench-note", frames=None, edits=0, shapes=0)], 16.0)
        self.assertTrue(any("no ten-second frame summary" in problem for problem in found), found)

    def test_a_skipped_row_is_reported_but_not_judged(self):
        rows = [{"scenario": "bench-pdf", "tab": "attachments/pages.pdf",
                 "skipped": "set REGOLITH_PDFIUM"}]
        self.assertEqual(g.problems(rows, 16.0), [])
        text = g.report(rows, [], 16.0, dev=False)
        self.assertIn("NOT RUN: set REGOLITH_PDFIUM", text)

    def test_the_table_names_the_budget_it_used(self):
        text = g.report([row("bench-note")], [], 320.0, dev=True)
        self.assertIn("keystroke budget used: 320 ms", text)
        self.assertIn("scaled by 20", text)
        self.assertIn("PASS", text)


if __name__ == "__main__":
    unittest.main()
