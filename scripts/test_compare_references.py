"""Tests for scripts/compare_references.py (QA-4, D262). Needs ImageMagick's `magick` or `convert`, and `compare`."""

import pathlib
import subprocess
import sys
import tempfile
import unittest.mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import compare_references as c  # noqa: E402


def solid(path: pathlib.Path, colour: str, size: str = "100x100") -> None:
    subprocess.run([c.magick_command(), "-size", size, f"xc:{colour}", str(path)], check=True)


class CompareReferencesTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(dir="/workspace/tmp" if pathlib.Path("/workspace/tmp").is_dir() else None)
        root = pathlib.Path(self.tmp.name)
        self.refs = root / "refs"
        self.caps = root / "caps"
        self.refs.mkdir()
        (self.caps / "x11-screenshots-s").mkdir(parents=True)
        self.table = {"shot": ("s", "a.png")}

    def tearDown(self):
        self.tmp.cleanup()

    def test_identical_images_pass(self):
        solid(self.refs / "shot.png", "#102030")
        solid(self.caps / "x11-screenshots-s" / "a.png", "#102030")
        self.assertEqual(c.check(self.caps, self.refs, self.table), ["OK shot 0"])

    def test_a_one_percent_change_fails(self):
        solid(self.refs / "shot.png", "#102030")
        capture = self.caps / "x11-screenshots-s" / "a.png"
        # 100 of 10,000 pixels (1 %) turn white: over the 0.5 % limit (50 pixels).
        subprocess.run(
            [c.magick_command(), "-size", "100x100", "xc:#102030", "(", "-size", "10x10", "xc:white", ")",
             "-geometry", "+0+0", "-composite", str(capture)],
            check=True,
        )
        lines = c.check(self.caps, self.refs, self.table)
        self.assertEqual(lines, ["DIFFERENT shot 100 > 50"])
        self.assertTrue(capture.with_suffix(".diff.png").is_file(), "the diff image is written beside the capture")

    def test_a_shift_under_the_fuzz_passes(self):
        solid(self.refs / "shot.png", "#102030")
        solid(self.caps / "x11-screenshots-s" / "a.png", "#112131")
        self.assertEqual(c.check(self.caps, self.refs, self.table), ["OK shot 0"])

    def test_masked_bands_do_not_count_but_the_rest_still_does(self):
        # D317: the vault-picker's path lines are masked (they render the random scratch path);
        # a change inside the bands passes, the same change outside them still fails.
        solid(self.refs / "shot.png", "#102030")
        capture = self.caps / "x11-screenshots-s" / "a.png"

        def painted(y: int) -> None:
            subprocess.run(
                [c.magick_command(), "-size", "100x100", "xc:#102030", "(", "-size", "100x50", "xc:white", ")",
                 "-geometry", f"+0+{y}", "-composite", str(capture)],
                check=True,
            )

        with unittest.mock.patch.dict(c.MASK_BANDS, {"shot": [(0, 49)]}):
            painted(0)
            self.assertEqual(c.check(self.caps, self.refs, self.table), ["OK shot 0"])
            painted(50)
            self.assertEqual(c.check(self.caps, self.refs, self.table), ["DIFFERENT shot 5000 > 50"])

    def test_a_missing_reference_fails(self):
        solid(self.caps / "x11-screenshots-s" / "a.png", "#102030")
        self.assertEqual(c.check(self.caps, self.refs, self.table), ["MISSING_REFERENCE shot"])

    def test_a_missing_capture_fails(self):
        solid(self.refs / "shot.png", "#102030")
        lines = c.check(self.caps, self.refs, self.table)
        self.assertTrue(lines[0].startswith("MISSING_CAPTURE shot "), lines)


if __name__ == "__main__":
    unittest.main()
