"""Tests for gen_notices.py. Run with `python3 -m unittest scripts/test_gen_notices.py` (no cargo needed)."""

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gen_notices as g  # noqa: E402


class GenNoticesTests(unittest.TestCase):
    def test_workspace_members_are_left_out_and_order_is_by_name(self):
        meta = {
            "workspace_members": ["ws 0.1.0 (path+file:///x)"],
            "packages": [
                {"id": "ws 0.1.0 (path+file:///x)", "name": "ws", "version": "0.1.0", "license": "GPL-3.0"},
                {"id": "z 1.0.0 (registry+x)", "name": "zed", "version": "1.0.0", "license": "MIT"},
                {"id": "a 2.0.0 (registry+x)", "name": "alpha", "version": "2.0.0", "license": "MIT"},
            ],
        }
        names = [p["name"] for p in g.third_party(meta)]
        self.assertEqual(names, ["alpha", "zed"])

    def test_a_permissive_crate_without_its_license_text_stops_the_notices(self):
        pkgs = [{"name": "alpha", "version": "2.0.0", "license": "MIT OR Apache-2.0"}]
        problems = g.find_problems(pkgs, {"alpha 2.0.0": []})
        self.assertEqual(len(problems), 1)
        self.assertIn("alpha 2.0.0", problems[0])

    def test_a_license_free_of_text_needs_no_file(self):
        pkgs = [{"name": "tiny", "version": "0.1.0", "license": "CC0-1.0"}]
        self.assertEqual(g.find_problems(pkgs, {"tiny 0.1.0": []}), [])

    def test_the_license_files_of_a_crate_are_found_and_others_are_not(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            (root / "LICENSE-MIT").write_text("MIT text\n")
            (root / "NOTICE").write_text("notice\n")
            (root / "README.md").write_text("readme\n")
            names = [p.name for p in g.license_files(root)]
            self.assertEqual(names, ["LICENSE-MIT", "NOTICE"])

    def test_the_rendered_notices_carry_each_crate_and_its_text(self):
        with tempfile.TemporaryDirectory() as d:
            lic = pathlib.Path(d) / "LICENSE"
            lic.write_text("Permission is hereby granted\n")
            pkgs = [{"name": "alpha", "version": "2.0.0", "license": "MIT", "repository": "https://example.org/a"}]
            text = g.render(pkgs, {"alpha 2.0.0": [lic]})
            self.assertIn("## alpha 2.0.0", text)
            self.assertIn("License: MIT", text)
            self.assertIn("Source: https://example.org/a", text)
            self.assertIn("Permission is hereby granted", text)


if __name__ == "__main__":
    unittest.main()
