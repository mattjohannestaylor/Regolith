"""Tests of the pure parts of the headless Wayland capture harness (no compositor needed).

    python3 -m unittest scripts.test_wayland_capture
"""

import json
import os
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import wayland_capture as w  # noqa: E402


class WaylandCaptureTests(unittest.TestCase):
    def test_a_tool_can_be_overridden_by_the_environment(self):
        with tempfile.NamedTemporaryFile() as tool:
            os.environ["REGOLITH_TEST_TOOL"] = tool.name
            self.assertEqual(w.find_tool("REGOLITH_TEST_TOOL", "no-such-tool"), tool.name)
            os.environ["REGOLITH_TEST_TOOL"] = tool.name + ".missing"
            self.assertIsNone(w.find_tool("REGOLITH_TEST_TOOL", "no-such-tool"))
        del os.environ["REGOLITH_TEST_TOOL"]

    def test_the_config_disables_xwayland_and_says_no_more(self):
        config = w.sway_config()
        self.assertIn("xwayland disable", config)
        self.assertIn(f"mode {w.RESOLUTION}", config)
        self.assertNotIn("exec", config, "the harness starts the app itself")

    def test_a_chord_holds_its_modifiers_long_enough_for_gpui(self):
        self.assertEqual(
            w.wtype_args("ctrl+alt+b", 120),
            ["-M", "ctrl", "-s", "120", "-M", "alt", "-s", "120", "b", "-s", "120", "-m", "alt", "-m", "ctrl"],
        )
        self.assertEqual(w.wtype_args("Escape"), ["Escape"])
        palette = w.wtype_args("ctrl+shift+f")
        self.assertEqual([palette[i] for i in (1, 5, 8)], ["ctrl", "shift", "f"])

    def test_windows_are_the_mapped_toplevels_of_the_app(self):
        tree = {
            "nodes": [
                {"type": "output", "nodes": [{"type": "workspace", "nodes": [
                    {"shell": "xdg_shell", "pid": 17, "name": "Regolith"},
                    {"shell": "xdg_shell", "pid": None},
                ]}]},
                {"type": "output", "nodes": []},
            ]
        }
        self.assertEqual(w.window_pids(json.dumps(tree)), {17})
        self.assertEqual(w.window_pids("not json"), set())

    def test_named_keys_are_not_typed_as_text(self):
        # wtype would spell out "Escape" as six letters without -P/-p.
        self.assertIn("Escape", w.NAMED_KEYS)
        self.assertNotIn("chart", w.NAMED_KEYS)
        # This GPUI build answers wtype's keypad Enter, not plain Return.
        self.assertEqual(w.KEYMAP["Enter"], "KP_Enter")
        self.assertEqual(w.KEYMAP["Return"], "KP_Enter")

    def test_a_missing_identify_reports_no_colour_count(self):
        with tempfile.NamedTemporaryFile(suffix=".png") as image:
            self.assertEqual(w.colour_count(pathlib.Path(image.name), None), -1)


if __name__ == "__main__":
    unittest.main()
