"""Tests for gen_icons.py. Run with `python3 -m unittest scripts/test_gen_icons.py` (no drawing tool needed)."""

import pathlib
import re
import subprocess
import sys
import unittest
from unittest import mock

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

    def test_windows_prefers_magick_over_the_other_renderers(self):
        available = {
            "magick": r"C:\ImageMagick\magick.exe",
            "rsvg-convert": r"C:\Program Files\librsvg\rsvg-convert.exe",
            "inkscape": r"C:\Program Files\Inkscape\inkscape.exe",
        }
        self.assertEqual(
            g.find_tool(
                platform="win32",
                which=available.get,
                runner=lambda *a, **k: self.fail("no version probe is needed when magick exists"),
            ),
            "magick",
        )

    def test_windows_does_not_select_system_convert_as_imagemagick(self):
        convert = r"C:\Windows\System32\convert.exe"
        result = subprocess.CompletedProcess([], 0, stdout="Windows convert", stderr="")
        with mock.patch.dict(sys.modules, {"cairosvg": None}):
            self.assertIsNone(
                g.find_tool(
                    platform="win32",
                    which=lambda name: convert if name == "convert" else None,
                    runner=lambda *a, **k: result,
                )
            )

    def test_windows_accepts_bare_convert_only_when_it_reports_imagemagick(self):
        result = subprocess.CompletedProcess(
            [], 0, stdout="Version: ImageMagick 7.1.1-30\n", stderr=""
        )
        calls = []

        def runner(args, **kwargs):
            calls.append(args)
            return result

        with mock.patch.dict(sys.modules, {"cairosvg": None}):
            self.assertEqual(
                g.find_tool(
                    platform="win32",
                    which=lambda name: r"C:\ImageMagick\convert.exe" if name == "convert" else None,
                    runner=runner,
                ),
                "convert",
            )
        self.assertEqual(calls, [[r"C:\ImageMagick\convert.exe", "--version"]])

    def test_imagemagick_probe_rejects_nonzero_exits_and_other_output(self):
        self.assertFalse(
            g.is_imagemagick(
                "convert",
                runner=lambda *a, **k: subprocess.CompletedProcess([], 1, stdout="ImageMagick", stderr=""),
            )
        )
        self.assertFalse(
            g.is_imagemagick(
                "convert",
                runner=lambda *a, **k: subprocess.CompletedProcess([], 0, stdout="not it", stderr=""),
            )
        )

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
