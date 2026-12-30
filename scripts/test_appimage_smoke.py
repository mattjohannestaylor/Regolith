"""Tests of the pure layout and staging parts of the AppImage smoke (no AppImage needed).

    python3 -m unittest scripts.test_appimage_smoke
"""

import hashlib
import os
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import appimage_smoke as ais  # noqa: E402

SCRATCH = pathlib.Path(__file__).resolve().parents[2] / "tmp"
VERSION = "1.2.3"


def make_package(root: pathlib.Path, version: str = VERSION) -> tuple[pathlib.Path, pathlib.Path]:
    package = root / f"Regolith-{version}-x86_64-AppImage"
    package.mkdir(parents=True)
    app = package / "Regolith.AppImage"
    app.write_bytes(b"fake appimage bytes")
    app.chmod(0o755)
    digest = hashlib.sha256(app.read_bytes()).hexdigest()
    (package / (app.name + ".sha256")).write_text(f"{digest}  {app.name}\n", encoding="utf-8")
    for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
        (package / name).write_text(name, encoding="utf-8")
    for name in ("Cache", "Logs", "Models", "State"):
        (package / "Data" / name).mkdir(parents=True)
    (package / "Data" / "settings.toml").write_bytes(b"")
    return package, app


class AppImageSmokeTests(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self._temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.root = pathlib.Path(self._temp.name)

    def tearDown(self):
        self._temp.cleanup()

    def test_layout_accepts_a_fresh_package_and_reports_each_drift(self):
        package, app = make_package(self.root)
        found, problems = ais.package_layout_problems(package, VERSION)
        self.assertEqual(found, app)
        self.assertEqual(problems, [])
        self.assertEqual(ais.verify_package(package, VERSION), app)

        wrong_name = package.rename(self.root / "wrong")
        found, problems = ais.package_layout_problems(wrong_name, VERSION)
        self.assertEqual(found, wrong_name / "Regolith.AppImage")
        self.assertTrue(any("package folder" in problem for problem in problems))
        package = wrong_name.rename(package)

        old_inner = package / f"Regolith-{VERSION}-x86_64.AppImage"
        app.rename(old_inner)
        _, problems = ais.package_layout_problems(package, VERSION)
        self.assertTrue(any("top level" in problem for problem in problems))
        self.assertTrue(any("Regolith.AppImage is missing" in problem for problem in problems))
        old_inner.rename(app)

        (package / "Data" / "settings.toml").write_text("theme = 'dark'\n", encoding="utf-8")
        _, problems = ais.package_layout_problems(package, VERSION)
        self.assertTrue(any("settings.toml" in problem for problem in problems))
        (package / "Data" / "settings.toml").write_bytes(b"")

        digest = hashlib.sha256(app.read_bytes()).hexdigest()
        (package / (app.name + ".sha256")).write_text(
            f"{'0' * 64}  {app.name}\n", encoding="utf-8"
        )
        _, problems = ais.package_layout_problems(package, VERSION)
        self.assertTrue(any("checksum" in problem for problem in problems))
        (package / (app.name + ".sha256")).write_text(
            f"{digest}  {app.name}\n", encoding="utf-8"
        )

        (package / "stray.txt").write_text("x\n", encoding="utf-8")
        _, problems = ais.package_layout_problems(package, VERSION)
        self.assertTrue(any("top level" in problem for problem in problems))
        (package / "stray.txt").unlink()

        app.chmod(0o644)
        _, problems = ais.package_layout_problems(package, VERSION)
        self.assertTrue(any("not executable" in problem for problem in problems))

    def test_stage_package_copies_modes_and_refuses_a_wrong_source(self):
        package, app = make_package(self.root)
        staged = ais.stage_package(package, self.root / "staged", VERSION, "x86_64")
        self.assertEqual(staged, self.root / "staged")
        staged_app = staged / app.name
        self.assertTrue(staged_app.is_file())
        self.assertTrue(os.access(staged_app, os.X_OK))
        self.assertEqual(staged_app.read_bytes(), app.read_bytes())
        with self.assertRaises(RuntimeError):
            ais.stage_package(package, self.root / "staged", VERSION, "x86_64")
        bad = self.root / f"Regolith-{VERSION}-arm64-AppImage"
        bad.mkdir()
        with self.assertRaises(RuntimeError):
            ais.stage_package(bad, self.root / "staged2", VERSION, "arm64")

    def test_unexpected_tmp_entries_allows_only_appimage_extract_scratch(self):
        tmp = self.root / "tmp"
        tmp.mkdir()
        self.assertEqual(ais.unexpected_tmp_entries(tmp), [])
        (tmp / "appimage_extracted_1234").mkdir()
        (tmp / "appimage_extracted_1234" / "AppRun").write_text("x", encoding="utf-8")
        self.assertEqual(ais.unexpected_tmp_entries(tmp), [])
        (tmp / "leftover.tmp").write_text("x", encoding="utf-8")
        (tmp / "other").mkdir()
        self.assertEqual(ais.unexpected_tmp_entries(tmp), ["leftover.tmp", "other"])
        self.assertEqual(ais.unexpected_tmp_entries(self.root / "missing"), [])

    def test_sha256_file_matches_hashlib(self):
        path = self.root / "blob"
        path.write_bytes(b"some bytes")
        self.assertEqual(ais.sha256_file(path), hashlib.sha256(b"some bytes").hexdigest())


if __name__ == "__main__":
    SCRATCH.mkdir(parents=True, exist_ok=True)
    unittest.main()
