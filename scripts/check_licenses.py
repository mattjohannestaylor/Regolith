#!/usr/bin/env python3
"""License and advisory checks (ARCHITECTURE_AND_DESIGN.md 11.1, D102). Needs: cargo install cargo-deny.

This is the check; `check-licenses.sh` only calls it. It is Python so that it runs the same on Linux and on Windows, which
has no bash. Run from anywhere: it works in the repository root.

UNTESTED against cargo-deny itself: written without running it (D54). Its own paths (success, a failing check, no cargo)
are tested in `test_check_licenses.py`.
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COMMAND = ["cargo", "deny", "--config", "deny.toml", "check"]


def run(runner=subprocess.run):
    """Run `cargo deny check` in the repository root. Returns the exit status."""
    try:
        result = runner(COMMAND, cwd=ROOT)
    except FileNotFoundError:
        print(
            "cargo was not found on PATH. Install a Rust toolchain, then: cargo install cargo-deny",
            file=sys.stderr,
        )
        return 127
    if result.returncode != 0:
        return result.returncode
    print("license checks ok")
    return 0


if __name__ == "__main__":
    sys.exit(run())
