"""Tests of the pure preparation and wrapper parts of the release artifact suite.

    python3 -m unittest scripts.test_artifact_suite
"""

import hashlib
import io
import os
import pathlib
import sys
import tarfile
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import artifact_suite as suite  # noqa: E402

SCRATCH = pathlib.Path(__file__).resolve().parents[2] / "tmp"
VERSION = "1.2.3"
PACKAGE = f"Regolith-{VERSION}-x86_64-Tarball"


def add_tarball_entry(archive: tarfile.TarFile, name: str, data: bytes = b"", mode: int = 0o644):
    info = tarfile.TarInfo(name)
    info.mode = mode
    if name.endswith("/"):
        info.type = tarfile.DIRTYPE
        archive.addfile(info)
        return
    info.size = len(data)
    archive.addfile(info, io.BytesIO(data))


def make_tarball(root: pathlib.Path, unsafe: bool = False) -> tuple[pathlib.Path, pathlib.Path]:
    archive_path = root / f"{PACKAGE}.tar.gz"
    with tarfile.open(archive_path, "w:gz") as archive:
        if unsafe:
            add_tarball_entry(archive, "../escape.txt", b"x")
        else:
            add_tarball_entry(archive, f"{PACKAGE}/", mode=0o755)
            add_tarball_entry(archive, f"{PACKAGE}/Regolith", b"binary", 0o755)
            add_tarball_entry(archive, f"{PACKAGE}/README.md", b"readme")
            add_tarball_entry(archive, f"{PACKAGE}/LICENSE.md", b"licence")
            add_tarball_entry(archive, f"{PACKAGE}/DEPENDENCIES.md", b"deps")
            add_tarball_entry(archive, f"{PACKAGE}/Bin/", mode=0o755)
            add_tarball_entry(archive, f"{PACKAGE}/Bin/libpdfium.so", b"pdfium", 0o755)
            add_tarball_entry(archive, f"{PACKAGE}/Bin/share/icons/hicolor/", mode=0o755)
            add_tarball_entry(archive, f"{PACKAGE}/Data/", mode=0o755)
            for name in ("Cache", "Logs", "Models", "State"):
                add_tarball_entry(archive, f"{PACKAGE}/Data/{name}/", mode=0o755)
            add_tarball_entry(archive, f"{PACKAGE}/Data/settings.toml", b"")
    digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
    archive_path.with_name(archive_path.name + ".sha256").write_bytes(
        f"{digest}  {archive_path.name}\n".encode("ascii")
    )
    return archive_path, root / PACKAGE


def make_appimage_zip(root: pathlib.Path) -> pathlib.Path:
    package_name = f"Regolith-{VERSION}-x86_64-AppImage"
    app_name = "Regolith.AppImage"
    app_bytes = b"fake appimage"
    digest = hashlib.sha256(app_bytes).hexdigest()
    archive_path = root / f"{package_name}.zip"
    with zipfile.ZipFile(archive_path, "w") as archive:
        archive.writestr(f"{package_name}/", b"")
        info = zipfile.ZipInfo(f"{package_name}/{app_name}")
        info.external_attr = (0o100755 << 16)
        archive.writestr(info, app_bytes)
        archive.writestr(
            f"{package_name}/{app_name}.sha256", f"{digest}  {app_name}\n".encode("ascii")
        )
        for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
            archive.writestr(f"{package_name}/{name}", name.encode("utf-8"))
        archive.writestr(f"{package_name}/Data/", b"")
        for name in ("Cache", "Logs", "Models", "State"):
            archive.writestr(f"{package_name}/Data/{name}/", b"")
        archive.writestr(f"{package_name}/Data/settings.toml", b"")
    digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
    archive_path.with_name(archive_path.name + ".sha256").write_bytes(
        f"{digest}  {archive_path.name}\n".encode("ascii")
    )
    return archive_path


class ArtifactSuiteTests(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self._temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.root = pathlib.Path(self._temp.name)

    def tearDown(self):
        self._temp.cleanup()

    def test_verify_checksum_requires_exact_ascii_line(self):
        path = self.root / "artifact.bin"
        path.write_bytes(b"artifact")
        checksum = path.with_name(path.name + ".sha256")
        digest = hashlib.sha256(b"artifact").hexdigest()
        checksum.write_bytes(f"{digest}  artifact.bin\n".encode("ascii"))
        suite.verify_checksum(path)
        checksum.write_bytes(f"{digest}  artifact.bin\n".encode("ascii") + b"extra")
        with self.assertRaises(RuntimeError):
            suite.verify_checksum(path)
        checksum.unlink()
        with self.assertRaises(RuntimeError):
            suite.verify_checksum(path)

    def test_extract_tarball_keeps_modes_and_refuses_unsafe_members(self):
        archive_path, expected = make_tarball(self.root)
        top = suite.extract_tarball(archive_path, self.root / "extract")
        self.assertEqual(top.name, expected.name)
        self.assertTrue(os.access(top / "Regolith", os.X_OK))
        self.assertEqual((top / "Bin" / "libpdfium.so").read_bytes(), b"pdfium")
        bad_root = self.root / "bad"
        bad_root.mkdir()
        bad_archive, _ = make_tarball(bad_root, unsafe=True)
        with self.assertRaises(RuntimeError):
            suite.extract_tarball(bad_archive, self.root / "bad-extract")

    def test_portable_smoke_commands_are_per_channel(self):
        tarball_cmd = suite.portable_smoke_command("tarball", self.root)
        self.assertEqual(tarball_cmd[1:3], [str(suite.ROOT / "scripts" / "release_smoke.py"), "--install"])
        self.assertEqual(tarball_cmd[3], str(self.root))
        appimage_cmd = suite.portable_smoke_command("appimage", self.root)
        self.assertEqual(
            appimage_cmd[1:3], [str(suite.ROOT / "scripts" / "appimage_smoke.py"), "--package"]
        )
        with self.assertRaises(RuntimeError):
            suite.portable_smoke_command("deb", self.root)

    def test_wrapper_keeps_scenario_data_root_and_hides_ci_pdfium(self):
        wrapper = self.root / "wrapper.sh"
        suite.write_wrapper(wrapper, self.root / "artifact", "tarball")
        text = wrapper.read_text(encoding="utf-8")
        self.assertIn("unset REGOLITH_PDFIUM REGOLITH_PDFIUM_LIB", text)
        self.assertIn('export REGOLITH_DATA_DIR="${XDG_STATE_HOME:?}/regolith"', text)
        self.assertNotIn("APPIMAGE_EXTRACT_AND_RUN", text)
        self.assertTrue(os.access(wrapper, os.X_OK))
        suite.write_wrapper(wrapper, self.root / "artifact", "appimage")
        appimage_wrapper = wrapper.read_text(encoding="utf-8")
        self.assertIn("APPIMAGE_EXTRACT_AND_RUN=1", appimage_wrapper)
        self.assertIn('mkdir -p "${XDG_STATE_HOME:?}/appimage-tmp"', appimage_wrapper)
        self.assertIn('export TMPDIR="${XDG_STATE_HOME:?}/appimage-tmp"', appimage_wrapper)
        self.assertIn('export XDG_DATA_HOME="${XDG_STATE_HOME:?}/appimage-xdg-data"', appimage_wrapper)
        self.assertIn('mkdir -p "${XDG_DATA_HOME:?}"', appimage_wrapper)

    def test_install_ocr_models_copies_both_files_into_the_artifact_data(self):
        package = self.root / "package"
        package.mkdir()
        models = self.root / "models"
        models.mkdir()
        for name in ("text-detection.onnx", "text-recognition.onnx"):
            (models / name).write_bytes(name.encode("ascii"))
        result = suite.install_ocr_models(package, models)
        self.assertIsNotNone(result)
        det, rec = result
        self.assertEqual(det, package / "Data" / "Models" / "text-detection.onnx")
        self.assertEqual(rec, package / "Data" / "Models" / "text-recognition.onnx")
        self.assertEqual(det.read_bytes(), b"text-detection.onnx")
        self.assertEqual(rec.read_bytes(), b"text-recognition.onnx")
        self.assertIsNone(suite.install_ocr_models(package, None))
        (models / "text-recognition.onnx").unlink()
        with self.assertRaises(RuntimeError):
            suite.install_ocr_models(package, models)

    def test_prepare_artifact_extracts_tarball_and_selects_bundled_marker(self):
        archive_path, _ = make_tarball(self.root)
        staging = self.root / "staging"
        prepared = suite.prepare_artifact("tarball", archive_path, staging, VERSION)
        self.assertEqual(prepared["executable"], prepared["package"] / "Regolith")
        self.assertEqual(
            prepared["pdfium_marker"], prepared["package"] / "Bin" / "libpdfium.so"
        )
        self.assertTrue(prepared["wrapper"].is_file())
        self.assertEqual(prepared["models"], None)

    def test_prepare_artifact_verifies_appimage_layout(self):
        archive_path = make_appimage_zip(self.root)
        staging = self.root / "appimage-staging"
        prepared = suite.prepare_artifact("appimage", archive_path, staging, VERSION)
        self.assertEqual(prepared["executable"].name, "Regolith.AppImage")
        self.assertEqual(prepared["pdfium_marker"], prepared["executable"])
        self.assertIn("APPIMAGE_EXTRACT_AND_RUN=1", prepared["wrapper"].read_text(encoding="utf-8"))

    def test_real_scenario_catalog_splits_into_five_disjoint_nonempty_shards(self):
        import x11_capture  # noqa: PLC0415

        names = sorted(x11_capture.SCENARIOS)
        for group in suite.COUPLED_SCENARIOS:
            for name in group:
                self.assertIn(name, x11_capture.SCENARIOS)
        costs = suite.scenario_costs(names)
        slices = [suite.shard_scenarios(names, 5, index, costs) for index in range(5)]
        self.assertTrue(all(slices))
        flat = [name for group in slices for name in group]
        self.assertEqual(sorted(flat), names)
        self.assertEqual(len(flat), len(set(flat)))

    def test_shard_scenarios_partition_every_scenario_and_keep_coupled_tests_together(self):
        names = [
            "appearance-all",
            "graph-views",
            "daily",
            "weekly",
            "menu-note-rest",
            "alpha",
            "beta",
            "gamma",
            "delta",
        ]
        costs = {name: float(len(names) - index) for index, name in enumerate(names)}
        slices = [suite.shard_scenarios(names, 5, index, costs) for index in range(5)]
        flat = [name for group in slices for name in group]
        self.assertEqual(sorted(flat), sorted(names))
        self.assertEqual(len(flat), len(set(flat)))
        for group in suite.COUPLED_SCENARIOS:
            present = [name for name in group if name in names]
            if len(present) < 2:
                continue
            for shard in slices:
                inside = [name in shard for name in present]
                self.assertTrue(all(inside) or not any(inside), (present, shard))
        with self.assertRaises(ValueError):
            suite.shard_scenarios(names, 0, 0)
        with self.assertRaises(ValueError):
            suite.shard_scenarios(names, 5, 5)
        with self.assertRaises(ValueError):
            suite.shard_scenarios(names, 5, -1)

    def test_verify_tarball_layout_rejects_extra_or_missing_payload(self):
        archive_path, _ = make_tarball(self.root)
        top = suite.extract_tarball(archive_path, self.root / "layout")
        suite.verify_tarball_layout(top, VERSION)
        (top / "Bin" / "libpdfium.so").unlink()
        with self.assertRaises(RuntimeError):
            suite.verify_tarball_layout(top, VERSION)


if __name__ == "__main__":
    SCRATCH.mkdir(parents=True, exist_ok=True)
    unittest.main()
