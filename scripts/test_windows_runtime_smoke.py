"""Tests of the pure parts of the Windows runtime smoke (no Windows desktop needed).

    python3 -m unittest scripts.test_windows_runtime_smoke
"""

import hashlib
import os
import pathlib
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import windows_runtime_smoke as smoke  # noqa: E402

SCRATCH = pathlib.Path(__file__).resolve().parents[2] / "tmp"


def bgra_frame(width, height, fill=(0, 0, 0), marks=()):
    pixels = bytearray()
    for y in range(height):
        for x in range(width):
            colour = fill
            for mx, my, mw, mh, mc in marks:
                if mx <= x < mx + mw and my <= y < my + mh:
                    colour = mc
                    break
            red, green, blue = colour
            pixels.extend((blue, green, red, 255))
    return bytes(pixels)


class WindowsRuntimeSmokeTests(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self._temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.root = pathlib.Path(self._temp.name)

    def tearDown(self):
        self._temp.cleanup()

    def test_parse_start_fields_reads_windows_identity(self):
        line = (
            "2026-12-29 12:00:00.000 start    regolith 0.6.4 pid 42 os windows "
            r'arch x86_64 exe C:\Users\me\portable\Regolith.exe cwd C:\Users\me\empty '
            'args ["--test-vault"]'
        )
        fields = smoke.parse_start_fields(line + "\n")
        self.assertEqual(fields["pid"], "42")
        self.assertEqual(fields["os"], "windows")
        self.assertEqual(fields["arch"], "x86_64")
        self.assertEqual(fields["exe"], r"C:\Users\me\portable\Regolith.exe")
        self.assertEqual(fields["cwd"], r"C:\Users\me\empty")
        self.assertEqual(fields["args"], '["--test-vault"]')
        self.assertEqual(smoke.parse_start_fields("nothing\n"), {})

    def test_copy_markers_are_checked_under_data_cache(self):
        data = self.root / "Data"
        copy = data / "Cache" / "test-vaults" / "test-vault-0123456789abcdef"
        copy.mkdir(parents=True)
        log = f"vault    opened a copy of the test vault at {copy}\n"
        self.assertEqual(
            smoke.parse_copy_path(log, "opened a copy of the test vault at ", data), copy
        )
        self.assertEqual(smoke.leftover_copy_entries(data), ["test-vault-0123456789abcdef"])
        wrong = data / "Cache" / "test-vaults" / "not-a-copy"
        with self.assertRaises(RuntimeError):
            smoke.parse_copy_path(
                f"vault    opened a copy of the test vault at {wrong}\n",
                "opened a copy of the test vault at ",
                data,
            )
        with self.assertRaises(RuntimeError):
            smoke.parse_copy_path("no marker\n", "opened a copy of the test vault at ", data)

    def test_screenshot_stats_reject_blank_and_flat_and_accept_varied(self):
        blank = smoke.analyze_bgra(160, 100, bgra_frame(160, 100))
        self.assertTrue(smoke.screenshot_problems(blank))
        flat = smoke.analyze_bgra(160, 100, bgra_frame(160, 100, fill=(240, 240, 240)))
        self.assertTrue(smoke.screenshot_problems(flat))
        marks = [
            (10, 10, 80, 18, (60, 90, 180)),
            (10, 36, 130, 4, (220, 220, 220)),
            (10, 48, 110, 4, (150, 150, 160)),
            (10, 60, 90, 4, (70, 160, 90)),
            (10, 72, 120, 4, (200, 70, 70)),
            (10, 84, 70, 4, (200, 190, 80)),
            (100, 36, 4, 40, (180, 180, 200)),
            (120, 36, 4, 20, (120, 220, 210)),
        ]
        drawn = smoke.analyze_bgra(
            160, 100, bgra_frame(160, 100, fill=(20, 22, 30), marks=marks)
        )
        self.assertEqual(smoke.screenshot_problems(drawn), [])
        path = self.root / "shot.png"
        smoke.write_png(path, 160, 100, bgra_frame(160, 100, fill=(20, 22, 30), marks=marks))
        data = path.read_bytes()
        self.assertTrue(data.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(int.from_bytes(data[16:20], "big"), 160)
        self.assertEqual(int.from_bytes(data[20:24], "big"), 100)

    def test_checksum_requires_exact_ascii_line(self):
        archive = self.root / "release.zip"
        archive.write_bytes(b"archive bytes")
        checksum = archive.with_name(archive.name + ".sha256")
        digest = hashlib.sha256(b"archive bytes").hexdigest()
        checksum.write_bytes(f"{digest}  release.zip\n".encode("ascii"))
        smoke.verify_checksum(archive)
        checksum.write_bytes(f"{digest}  release.zip\r\n".encode("ascii"))
        with self.assertRaises(RuntimeError):
            smoke.verify_checksum(archive)
        checksum.write_bytes(f"{'0' * 64}  release.zip\n".encode("ascii"))
        with self.assertRaises(RuntimeError):
            smoke.verify_checksum(archive)

    def test_layout_problems_accepts_a_fresh_package_and_reports_drift(self):
        version = "1.2.3"
        package = self.root / "Regolith-1.2.3-x86_64-Windows"
        (package / "Bin" / "share" / "icons" / "hicolor").mkdir(parents=True)
        for name in ("Cache", "Logs", "Models", "State"):
            (package / "Data" / name).mkdir(parents=True)
        (package / "Data" / "settings.toml").write_bytes(b"")
        (package / "Regolith.exe").write_bytes(b"MZ executable")
        (package / "Bin" / "pdfium.dll").write_bytes(b"pdfium")
        for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
            (package / name).write_text(name, encoding="utf-8")
        self.assertEqual(smoke.layout_problems(package, version), [])
        self.assertEqual(smoke.data_skeleton_problems(package / "Data"), [])
        (package / "Data" / "settings.toml").write_text("x", encoding="utf-8")
        self.assertTrue(smoke.data_skeleton_problems(package / "Data"))
        (package / "Data" / "settings.toml").write_bytes(b"")
        (package / "stray.txt").write_text("x", encoding="utf-8")
        self.assertTrue(smoke.layout_problems(package, version))
        (package / "stray.txt").unlink()
        (package / "Data" / "Logs" / "run.log").write_text("log\n", encoding="utf-8")
        self.assertEqual(smoke.layout_problems(package, version), [])
        fixed = smoke.snapshot_fixed(package)
        self.assertIn("Regolith.exe", fixed)
        self.assertFalse(any(key.startswith("Data/") for key in fixed))
        (package / "Data" / "Logs" / "run2.log").write_text("log\n", encoding="utf-8")
        self.assertEqual(smoke.snapshot_fixed(package), fixed)
        (package / "Bin" / "pdfium.dll").write_bytes(b"changed")
        self.assertNotEqual(smoke.snapshot_fixed(package), fixed)

    def test_app_environment_isolates_profiles_and_keeps_pdfium_only_for_app(self):
        guards = smoke.make_guards(self.root / "outside")
        base = {
            "PATH": "C:\\Windows\\System32",
            "REGOLITH_DATA_DIR": "C:\\dev\\Data",
            "REGOLITH_LOG_DIR": "C:\\dev\\Logs",
            "REGOLITH_PDFIUM": "C:\\ci\\pdfium.dll",
            "REGOLITH_OCR_DET": "C:\\dev\\det.onnx",
            "USERPROFILE": "C:\\Users\\owner",
            "HOME": "C:\\Users\\owner",
            "HOMEDRIVE": "C:",
            "HOMEPATH": "\\Users\\owner",
            "TEMP": "C:\\Users\\owner\\Temp",
        }
        zip_env = smoke.build_app_env(base, guards, "zip")
        for key in ("REGOLITH_DATA_DIR", "REGOLITH_LOG_DIR", "REGOLITH_PDFIUM",
                    "REGOLITH_OCR_DET", "HOMEDRIVE", "HOMEPATH"):
            self.assertNotIn(key, zip_env)
        self.assertEqual(zip_env["HOME"], str(guards["home"]))
        self.assertEqual(zip_env["USERPROFILE"], str(guards["userprofile"]))
        self.assertEqual(zip_env["APPDATA"], str(guards["appdata"]))
        self.assertEqual(zip_env["LOCALAPPDATA"], str(guards["localappdata"]))
        self.assertEqual(zip_env["TEMP"], str(guards["temp"]))
        self.assertEqual(zip_env["TMP"], str(guards["temp"]))
        self.assertEqual(zip_env["PATH"], "C:\\Windows\\System32")

        data_dir = self.root / "sandbox" / "Data"
        app_env = smoke.build_app_env(base, guards, "app", data_dir)
        self.assertEqual(app_env["REGOLITH_PDFIUM"], "C:\\ci\\pdfium.dll")
        self.assertEqual(app_env["REGOLITH_DATA_DIR"], str(data_dir))
        self.assertEqual(app_env["REGOLITH_LOG_DIR"], str(data_dir / "Logs"))
        with self.assertRaises(RuntimeError):
            smoke.build_app_env(base, guards, "app")

    def test_extract_zip_rejects_unsafe_members_and_extracts_one_root(self):
        bad = self.root / "bad.zip"
        with zipfile.ZipFile(bad, "w") as archive:
            archive.writestr("../escape.txt", b"x")
        with self.assertRaises(RuntimeError):
            smoke.extract_zip(bad, self.root / "bad-out")
        good = self.root / "good.zip"
        with zipfile.ZipFile(good, "w") as archive:
            archive.writestr("Regolith-1.2.3-x86_64-Windows/Data/settings.toml", b"")
            archive.writestr("Regolith-1.2.3-x86_64-Windows/Regolith.exe", b"MZ")
        top = smoke.extract_zip(good, self.root / "good-out")
        self.assertEqual(top.name, "Regolith-1.2.3-x86_64-Windows")
        self.assertTrue((top / "Regolith.exe").is_file())

    def test_guard_entries_lists_anything_written_outside_data(self):
        guards = smoke.make_guards(self.root / "guards")
        baseline = set(smoke.guard_entries(guards))
        self.assertIn("userprofile/AppData/Local", baseline)
        (guards["home"] / ".cache").mkdir()
        (guards["home"] / ".cache" / "leak").write_text("x", encoding="utf-8")
        new = [entry for entry in smoke.guard_entries(guards) if entry not in baseline]
        self.assertEqual(new, ["home/.cache", "home/.cache/leak"])

    def test_shard_phases_cover_the_five_release_runners(self):
        self.assertEqual(
            [smoke.shard_phase(5, index) for index in range(5)],
            ["start", "window", "note", "vault", "full"],
        )
        self.assertEqual(smoke.shard_phase(1, 0), "full")
        for shards, shard in ((0, 0), (3, 0), (5, 5), (5, -1)):
            with self.assertRaises(ValueError):
                smoke.shard_phase(shards, shard)

    def test_guard_creation_uses_exactly_its_named_roots(self):
        guards = smoke.make_guards(self.root / "g2")
        self.assertEqual(sorted(guards), sorted(smoke.GUARD_NAMES))
        self.assertEqual(
            sorted(smoke.guard_entries(guards)),
            ["userprofile/AppData", "userprofile/AppData/Local",
             "userprofile/AppData/LocalLow", "userprofile/AppData/Roaming"],
        )


if __name__ == "__main__":
    SCRATCH.mkdir(parents=True, exist_ok=True)
    unittest.main()
