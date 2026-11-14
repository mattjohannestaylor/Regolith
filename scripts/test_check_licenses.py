"""Tests for check_licenses.py: its own paths, with a fake `subprocess.run`. Run: python3 scripts/test_check_licenses.py"""
import contextlib
import io
import subprocess
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_licenses as cl  # noqa: E402


class CheckLicenses(unittest.TestCase):
    def test_it_runs_cargo_deny_in_the_repository_root(self):
        seen = {}

        def runner(command, cwd=None):
            seen["command"], seen["cwd"] = command, cwd
            return subprocess.CompletedProcess(command, 0)

        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            status = cl.run(runner)
        self.assertEqual(status, 0)
        self.assertEqual(seen["command"], ["cargo", "deny", "--config", "deny.toml", "check"])
        self.assertEqual(seen["cwd"], cl.ROOT)
        self.assertTrue((cl.ROOT / "deny.toml").is_file(), "deny.toml is in the root it runs in")
        self.assertIn("license checks ok", out.getvalue())

    def test_a_failing_check_returns_its_status_and_does_not_say_ok(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            status = cl.run(lambda command, cwd=None: subprocess.CompletedProcess(command, 4))
        self.assertEqual(status, 4)
        self.assertNotIn("ok", out.getvalue())

    def test_no_cargo_is_said_plainly(self):
        def runner(command, cwd=None):
            raise FileNotFoundError("cargo")

        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            status = cl.run(runner)
        self.assertEqual(status, 127)
        self.assertIn("cargo install cargo-deny", err.getvalue())


if __name__ == "__main__":
    unittest.main()
