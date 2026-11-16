"""Tests for gen_icons.py. Run with `python3 -m unittest scripts/test_gen_icons.py` (no drawing tool needed)."""

import pathlib
import re
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_icons as g  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent


class GenIconsTests(unittest.TestCase):
    def test_every_size_has_a_file_in_the_icon_theme_layout(self):
        out = pathlib.Path("/x")
        files = g.outputs(out)
        self.assertEqual([s for s, _ in files], list(g.SIZES))
        self.assertEqual(files[0][1], out / "hicolor" / "16x16" / "apps" / "regolith.png")
        self.assertEqual(g.scalable_path(out), out / "hicolor" / "scalable" / "apps" / "regolith.svg")
        self.assertIn(48, g.SIZES, "the size every desktop needs")

    def test_each_tool_gets_the_size_and_the_files_in_the_right_places(self):
        src, dst = pathlib.Path("a.svg"), pathlib.Path("b.png")
        rsvg = g.command("rsvg-convert", src, 64, dst)
        self.assertEqual(rsvg[:5], ["rsvg-convert", "-w", "64", "-h", "64"])
        self.assertEqual(rsvg[-1], "a.svg")
        ink = g.command("inkscape", src, 64, dst)
        self.assertEqual(ink[1], "a.svg")
        self.assertEqual(ink[-1], "b.png")
        magick = g.command("convert", src, 64, dst)
        self.assertIn("64x64", magick)
        with self.assertRaises(ValueError):
            g.command("gimp", src, 64, dst)

    def test_the_vector_source_is_one_svg_with_a_title_and_no_effects(self):
        svg = (ROOT / g.SOURCE).read_text()
        self.assertTrue(svg.lstrip().startswith("<svg"))
        self.assertIn("<title", svg, "a text alternative")
        self.assertIn('viewBox="0 0 512 512"', svg)
        # REQ-VIS-6: no blur, shadow or gradient effects.
        for forbidden in ("<filter", "feGaussianBlur", "feDropShadow", "linearGradient", "radialGradient"):
            self.assertNotIn(forbidden, svg)
        self.assertIsNone(re.search(r"<(image|script|foreignObject)", svg), "nothing that is not plain vector shapes")


if __name__ == "__main__":
    unittest.main()
