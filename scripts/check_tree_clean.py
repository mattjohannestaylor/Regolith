#!/usr/bin/env python3
"""Local "is the working tree committed?" check, standing in for the server checks deferred by D146.

Until the official release the owner wants checks to run locally, before a release, with no CI or
server setup. A release build must come from a committed tree: the xtask logs record the commit and
the dirty-path count, but nothing stops a build from an uncommitted state. This script fails when
`git status` reports any change so a release cannot be cut from a tree the owner has not seen.

Ignored paths (target/, Logs/, scratch files) are not reported: git already filters them. Run from
anywhere. Pass --root to check a different repository. Exit codes: 0 clean, 1 dirty, 2 git error,
127 git not installed.
"""
import argparse
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COMMAND = ["git", "status", "--porcelain=v1", "--untracked-files=all"]


def changed_paths(root: Path, runner=subprocess.run) -> list[str]:
    """Return the porcelain lines for uncommitted paths, or raise on a git failure."""
    result = runner(COMMAND, cwd=root, capture_output=True, text=True)
    if result.returncode != 0:
        raise RuntimeError(result.stderr.strip() or f"git status exited {result.returncode}")
    return [line for line in result.stdout.splitlines() if line.strip()]


def run(root: Path = ROOT, runner=subprocess.run) -> int:
    """Check the tree at root and print the result. Returns the exit status."""
    try:
        lines = changed_paths(Path(root), runner)
    except FileNotFoundError:
        print("git was not found on PATH; install git before cutting a release", file=sys.stderr)
        return 127
    except RuntimeError as error:
        print(f"WORKING TREE CHECK FAILED: git status could not run: {error}", file=sys.stderr)
        return 2
    if lines:
        print("WORKING TREE CHECK FAILED: uncommitted changes (commit or stash before a release):")
        for line in lines:
            print("  " + line)
        return 1
    print(f"working tree check ok: {root} is clean and committed")
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="repository to check (default: this repository)")
    sys.exit(run(parser.parse_args().root))
