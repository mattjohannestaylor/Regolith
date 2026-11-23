"""Tests for gen_inter_widths.py. Run with `python3 -m unittest scripts/test_gen_inter_widths.py`."""

import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_inter_widths as g  # noqa: E402


class GenInterWidthsTests(unittest.TestCase):
    def test_only_the_listed_ranges_are_wanted(self):
        self.assertTrue(g.wanted(ord("A")) and g.wanted(0xE9) and g.wanted(0x2026))
        self.assertFalse(g.wanted(0x1F) or g.wanted(0x3042), "controls and kana are not in the table")

    def test_the_table_is_written_as_sorted_rust_rows(self):
        text = g.render([(0x20, 281), (0x41, 700)], [(0x20, 237), (0x41, 720)])
        self.assertIn("pub(crate) static REGULAR: &[(u32, u16)] = &[", text)
        self.assertIn("(0x0020, 281), (0x0041, 700),", text)
        self.assertIn("pub(crate) static BOLD:", text)
        self.assertTrue(text.index("REGULAR") < text.index("BOLD"))

    def test_the_committed_table_is_what_the_fonts_give(self):
        try:
            import fontTools  # noqa: F401
        except ImportError:
            self.skipTest("fontTools is not installed")
        self.assertEqual(g.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()
