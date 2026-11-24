"""Tests for the one-time cross-vault link migration (D172). Run with:
python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent
SCRIPT = ROOT / "migrate_cross_vault_links.py"


class MigrationTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="regolith-migrate-")
        self.root = pathlib.Path(self.tmp.name)
        self.vault = self.root / "vault"
        self.work = self.root / "work"
        self.vault.mkdir()
        self.work.mkdir()
        (self.work / "Ideas.md").write_text("# Ideas\n", encoding="utf-8")
        (self.work / "Sub").mkdir()
        (self.work / "Sub" / "Deep.md").write_text("# Deep\n", encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def run_tool(self, *extra, env=None):
        inherited = dict(os.environ)
        inherited.pop("REGOLITH_VAULTS", None)
        if env:
            inherited.update(env)
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--vault", str(self.vault), *extra],
            capture_output=True,
            text=True,
            env=inherited,
        )

    def test_wiki_link_is_converted_to_an_ordinary_relative_markdown_link(self):
        note = self.vault / "Note.md"
        original = "# Note\n\nSee [[work:Ideas]] and [[work:Sub/Deep#Part|the deep one]].\n"
        note.write_text(original, encoding="utf-8")
        result = self.run_tool("--alias", f"work={self.work}", "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        text = note.read_text(encoding="utf-8")
        self.assertEqual(
            text,
            "# Note\n\nSee [Ideas](../work/Ideas.md) and [the deep one](../work/Sub/Deep.md#Part).\n",
        )
        self.assertTrue(note.with_suffix(".md.bak").is_file(), "a backup is kept")
        summary = json.loads(result.stdout.strip().splitlines()[-1])
        self.assertEqual(summary["changed_files"], 1)
        self.assertEqual(summary["unresolved"], 0)

    def test_markdown_link_with_the_retired_alias_is_converted(self):
        note = self.vault / "Note.md"
        note.write_text("Read [ideas](work:Ideas.md).\n", encoding="utf-8")
        result = self.run_tool("--alias", f"work={self.work}", "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(note.read_text(encoding="utf-8"), "Read [ideas](../work/Ideas.md).\n")

    def test_unknown_alias_and_missing_target_are_left_untouched(self):
        note = self.vault / "Note.md"
        original = "[[elsewhere:Ideas]] [[work:Missing]] plain text\n"
        note.write_text(original, encoding="utf-8")
        result = self.run_tool("--alias", f"work={self.work}", "--apply")
        self.assertEqual(result.returncode, 1, "unresolved links are reported")
        self.assertEqual(note.read_text(encoding="utf-8"), original)
        records = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
        self.assertTrue(any(r.get("reason") == "target not found" for r in records))
        self.assertFalse(note.with_suffix(".md.bak").exists(), "unchanged notes get no backup")

    def test_dry_run_writes_nothing(self):
        note = self.vault / "Note.md"
        original = "[[work:Ideas]]\n"
        note.write_text(original, encoding="utf-8")
        result = self.run_tool("--alias", f"work={self.work}")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(note.read_text(encoding="utf-8"), original)
        summary = json.loads(result.stdout.strip().splitlines()[-1])
        self.assertEqual(summary["mode"], "dry-run")
        self.assertEqual(summary["changed_files"], 1)

    def test_settings_file_and_environment_are_read(self):
        settings = self.root / "settings.toml"
        settings.write_text(f'vaults.list = ["work={self.work}"]\n', encoding="utf-8")
        note = self.vault / "Note.md"
        note.write_text("[[work:Ideas]]\n", encoding="utf-8")
        result = self.run_tool("--settings", str(settings), "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(note.read_text(encoding="utf-8"), "[Ideas](../work/Ideas.md)\n")

        note.write_text("[[work:Ideas]]\n", encoding="utf-8")
        result = self.run_tool("--apply", env={"REGOLITH_VAULTS": f"work={self.work}"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(note.read_text(encoding="utf-8"), "[Ideas](../work/Ideas.md)\n")


if __name__ == "__main__":
    unittest.main()
