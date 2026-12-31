"""Tests of the pure layout and staging parts of the AppImage smoke (no AppImage needed).

    python3 -m unittest scripts.test_appimage_smoke
"""

import hashlib
import os
import pathlib
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import appimage_smoke as ais  # noqa: E402
import gen_icons  # noqa: E402

SCRATCH = pathlib.Path(__file__).resolve().parents[2] / "tmp"
VERSION = "1.2.3"


def fake_png(size: int) -> bytes:
    return (
        ais.PNG_SIGNATURE
        + struct.pack(">I", 13)
        + b"IHDR"
        + struct.pack(">II", size, size)
        + b"\x08\x06\x00\x00\x00"
        + b"\x00\x00\x00\x00"
    )


def make_desktop(exec_value: str = '"/tmp/My Apps/Regolith.AppImage" %F') -> str:
    return (
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Name=Regolith\n"
        "Comment=A local-first Markdown notebook with live blocks\n"
        f"Exec={exec_value}\n"
        "Icon=regolith\n"
        "Terminal=false\n"
        "Categories=Office;TextEditor;\n"
        "MimeType=text/markdown;\n"
        "StartupNotify=true\n"
    )


def make_registration(
    data_root: pathlib.Path,
    exec_value: str = '"/tmp/My Apps/Regolith.AppImage" %F',
    desktop_name: str | None = None,
) -> pathlib.Path:
    desktop = data_root / "applications" / (desktop_name or ais.DESKTOP_BASENAME)
    desktop.parent.mkdir(parents=True, exist_ok=True)
    desktop.write_text(make_desktop(exec_value), encoding="utf-8")
    for size in gen_icons.SIZES:
        icon = data_root / "icons" / "hicolor" / f"{size}x{size}" / "apps" / "regolith.png"
        icon.parent.mkdir(parents=True, exist_ok=True)
        icon.write_bytes(fake_png(size))
    svg = data_root / "icons" / "hicolor" / "scalable" / "apps" / "regolith.svg"
    svg.parent.mkdir(parents=True, exist_ok=True)
    svg.write_text('<svg xmlns="http://www.w3.org/2000/svg"/>', encoding="utf-8")
    return desktop


def make_appdir(root: pathlib.Path, repo_desktop: pathlib.Path) -> pathlib.Path:
    appdir = root / "squashfs-root"
    (appdir / "usr/bin").mkdir(parents=True)
    (appdir / "usr/share/applications").mkdir(parents=True)
    for rel in ("regolith.desktop", "usr/share/applications/regolith.desktop"):
        target = appdir / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(repo_desktop.read_bytes())
    (appdir / "regolith.png").write_bytes(fake_png(ais.ROOT_ICON_SIZE))
    icon = appdir / "usr/share/icons/hicolor/256x256/apps/regolith.png"
    icon.parent.mkdir(parents=True, exist_ok=True)
    icon.write_bytes(fake_png(ais.ROOT_ICON_SIZE))
    (appdir / ".DirIcon").symlink_to("usr/share/icons/hicolor/256x256/apps/regolith.png")
    for size in gen_icons.SIZES:
        path = appdir / f"usr/share/icons/hicolor/{size}x{size}/apps/regolith.png"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(fake_png(size))
    svg = appdir / "usr/share/icons/hicolor/scalable/apps/regolith.svg"
    svg.parent.mkdir(parents=True, exist_ok=True)
    svg.write_text('<svg xmlns="http://www.w3.org/2000/svg"/>', encoding="utf-8")
    apprun = appdir / "AppRun"
    apprun.write_text("#!/bin/sh\n", encoding="utf-8")
    apprun.chmod(0o755)
    binary = appdir / "usr/bin/regolith"
    binary.write_bytes(b"binary")
    binary.chmod(0o755)
    return appdir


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

    def test_desktop_exec_argv_unquotes_spaces_and_spec_escapes(self):
        self.assertEqual(
            ais.desktop_exec_argv('"/tmp/My Apps/Regolith.AppImage" %F'),
            ["/tmp/My Apps/Regolith.AppImage", "%F"],
        )
        self.assertEqual(
            ais.desktop_exec_argv('"weird \\\\$x \\\\`y\\\\` \\\\"z\\\\" \\\\\\\\ q/App" %F'),
            ['weird $x `y` "z" \\ q/App', "%F"],
        )
        self.assertEqual(ais.desktop_exec_argv('"/tmp/100%% App/App"'), ["/tmp/100% App/App"])
        self.assertEqual(ais.desktop_exec_argv("plain %U"), ["plain", "%U"])
        with self.assertRaises(ValueError):
            ais.desktop_exec_argv('"unterminated')

    def test_runtime_registration_expectations_and_outside_filter(self):
        files = set(ais.runtime_data_files())
        self.assertIn("applications/regolith.desktop", files)
        self.assertIn("icons/hicolor/256x256/apps/regolith.png", files)
        self.assertIn("icons/hicolor/scalable/apps/regolith.svg", files)
        entries = ais.expected_runtime_data_entries()
        self.assertTrue(files <= entries)
        self.assertIn("applications", entries)
        self.assertIn("icons/hicolor/16x16/apps", entries)
        found = ["data/applications/regolith.desktop", "data/stray.txt", "home/.config/x"]
        allowed = {"data/applications/regolith.desktop"}
        self.assertEqual(
            ais.unexpected_outside_entries(found, allowed),
            ["data/stray.txt", "home/.config/x"],
        )

    def test_registration_accepts_quoted_spaces_and_rejects_drift(self):
        data = self.root / "data"
        expected_app = pathlib.Path("/tmp/My Apps/Regolith.AppImage")
        repo_desktop = ais.ROOT / "packaging" / "linux" / "regolith.desktop"
        make_registration(data)
        self.assertEqual(ais.desktop_registration_problems(data, expected_app, repo_desktop), [])

        # Unquoted spaces split Exec into two arguments and fail.
        bad = self.root / "bad-exec"
        make_registration(bad, exec_value="/tmp/My Apps/Regolith.AppImage %F")
        problems = ais.desktop_registration_problems(bad, expected_app, repo_desktop)
        self.assertTrue(any("Exec launches" in problem for problem in problems), problems)

        # A different target path (for example an extracted temporary AppRun) fails.
        other = self.root / "other-exec"
        make_registration(other, exec_value='"/tmp/extracted/AppRun" %F')
        problems = ais.desktop_registration_problems(other, expected_app, repo_desktop)
        self.assertTrue(any("Exec launches" in problem for problem in problems), problems)

        # Wrong desktop file basename would not match the Wayland app_id.
        wrong = self.root / "wrong-name"
        make_registration(wrong, desktop_name="regolith.AppImage.desktop")
        problems = ais.desktop_registration_problems(wrong, expected_app, repo_desktop)
        self.assertTrue(any("registered desktop entry is missing" in problem for problem in problems))

        # Wrong Icon= or a missing/corrupt icon fails.
        icon_bad = self.root / "icon-bad"
        desktop = make_registration(icon_bad)
        desktop.write_text(make_desktop().replace("Icon=regolith", "Icon=other"), encoding="utf-8")
        problems = ais.desktop_registration_problems(icon_bad, expected_app, repo_desktop)
        self.assertTrue(any("desktop entry Icon" in problem for problem in problems), problems)

        miss = self.root / "icon-missing"
        make_registration(miss)
        (miss / "icons/hicolor/48x48/apps/regolith.png").unlink()
        problems = ais.desktop_registration_problems(miss, expected_app, repo_desktop)
        self.assertTrue(any("48x48 registered icon is missing" in problem for problem in problems))

        corrupt = self.root / "icon-corrupt"
        make_registration(corrupt)
        (corrupt / "icons/hicolor/64x64/apps/regolith.png").write_bytes(fake_png(32))
        problems = ais.desktop_registration_problems(corrupt, expected_app, repo_desktop)
        self.assertTrue(any("64x64 registered icon is 32x32" in problem for problem in problems))

        # A desktop entry whose fields diverge from the shipped one fails.
        drift = self.root / "desktop-drift"
        make_registration(drift)
        path = drift / "applications/regolith.desktop"
        path.write_text(
            path.read_text(encoding="utf-8").replace("Name=Regolith", "Name=Other"),
            encoding="utf-8",
        )
        problems = ais.desktop_registration_problems(drift, expected_app, repo_desktop)
        self.assertTrue(any("desktop entry Name" in problem for problem in problems), problems)

    def test_extracted_appdir_checks_desktop_entry_and_icons(self):
        repo_desktop = ais.ROOT / "packaging" / "linux" / "regolith.desktop"
        expected_desktop = repo_desktop.read_bytes()
        appdir = make_appdir(self.root, repo_desktop)
        self.assertEqual(ais.extracted_appdir_problems(appdir, repo_desktop), [])

        # appimagetool adds X-AppImage-Version to the AppDir root copy after staging.
        stamped = expected_desktop + f"X-AppImage-Version={VERSION}\n".encode()
        (appdir / "regolith.desktop").write_bytes(stamped)
        self.assertEqual(
            ais.extracted_appdir_problems(appdir, repo_desktop, VERSION), []
        )
        wrong_version = ais.extracted_appdir_problems(appdir, repo_desktop, "9.9.9")
        self.assertTrue(
            any("regolith.desktop differs" in problem for problem in wrong_version),
            wrong_version,
        )
        (appdir / "usr/share/applications/regolith.desktop").write_bytes(stamped)
        problems = ais.extracted_appdir_problems(appdir, repo_desktop, VERSION)
        self.assertTrue(
            any(
                "usr/share/applications/regolith.desktop differs" in problem
                for problem in problems
            ),
            problems,
        )
        (appdir / "usr/share/applications/regolith.desktop").write_bytes(expected_desktop)

        (appdir / "regolith.desktop").write_text("[Desktop Entry]\n", encoding="utf-8")
        problems = ais.extracted_appdir_problems(appdir, repo_desktop, VERSION)
        self.assertTrue(any("regolith.desktop differs" in problem for problem in problems), problems)

        (appdir / "regolith.desktop").write_bytes(expected_desktop)
        (appdir / "usr/share/icons/hicolor/128x128/apps/regolith.png").unlink()
        problems = ais.extracted_appdir_problems(appdir, repo_desktop)
        self.assertTrue(any("128x128/apps/regolith.png is missing" in problem for problem in problems))

        (appdir / "usr/share/icons/hicolor/128x128/apps/regolith.png").write_bytes(fake_png(128))
        (appdir / ".DirIcon").unlink()
        (appdir / ".DirIcon").symlink_to("missing.png")
        problems = ais.extracted_appdir_problems(appdir, repo_desktop)
        self.assertTrue(any(".DirIcon" in problem for problem in problems), problems)


if __name__ == "__main__":
    SCRATCH.mkdir(parents=True, exist_ok=True)
    unittest.main()
