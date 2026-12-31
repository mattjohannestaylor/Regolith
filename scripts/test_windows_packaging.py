#!/usr/bin/env python3
"""Behavioral tests for packaging/windows/package_release.py (no network, no Windows needed).

Run with `python3 -m unittest discover -s scripts -p 'test_*.py'`.
"""

import contextlib
import hashlib
import importlib.util
import io
import os
import pathlib
import shutil
import tempfile
import unittest
import zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parent.parent
PACKAGE_SCRIPT = ROOT / "packaging" / "windows" / "package_release.py"
GEN_ICONS_SCRIPT = ROOT / "scripts" / "gen_icons.py"
VERSION = "1.2.3"
PACKAGE_NAME = f"Regolith-{VERSION}-x86_64-Windows"


def load_package_release():
    spec = importlib.util.spec_from_file_location(
        "regolith_package_release_under_test", PACKAGE_SCRIPT
    )
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot import {PACKAGE_SCRIPT}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class WindowsPackagingTests(unittest.TestCase):
    def setUp(self):
        self._temp = tempfile.TemporaryDirectory(prefix="regolith-windows-packaging-test-")
        self.root = pathlib.Path(self._temp.name)
        self.pkg = load_package_release()
        self.pkg.ROOT = self.root
        self.pkg.WINDOWS = self.root / "packaging" / "windows"
        self.pkg.ICONS = self.root / "packaging" / "linux" / "icons"
        self.pkg.PDFIUM_PIN = self.pkg.WINDOWS / "pdfium.sha256"
        self.bin_dir = self.root / "target" / "release"
        self.pdfium = self.bin_dir / "pdfium.dll"
        self.zip_path = (
            self.root
            / "releases"
            / "Windows"
            / VERSION
            / f"Regolith-{VERSION}-x86_64-Windows.zip"
        )
        self._write_fixture()

    def tearDown(self):
        self._temp.cleanup()

    def _write(self, relative, data):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(data, bytes):
            path.write_bytes(data)
        else:
            path.write_text(data, encoding="utf-8")

    def _write_license(self, stamp=None):
        if stamp is None:
            stamp = hashlib.sha256((self.root / "Cargo.lock").read_bytes()).hexdigest()
        self._write(
            "LICENSE.md",
            "# Licences\n"
            "The GNU Affero General Public License\n"
            "PDFium (BSD-3-Clause and Apache-2.0)\n"
            "CommitMono (SIL Open Font License 1.1)\n"
            "Third-party notices\n"
            f"Cargo.lock sha256: {stamp}\n",
        )

    def _write_fixture(self):
        self._write(
            "Cargo.toml",
            '[workspace]\nmembers = ["crates/demo"]\n\n[workspace.package]\nversion = "1.2.3"\n',
        )
        self._write(
            "Cargo.lock",
            'version = 4\n\n[[package]]\nname = "regolith-markdown-demo"\nversion = "1.2.3"\n',
        )
        self._write_license()
        self._write("README.md", "# Regolith\n")
        self._write("DEPENDENCIES.md", "# Dependencies\n")
        self._write("fixtures/pdf-corpus/PDFIUM-LICENSE.txt", "PDFium licence\n")
        self._write(
            "crates/app-ui/assets/fonts/LICENSE-CommitMono.txt", "CommitMono licence\n"
        )
        scripts = self.root / "scripts"
        scripts.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(GEN_ICONS_SCRIPT, scripts / "gen_icons.py")
        generator = self.pkg.load_icons_module()
        for _, icon in generator.outputs(self.pkg.ICONS):
            icon.parent.mkdir(parents=True, exist_ok=True)
            icon.write_bytes(b"png\n")
        scalable = generator.scalable_path(self.pkg.ICONS)
        scalable.parent.mkdir(parents=True, exist_ok=True)
        scalable.write_bytes(b"<svg/>\n")

        pdfium_bytes = b"fake pdfium dll\n"
        self._write("target/release/pdfium.dll", pdfium_bytes)
        self._write("target/release/regolith.exe", b"MZ fake executable\n")
        pin = hashlib.sha256(pdfium_bytes).hexdigest()
        self._write("packaging/windows/pdfium.sha256", f"{pin}  pdfium.dll\n")

    def _stage(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            with contextlib.redirect_stdout(io.StringIO()):
                self.pkg.stage_package(
                    self.bin_dir, VERSION, self.pdfium, self.zip_path
                )

    def _main(self, args):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=True):
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                code = self.pkg.main(args)
        return code, stdout.getvalue(), stderr.getvalue()

    def test_staging_writes_the_minimal_portable_layout_and_verifies_it(self):
        self._stage()
        self.assertTrue(self.zip_path.is_file())
        checksum = self.zip_path.with_name(self.zip_path.name + ".sha256")
        self.assertTrue(checksum.is_file())
        self.assertEqual(
            checksum.read_bytes(),
            f"{hashlib.sha256(self.zip_path.read_bytes()).hexdigest()}  {self.zip_path.name}\n".encode(
                "ascii"
            ),
        )
        with zipfile.ZipFile(self.zip_path) as archive:
            names = set(archive.namelist())
            for relative in (
                "Regolith.exe",
                "README.md",
                "LICENSE.md",
                "DEPENDENCIES.md",
                "Bin/pdfium.dll",
                "Bin/share/icons/hicolor/16x16/apps/regolith.png",
                "Bin/share/icons/hicolor/512x512/apps/regolith.png",
                "Bin/share/icons/hicolor/scalable/apps/regolith.svg",
                "Data/settings.toml",
                "Data/Cache/",
                "Data/Logs/",
                "Data/Models/",
                "Data/State/",
            ):
                self.assertIn(f"{PACKAGE_NAME}/{relative}", names)
            self.assertEqual(archive.read(f"{PACKAGE_NAME}/Data/settings.toml"), b"")

        code, _stdout, stderr = self._main(
            ["--verify", str(self.zip_path), "--version", VERSION]
        )
        self.assertEqual(code, 0, stderr)

    def test_verify_rejects_a_stale_cargo_lock_stamp(self):
        self._stage()
        self._write_license(stamp="0" * 64)
        code, _stdout, stderr = self._main(
            ["--verify", str(self.zip_path), "--version", VERSION]
        )
        self.assertEqual(code, 1)
        self.assertIn("Cargo.lock", stderr)

    def test_verify_rejects_a_cargo_lock_workspace_version_mismatch(self):
        self._stage()
        lock = (self.root / "Cargo.lock").read_text(encoding="utf-8")
        self._write("Cargo.lock", lock.replace('version = "1.2.3"', 'version = "9.9.9"'))
        self._write_license()
        code, _stdout, stderr = self._main(
            ["--verify", str(self.zip_path), "--version", VERSION]
        )
        self.assertEqual(code, 1)
        self.assertIn("Cargo.lock workspace entries", stderr)

    def test_staging_refuses_a_stale_cargo_lock_stamp(self):
        self._write_license(stamp="f" * 64)
        with mock.patch.dict(os.environ, {}, clear=True):
            with contextlib.redirect_stdout(io.StringIO()):
                code = self.pkg.main([str(self.bin_dir), VERSION, str(self.zip_path)])
        self.assertEqual(code, 1)
        self.assertFalse(self.zip_path.exists())


if __name__ == "__main__":
    unittest.main()
