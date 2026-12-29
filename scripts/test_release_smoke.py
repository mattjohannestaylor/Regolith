"""Tests of the pure parts of the release smoke (no window or X server needed).

    python3 -m unittest scripts.test_release_smoke
"""

import os
import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import release_smoke as smoke  # noqa: E402


class ReleaseSmokeTests(unittest.TestCase):
    def test_stage_install_has_exactly_the_portable_layout(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = pathlib.Path(tmp)
            app = root / "regolith"
            app.write_bytes(b"binary")
            app.chmod(0o755)
            pdfium = root / "libpdfium.so"
            pdfium.write_bytes(b"pdfium")
            license_path = root / "LICENSE.md"
            license_path.write_text(
                "The GNU Affero General Public License\n\nThird-party notices\n", encoding="utf-8"
            )
            readme = root / "README.md"
            readme.write_text("# Regolith\n", encoding="utf-8")
            dependencies = root / "DEPENDENCIES.md"
            dependencies.write_text("# Dependencies\n", encoding="utf-8")
            icons = root / "icons"
            (icons / "hicolor" / "16x16" / "apps").mkdir(parents=True)
            (icons / "hicolor" / "16x16" / "apps" / "regolith.png").write_bytes(b"png")
            stage = smoke.stage_install(
                root / "install", app, pdfium, license_path, icons, readme, dependencies
            )
            self.assertEqual(
                sorted(path.name for path in stage.iterdir()),
                ["Bin", "DEPENDENCIES.md", "Data", "LICENSE.md", "README.md", "Regolith"],
            )
            self.assertEqual(
                {path.name for path in (stage / "Bin").iterdir()},
                smoke.STAGE_BIN_ENTRIES,
            )
            self.assertEqual(
                {path.name for path in (stage / "Data").iterdir()},
                smoke.STAGE_DATA_ENTRIES,
            )
            self.assertIn("Third-party notices", (stage / "LICENSE.md").read_text(encoding="utf-8"))
            self.assertEqual((stage / "README.md").read_text(encoding="utf-8"), "# Regolith\n")
            self.assertEqual(
                (stage / "DEPENDENCIES.md").read_text(encoding="utf-8"), "# Dependencies\n"
            )
            self.assertTrue(
                (stage / "Bin/share/icons/hicolor/16x16/apps/regolith.png").is_file()
            )
            self.assertTrue((stage / "Bin" / "libpdfium.so").is_file())
            self.assertEqual(smoke.stage_problems(stage), [])
            (stage / "test_vaults").mkdir()
            self.assertTrue(
                any("top level" in problem for problem in smoke.stage_problems(stage))
            )

    def test_stage_install_from_copies_an_extracted_release_install(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = pathlib.Path(tmp)
            source = root / "Regolith-0.5.9-x86_64"
            source.mkdir()
            binary = source / "Regolith"
            binary.write_bytes(b"binary")
            binary.chmod(0o755)
            for name in ("README.md", "LICENSE.md", "DEPENDENCIES.md"):
                (source / name).write_text(f"{name}\n", encoding="utf-8")
            (source / "Bin" / "share").mkdir(parents=True)
            (source / "Bin" / "libpdfium.so").write_bytes(b"pdfium")
            for name in ("Cache", "Logs", "Models", "State"):
                (source / "Data" / name).mkdir(parents=True)
            (source / "Data" / "settings.toml").write_text("", encoding="utf-8")
            staged = smoke.stage_install_from(source, root / "copy")
            self.assertEqual(smoke.stage_problems(staged), [])
            self.assertEqual((staged / "Regolith").read_bytes(), b"binary")
            self.assertTrue((staged / "Regolith").stat().st_mode & 0o111)
            self.assertEqual((staged / "LICENSE.md").read_text(encoding="utf-8"), "LICENSE.md\n")
            self.assertFalse((source / "Data" / "Logs" / "run.log").exists())
            (source / "Data" / "Logs" / "run.log").write_text("log\n", encoding="utf-8")
            self.assertFalse((staged / "Data" / "Logs" / "run.log").exists())
            bad = root / "bad"
            bad.mkdir()
            (bad / "stray.txt").write_text("x\n", encoding="utf-8")
            with self.assertRaises(RuntimeError):
                smoke.stage_install_from(bad, root / "bad-copy")

    def test_the_release_smoke_stages_under_a_long_host_path(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = smoke.stage_root(pathlib.Path(tmp))
            probe = root / "cli-install" / "Data" / "State" / "run" / "regolith-0123456789abcdef.sock"
            self.assertGreater(len(str(probe)), 107)

    def test_process_tree_includes_appimage_runtime_children(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            proc = pathlib.Path(tmp) / "proc"
            for pid, children in ((100, "200 300"), (200, "400"), (300, ""), (400, "")):
                task = proc / str(pid) / "task" / str(pid)
                task.mkdir(parents=True)
                (task / "children").write_text(children + "\n", encoding="ascii")
            self.assertEqual(smoke.process_tree(100, proc), [100, 200, 300, 400])
            self.assertEqual(smoke.process_tree(999, proc), [999])

    def test_the_staged_binary_is_executable_and_settings_is_empty(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = pathlib.Path(tmp)
            app = root / "regolith"
            app.write_bytes(b"binary")
            pdfium = root / "libpdfium.so"
            pdfium.write_bytes(b"pdfium")
            license_path = root / "LICENSE.md"
            license_path.write_text("AGPL\n", encoding="utf-8")
            readme = root / "README.md"
            readme.write_text("# Regolith\n", encoding="utf-8")
            dependencies = root / "DEPENDENCIES.md"
            dependencies.write_text("# Dependencies\n", encoding="utf-8")
            stage = smoke.stage_install(
                root / "install",
                app,
                pdfium,
                license_path,
                root / "missing-icons",
                readme,
                dependencies,
            )
            self.assertTrue((stage / "Regolith").stat().st_mode & 0o111)
            self.assertTrue((stage / "Bin/share/icons/hicolor").is_dir())
            self.assertEqual((stage / "Data" / "settings.toml").read_text(encoding="utf-8"), "")
            self.assertEqual((stage / "LICENSE.md").read_text(encoding="utf-8"), "AGPL\n")
            self.assertNotIn("THIRD_PARTY_NOTICES.md", [path.name for path in stage.iterdir()])
            for name in ("Logs", "Models", "Cache", "State"):
                self.assertTrue((stage / "Data" / name).is_dir())

    def test_fixture_comparison_ignores_local_state_and_catches_drift(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = pathlib.Path(tmp)
            repository = root / "test_vaults" / "test_vault_primary"
            (repository / "notes").mkdir(parents=True)
            (repository / "notes" / "Note.md").write_text("# Note\n", encoding="utf-8")
            (repository / "README.md").write_text("# Regolith test vault\n", encoding="utf-8")
            (repository / ".regolith").mkdir()
            (repository / ".regolith" / "state.toml").write_text("private\n", encoding="utf-8")
            copy = root / "copy"
            (copy / "notes").mkdir(parents=True)
            (copy / "notes" / "Note.md").write_text("# Note\n", encoding="utf-8")
            (copy / "README.md").write_text("# Regolith test vault\n", encoding="utf-8")
            smoke.assert_same_fixture(copy, repository)
            dirs, files = smoke.fixture_tree(repository)
            self.assertEqual(dirs, ["notes"])
            self.assertEqual(sorted(files), ["README.md", "notes/Note.md"])
            (copy / "notes" / "Note.md").write_text("# Changed\n", encoding="utf-8")
            with self.assertRaises(RuntimeError):
                smoke.assert_same_fixture(copy, repository)
            (copy / "notes" / "Note.md").write_text("# Note\n", encoding="utf-8")
            (copy / "Extra.md").write_text("extra\n", encoding="utf-8")
            with self.assertRaises(RuntimeError):
                smoke.assert_same_fixture(copy, repository)

    def test_a_copy_marker_must_name_a_test_vault_copy_in_the_stage(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            stage = pathlib.Path(tmp) / "install"
            copy = stage / "Data" / "Cache" / "test-vaults" / "test-vault-0123456789abcdef"
            text = f"2026-12-24 00:00:00.000 vault    opened a copy of the test vault at {copy}\n"
            self.assertEqual(
                smoke.parse_copy_path(text, "opened a copy of the test vault at ", stage), copy
            )
            wrong = stage / "Data" / "Cache" / "test-vaults" / "not-a-copy"
            with self.assertRaises(RuntimeError):
                smoke.parse_copy_path(
                    f"opened a copy of the test vault at {wrong}\n",
                    "opened a copy of the test vault at ",
                    stage,
                )
            with self.assertRaises(RuntimeError):
                smoke.parse_copy_path(
                    f"opened a copy of the test vault at {stage / 'test_vaults' / 'test_vault_primary'}\n",
                    "opened a copy of the test vault at ",
                    stage,
                )
            with self.assertRaises(RuntimeError):
                smoke.parse_copy_path("nothing here\n", "opened a copy of the test vault at ", stage)

    def test_the_app_environment_is_isolated_from_developer_paths(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            guards = smoke.make_guards(pathlib.Path(tmp))
            env = smoke.app_env(
                {
                    "PATH": "/usr/bin",
                    "HOME": "/home/owner",
                    "WAYLAND_DISPLAY": "wayland-1",
                    "DISPLAY": ":0",
                    "REGOLITH_LOG_DIR": "/tmp/log",
                    "REGOLITH_DATA_DIR": "/tmp/data",
                    "REGOLITH_PDFIUM": "/tmp/libpdfium.so",
                    "REGOLITH_FAKE_UNIX": "1",
                },
                guards,
                ":99",
            )
            self.assertEqual(env["HOME"], str(guards["home"]))
            self.assertEqual(env["XDG_DATA_HOME"], str(guards["data"]))
            self.assertEqual(env["XDG_RUNTIME_DIR"], str(guards["runtime"]))
            self.assertEqual(env["TMPDIR"], str(guards["tmp"]))
            self.assertEqual(env["DISPLAY"], ":99")
            self.assertEqual(env["PATH"], "/usr/bin")
            for key in ("WAYLAND_DISPLAY", "REGOLITH_LOG_DIR", "REGOLITH_DATA_DIR",
                        "REGOLITH_PDFIUM", "REGOLITH_FAKE_UNIX"):
                self.assertNotIn(key, env)
            self.assertEqual(smoke.outside_entries(guards), [])
            (guards["home"] / ".cache").mkdir()
            (guards["home"] / ".cache" / "leak").write_text("x", encoding="utf-8")
            self.assertEqual(smoke.outside_entries(guards), ["home/.cache", "home/.cache/leak"])

    def test_test_vault_entries_lists_anything_left_in_the_copies_folder(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            stage = pathlib.Path(tmp) / "install"
            self.assertEqual(smoke.test_vault_entries(stage), [])
            leftovers = stage / "Data" / "Cache" / "test-vaults" / "test-vault-0123456789abcdef"
            leftovers.mkdir(parents=True)
            (leftovers / "Welcome.md").write_text("left", encoding="utf-8")
            self.assertEqual(
                smoke.test_vault_entries(stage),
                [
                    "test-vault-0123456789abcdef",
                    "test-vault-0123456789abcdef/Welcome.md",
                ],
            )

    def test_pdfium_is_taken_from_the_explicit_path_or_beside_the_binary(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            root = pathlib.Path(tmp)
            app = root / "Regolith"
            app.write_bytes(b"binary")
            lib = root / "libpdfium.so"
            lib.write_bytes(b"pdfium")
            with mock.patch.dict(os.environ, {}, clear=False):
                os.environ.pop("REGOLITH_PDFIUM", None)
                self.assertEqual(smoke.find_pdfium(app, str(lib)), lib)
                self.assertIsNone(smoke.find_pdfium(app, str(root / "missing.so")))
                bin_lib = root / "Bin" / "libpdfium.so"
                bin_lib.parent.mkdir()
                bin_lib.write_bytes(b"pdfium")
                self.assertEqual(smoke.find_pdfium(app, None), bin_lib)

    def test_a_tool_override_wins_only_when_it_exists(self):
        with tempfile.TemporaryDirectory(dir=smoke.TMP_ROOT) as tmp:
            tool = pathlib.Path(tmp) / "tool"
            tool.write_text("#!/bin/sh\n", encoding="utf-8")
            self.assertEqual(
                smoke.resolve_tool({"SWAY_BIN": str(tool)}, "SWAY_BIN", "no-such-tool"),
                str(tool),
            )
            self.assertIsNone(
                smoke.resolve_tool({"SWAY_BIN": str(tool) + ".gone"}, "SWAY_BIN", "no-such-tool")
            )

    def test_the_workspace_version_is_a_semantic_version(self):
        self.assertRegex(smoke.workspace_version(), r"^\d+\.\d+\.\d+$")


if __name__ == "__main__":
    unittest.main()
