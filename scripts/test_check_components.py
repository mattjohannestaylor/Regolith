"""Tests for scripts/check_components.py (D255)."""
from __future__ import annotations

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import check_components as cc  # noqa: E402


class ComponentCheckTests(unittest.TestCase):
    def setUp(self):
        (cc.ROOT.parent / "tmp").mkdir(parents=True, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=cc.ROOT.parent / "tmp")
        self.root = pathlib.Path(self._tmp.name)
        (self.root / cc.WINDOW_DIR).mkdir(parents=True)
        (self.root / cc.WINDOW).write_text("// head\n", encoding="utf-8")
        (self.root / cc.WINDOW_DIR / "components.rs").write_text(
            "fn b() { div().on_click(x).role(Role::Button).text_size(px(13.)); 0xff2b3b; }\n",
            encoding="utf-8",
        )

    def tearDown(self):
        self._tmp.cleanup()

    def write(self, name: str, text: str) -> None:
        (self.root / cc.WINDOW_DIR / name).write_text(text, encoding="utf-8")

    def test_the_component_file_itself_is_exempt(self):
        with mock.patch.dict(cc.ALLOWED, {}, clear=True):
            self.assertEqual(cc.problems(self.root), [])

    def test_each_banned_pattern_is_reported_with_its_line(self):
        self.write("panels.rs", "\n".join([
            "div().on_click(cx.listener(f))",
            "div().role(Role::Button)",
            "div().text_size(px(12.))",
            "let c = 0x8a5a62;",
            "let d = 0x66FF_D54A;",
            "let e = 0x00ff_ffff;",
            "kit_action_button(\"x\")",
            "kit_header_button(\"y\")",
        ]) + "\n")
        with mock.patch.dict(cc.ALLOWED, {}, clear=True):
            found = cc.problems(self.root)
        self.assertEqual(found, [
            f"BANNED {cc.WINDOW_DIR}/panels.rs:1 on_click(",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:2 Role::Button",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:3 text_size(px(",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:4 hex literal",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:5 hex literal",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:6 hex literal",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:7 kit_action_button(",
            f"BANNED {cc.WINDOW_DIR}/panels.rs:8 kit_header_button(",
        ])

    def test_a_comment_is_not_code(self):
        self.write("panels.rs", "// .on_click( used to be here; 0xffffff\n")
        with mock.patch.dict(cc.ALLOWED, {}, clear=True):
            self.assertEqual(cc.problems(self.root), [])

    def test_an_allowed_pattern_needs_a_reason(self):
        self.write("diagram.rs", "let c = 0x123456;\n")
        with mock.patch.dict(cc.ALLOWED, {"diagram.rs": {"hex literal": "scene data"}}, clear=True):
            self.assertEqual(cc.problems(self.root), [])
        with mock.patch.dict(cc.ALLOWED, {"diagram.rs": {"hex literal": " "}}, clear=True):
            self.assertEqual(cc.problems(self.root), ["EMPTY_REASON diagram.rs hex literal"])

    def test_the_head_file_is_scanned(self):
        (self.root / cc.WINDOW).write_text("div().on_click(f)\n", encoding="utf-8")
        with mock.patch.dict(cc.ALLOWED, {}, clear=True):
            self.assertEqual(cc.problems(self.root), [f"BANNED {cc.WINDOW}:1 on_click("])


if __name__ == "__main__":
    unittest.main()
