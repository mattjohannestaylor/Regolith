"""Tests of the pure parts of the XTEST capture harness (no compositor needed).

    python3 -m unittest scripts.test_x11_capture
"""

import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import x11_capture as x  # noqa: E402


class Result:
    def __init__(self, stdout="", returncode=0):
        self.stdout = stdout
        self.returncode = returncode


class X11CaptureTests(unittest.TestCase):
    def test_xwayland_is_enabled_because_xtest_is_an_x11_extension(self):
        config = x.sway_config()
        self.assertIn("xwayland enable", config)
        self.assertIn("HEADLESS-1", config)
        self.assertNotIn("xwayland disable", config)

    def test_actions_are_parsed_with_optional_capture_names(self):
        self.assertEqual(x.parse_action("click:1070,44"), ("click", "click-1070-44", 1070, 44))
        self.assertEqual(x.parse_action("click:218,89=dark"), ("click", "dark", 218, 89))
        self.assertEqual(x.parse_action("drag:1,2,3,4=pan"), ("drag", "pan", 1, 2, 3, 4))
        self.assertEqual(x.parse_action("wheel:700,500,12=settings-scrolled"),
                         ("wheel", "settings-scrolled", 700, 500, 12))
        self.assertEqual(x.parse_action("type:Rich=filtered"), ("type", "filtered", "Rich"))
        self.assertEqual(
            x.parse_action("waitlog:read 17 characters|90=ocr-result"),
            ("waitlog", "ocr-result", "read 17 characters", 90.0),
        )
        self.assertEqual(
            x.parse_action("waitlog:loaded=ready"),
            ("waitlog", "ready", "loaded", 60.0),
        )
        self.assertEqual(
            x.parse_action("waitwin:portal-dialog|15"),
            ("waitwin", "portal-dialog", 15.0),
        )
        with self.assertRaises(ValueError):
            x.parse_action("bogus:1")

    def test_anchored_steps_resolve_to_the_named_point(self):
        # D249: @NAME is ANCHORS[NAME]; ~DX,DY is a signed offset; drag takes two endpoints.
        self.assertEqual(x.parse_action("click:@tb.bold=bold"), ("click", "bold", 120, 84))
        self.assertEqual(x.parse_action("clickright:@tb.bold=bold-right"),
                         ("clickright", "bold-right", 120, 84))
        self.assertEqual(x.parse_action("click:@tb.bold~-5,3=bold-off"),
                         ("click", "bold-off", 115, 87))
        self.assertEqual(x.parse_action("wheel:@tb.bold,4=wheeled"),
                         ("wheel", "wheeled", 120, 84, 4))
        self.assertEqual(x.parse_action("drag:@tb.bold>@tb.italic=range"),
                         ("drag", "range", 120, 84, 148, 84))
        self.assertEqual(x.parse_action("drag:@tb.bold~1,2>@tb.italic~-3,4=range-off"),
                         ("drag", "range-off", 121, 86, 145, 88))

    def test_an_unknown_anchor_fails_at_parse_time(self):
        with self.assertRaises(ValueError) as caught:
            x.parse_action("click:@no.such.anchor=label")
        self.assertIn("unknown anchor 'no.such.anchor'", str(caught.exception))
        with self.assertRaises(ValueError):
            x.parse_action("drag:@tb.bold>@no.such.anchor=label")

    def test_every_anchor_is_inside_the_harness_window(self):
        width, height = (int(v) for v in x.SIZE.split())
        for name, (px, py) in x.ANCHORS.items():
            with self.subTest(anchor=name):
                if not name.startswith("portal."):
                    self.assertTrue(0 <= px < width and 0 <= py < height,
                                    f"{name} at {px},{py} is outside {width}x{height}")

    def test_the_display_is_the_candidate_with_the_headless_geometry(self):
        seen = []

        def run(args, env=None):
            seen.append(env["DISPLAY"])
            return Result("1280 720" if env["DISPLAY"] == ":2" else "1920 1080")

        self.assertEqual(x.xwayland_display(run, "xdotool"), ":2")
        self.assertEqual(seen, [":0", ":1", ":2"])

    def test_the_display_reports_failure_when_no_candidate_matches(self):
        self.assertIsNone(x.xwayland_display(lambda args, env=None: Result("1 1"), "xdotool"))

    def test_the_app_uses_the_x11_backend_in_a_private_state_dir(self):
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            env = x.app_environment({"WAYLAND_DISPLAY": "wayland-1", "XAUTHORITY": "/host/auth"},
                                    ":2", pathlib.Path(tmp), "/path/to/libpdfium.so")
            self.assertNotIn("WAYLAND_DISPLAY", env)
            self.assertNotIn("WAYLAND_SOCKET", env)
            self.assertEqual(env["DISPLAY"], ":2")
            self.assertEqual(env["XDG_STATE_HOME"], tmp)
            self.assertEqual(env["REGOLITH_PDFIUM"], "/path/to/libpdfium.so")

    def test_every_capture_starts_on_the_same_note(self):
        self.assertIn('path = "blocks/Rich blocks.md"', x.STARTUP_LAYOUT)
        self.assertIn("[[tab]]", x.STARTUP_LAYOUT)
        self.assertIn("[[node]]", x.STARTUP_LAYOUT)

    def test_app_ready_waits_for_the_note_mode_marker(self):
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            log_dir = pathlib.Path(tmp)
            self.assertFalse(x.app_ready(log_dir))
            (log_dir / "regolith.log").write_text(
                "start    vault /tmp/vault theme light\n", encoding="utf-8")
            self.assertFalse(x.app_ready(log_dir), "a mapped window is not yet a clickable app")
            (log_dir / "regolith.log").write_text(
                "start    vault /tmp/vault theme light\nmode     LivePreview\n", encoding="utf-8")
            self.assertTrue(x.app_ready(log_dir))

    def test_every_scenario_action_parses(self):
        for name, actions in x.SCENARIOS.items():
            for action in actions:
                with self.subTest(scenario=name, action=action):
                    verb = x.parse_action(action)[0]
                    self.assertIn(
                        verb,
                        {
                            "click",
                            "clickright",
                            "drag",
                            "drag2",
                            "wheel",
                            "wheelctrl",
                            "key",
                            "keydown",
                            "keyup",
                            "type",
                            "wait",
                            "waitlog",
                            "waitwin",
                            "write",
                            "move",
                            "doubleclick",
                            "launch",
                        },
                    )

    def test_launch_names_the_files_and_the_capture(self):
        # D279: `launch:PATH|PATH=NAME` runs the app binary again so the running instance gets
        # the request through the single-instance handoff.
        self.assertEqual(
            x.parse_action("launch:/a/one.md|/a/two.md=second-launch"),
            ("launch", "second-launch", ["/a/one.md", "/a/two.md"]),
        )

    def test_doubleclick_names_a_point_like_a_click(self):
        self.assertEqual(
            x.parse_action("doubleclick:@tb.bold=twice"), ("doubleclick", "twice", 120, 84)
        )

    def test_move_is_a_hover_with_no_press(self):
        # D259: `move` names a point like a click does, and the runner only moves the pointer there.
        self.assertEqual(x.parse_action("move:10,20=hover"), ("move", "hover", 10, 20))
        self.assertEqual(
            x.parse_action("move:@tb.bold=hover-bold"), ("move", "hover-bold", 120, 84)
        )

    def test_batch_output_directories_match_the_single_run_layout(self):
        base = "/workspace/tmp/Logs/run/x11-screenshots"
        self.assertEqual(x.out_for("appearance-all", base, False), pathlib.Path(base))
        self.assertEqual(x.out_for("appearance-all", base, True),
                         pathlib.Path("/workspace/tmp/Logs/run/x11-screenshots-appearance-all"))
        self.assertEqual(x.out_for("print", base, True),
                         pathlib.Path("/workspace/tmp/Logs/run/x11-screenshots-print"))
        self.assertEqual(x.out_for("history-refused", base, True),
                         pathlib.Path("/workspace/tmp/Logs/run/x11-screenshots-history-refused"))
        self.assertEqual(x.out_for("print", base, False), pathlib.Path(base))

    def test_scenario_actions_substitute_the_print_destination(self):
        dest = pathlib.Path("/workspace/tmp/print-dest")
        actions = x.scenario_actions("print", dest)
        typed = [action for action in actions if action[0] == "type"]
        self.assertEqual(typed, [("type", "destination-typed", f"{dest}/")])
        self.assertTrue(any(action[0] == "key" and action[2] == "Return" for action in actions))
        self.assertTrue(any(action[1] == "select-folder" for action in actions))

    def test_a_write_action_carries_a_path_and_text(self):
        verb, name, path, text = x.parse_action(
            r"write:Welcome.md|# A\n\nB = C\n=external-change"
        )
        self.assertEqual((verb, name, path), ("write", "external-change", "Welcome.md"))
        self.assertEqual(text, "# A\n\nB = C\n")

    def test_the_click_probe_stays_inside_the_screen(self):
        self.assertEqual(x.click_probe_region(0, 0, 1280, 720), "0,0 360x360")
        self.assertEqual(x.click_probe_region(640, 360, 1280, 720), "620,340 360x360")
        self.assertEqual(x.click_probe_region(1279, 719, 1280, 720), "920,360 360x360")

    def test_a_click_is_only_retried_when_no_trace_at_all_appears(self):
        # D234: the harness polls the log and the pixels for a delivery trace; a click that
        # left either must never be sent a second time (a repeat toggles a menu shut).
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            log = pathlib.Path(tmp)
            (log / "app.log").write_text("start\n", encoding="utf-8")
            before = x.log_size(log)
            before_png = log / "before.ppm"
            after_png = log / "after.ppm"
            before_png.write_bytes(b"P6 same")
            self.assertFalse(
                x.wait_effect(
                    log, before, before_png,
                    lambda path: after_png.write_bytes(b"P6 same") or True,
                    after_png, 0.3,
                ),
                "nothing logged and nothing painted: the press may be repeated",
            )
            self.assertTrue(
                x.wait_effect(
                    log, before, before_png,
                    lambda path: after_png.write_bytes(b"P6 other") or True,
                    after_png, 0.3,
                ),
                "a painted control is a trace even when it logs nothing",
            )
            with (log / "app.log").open("a", encoding="utf-8") as file:
                file.write("click    menu File\n")
            self.assertTrue(
                x.wait_effect(log, before, before_png, lambda path: False, after_png, 0.3),
                "a line the app wrote is a trace too",
            )

    def test_a_key_waits_for_its_resolved_line(self):
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            log = pathlib.Path(tmp)
            (log / "app.log").write_text("start\n", encoding="utf-8")
            self.assertFalse(x.wait_input(log, "resolved ", 0, 0.2))
            with (log / "app.log").open("a", encoding="utf-8") as file:
                file.write("resolved ctrl-alt-shift-m -> regolith::OpenMonthlyNote\n")
            self.assertTrue(x.wait_input(log, "resolved ", 0, 0.2))

    def test_pixel_comparison_treats_a_missing_capture_as_changed(self):
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            before = pathlib.Path(tmp) / "before.ppm"
            after = pathlib.Path(tmp) / "after.ppm"
            self.assertTrue(x.pixels_differ(before, after), "an unreadable capture is not evidence")
            before.write_bytes(b"P6 same")
            after.write_bytes(b"P6 same")
            self.assertFalse(x.pixels_differ(before, after))
            after.write_bytes(b"P6 other")
            self.assertTrue(x.pixels_differ(before, after))

    def test_shards_split_every_scenario_exactly_once(self):
        names = [f"s{i}" for i in range(70)]
        for shards in (1, 2, 3, 4, 7):
            slices = [x.shard_names(names, shards, index) for index in range(shards)]
            self.assertEqual(sorted(name for part in slices for name in part), sorted(names),
                             f"{shards} shards must keep every scenario")
            self.assertEqual(sum(len(part) for part in slices), len(names))
            self.assertEqual(len({name for part in slices for name in part}), len(names),
                             "no scenario may run in two shards at once")

    def test_costed_shards_are_disjoint_complete_and_balanced(self):
        names = list(x.SCENARIOS)
        costs = {name: len(x.SCENARIOS[name]) for name in names}
        for shards in (2, 3, 4, 6):
            slices = [x.shard_names(names, shards, index, costs) for index in range(shards)]
            self.assertEqual(sorted(name for part in slices for name in part), sorted(names),
                             f"{shards} costed shards must keep every scenario")
            load = [sum(costs[name] for name in part) for part in slices]
            # Longest-first dealing leaves no shard with a wildly heavier share: a perfect split
            # of the total is the lower bound, and the heaviest single scenario is the worst case.
            heaviest = max(load)
            average = sum(load) / shards
            self.assertLessEqual(heaviest, average + max(costs.values()),
                                 f"{shards} shards are unbalanced: {load}")

    def test_a_shard_index_outside_its_count_is_refused(self):
        with self.assertRaises(ValueError):
            x.shard_names(["a"], 0, 0)
        with self.assertRaises(ValueError):
            x.shard_names(["a"], 2, 2)
        with self.assertRaises(ValueError):
            x.shard_names(["a"], 2, -1)
        self.assertEqual(x.shard_names(["a", "b"], 4, 3), [])

    def test_a_shard_takes_only_a_display_it_has_not_seen_or_claimed(self):
        # :0 was answering before this shard started, :1 is another live shard's; only :2 is ours.
        answered = {":0", ":1", ":2"}

        def run(args, env=None):
            return Result(x.SIZE if env and env.get("DISPLAY") in answered else "1 1")

        self.assertEqual(x.claim_display(run, "xdotool", [":0"], [":1"], timeout=0.3), ":2")

    def test_a_display_that_never_answers_fails_with_what_was_taken(self):
        def run(args, env=None):
            return Result("1 1")

        with self.assertRaises(RuntimeError) as caught:
            x.claim_display(run, "xdotool", [":0"], [":1"], timeout=0.2)
        self.assertIn(":0", str(caught.exception))
        self.assertIn(":1", str(caught.exception))

    def test_claims_round_trip_and_are_deduplicated(self):
        with tempfile.TemporaryDirectory(dir=x.TMP_ROOT) as tmp:
            path = pathlib.Path(tmp) / "claims"
            self.assertEqual(x.read_claimed_displays(path), [])
            x.write_claimed_displays(path, [":3", ":1", ":3"])
            self.assertEqual(x.read_claimed_displays(path), [":1", ":3"])


if __name__ == "__main__":
    unittest.main()
