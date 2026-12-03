#!/usr/bin/env python3
"""Keep `AGENTS.md` from copying the gate's step list again (D207).

The list of checks is written once, in `crates/xtask/src/verify.rs`, and printed by
`cargo xtask verify --list`. `AGENTS.md` used to carry a hand-kept copy; it drifted — the copy
omitted the real-window suites while the gate ran them — and every gate change forced an edit of the
instruction file. These tests fail if a future agent starts the copy again, or drops the pointer that
replaced it.
"""
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
AGENTS = ROOT / "AGENTS.md"


class AgentsCommands(unittest.TestCase):
    def test_agents_points_at_verify_list_instead_of_copying_the_steps(self):
        text = AGENTS.read_text()
        self.assertIn(
            "cargo xtask verify --list",
            text,
            "AGENTS.md must name `cargo xtask verify --list` as the authority for the steps (D207)",
        )
        # A whole-block copy starts with the formatting and clippy steps; the single-command
        # examples for the window suites further down are fine and do not start with these.
        duplicated = [
            line
            for line in text.splitlines()
            if line.startswith("cargo xtask logged cargo fmt")
            or line.startswith("cargo xtask logged cargo clippy")
        ]
        self.assertEqual(
            duplicated,
            [],
            "AGENTS.md has copied the gate's command block again; `cargo xtask verify --list` "
            "prints it and cannot drift (D207). Lines: " + repr(duplicated),
        )


if __name__ == "__main__":
    unittest.main()
