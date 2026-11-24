"""Tests for check_tree_clean.py (D146). Run: python3 scripts/test_check_tree_clean.py"""
import contextlib
import io
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_tree_clean as ctc  # noqa: E402


def fake_runner(stdout: str = "", returncode: int = 0, stderr: str = ""):
    def runner(command, cwd=None, capture_output=False, text=False):
        return subprocess.CompletedProcess(command, returncode, stdout=stdout, stderr=stderr)

    return runner


class CheckTreeClean(unittest.TestCase):
    def test_clean_tree_passes_and_is_reported(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            status = ctc.run(ctc.ROOT, fake_runner(""))
        self.assertEqual(status, 0)
        self.assertIn("working tree check ok", out.getvalue())

    def test_dirty_tree_fails_and_lists_every_path(self):
        porcelain = " M crates/app-ui/src/window.rs\n?? crates/new.rs\n"
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            status = ctc.run(ctc.ROOT, fake_runner(porcelain))
        self.assertEqual(status, 1)
        text = out.getvalue()
        self.assertIn("WORKING TREE CHECK FAILED", text)
        self.assertIn("crates/app-ui/src/window.rs", text)
        self.assertIn("crates/new.rs", text)

    def test_git_error_and_missing_git_are_distinct(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            status = ctc.run(ctc.ROOT, fake_runner(returncode=128, stderr="not a repo"))
        self.assertEqual(status, 2)
        self.assertIn("not a repo", err.getvalue())

        def missing(command, cwd=None, capture_output=False, text=False):
            raise FileNotFoundError("git")

        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            status = ctc.run(ctc.ROOT, missing)
        self.assertEqual(status, 127)
        self.assertIn("install git", err.getvalue())

    @unittest.skipUnless(shutil.which("git"), "git is not installed")
    def test_a_real_committed_repo_passes_and_a_real_edit_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def git(*args):
                subprocess.run(["git", *args], cwd=root, check=True, capture_output=True)

            git("init", "-q")
            git("config", "user.email", "test@example.com")
            git("config", "user.name", "Test")
            (root / "note.md").write_text("hello\n")
            git("add", "note.md")
            git("commit", "-qm", "initial")

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(ctc.run(root), 0)
            self.assertIn("working tree check ok", out.getvalue())

            (root / "note.md").write_text("changed\n")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(ctc.run(root), 1)
            self.assertIn("note.md", out.getvalue())


if __name__ == "__main__":
    unittest.main()
