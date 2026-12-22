#!/usr/bin/env python3
"""The acceptance tests of `crates/*/tests/` must match `scripts/test_list.txt` (T5, D360).

A deleted, renamed, ignored or newly stubbed acceptance test otherwise leaves the gate green: fewer
tests simply pass. The list makes each of those a line in the diff.

    python3 scripts/check_test_list.py            # compare; exit 1 on a difference
    python3 scripts/check_test_list.py --update   # write the list after a change made on purpose
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "scripts" / "test_list.txt"
TEST_RE = re.compile(r"((?:^[ \t]*(?:#\[.*\]|//.*)[ \t]*\n)+)[ \t]*(?:async )?fn (\w+)\s*\(", re.M)


def tests_in(root):
    """`crate/file name` of every test, with ` stub` or ` ignored` after those that do not check anything."""
    found = set()
    for path in sorted((root / "crates").glob("*/tests/*.rs")):
        for match in TEST_RE.finditer(path.read_text(encoding="utf-8", errors="replace")):
            attributes, name = match.groups()
            if not re.search(r"^\s*#\[(?:\w+::)?test\b", attributes, re.M):
                continue
            line = "%s/%s %s" % (path.parent.parent.name, path.stem, name)
            if re.search(r"^\s*#\[ignore", attributes, re.M):
                line += " ignored"
            elif path.stem == "acceptance_pending":
                line += " stub"
            found.add(line)
    return found


def differences(listed, found):
    """What to report, one line each; empty when the list is right."""
    out = ["gone or changed: " + line for line in sorted(listed - found)]
    out += ["not in the list: " + line for line in sorted(found - listed)]
    out += ["ignored: " + line for line in sorted(found) if line.endswith(" ignored")]
    return out


def main(argv):
    found = tests_in(ROOT)
    if not found:
        print("no tests found under %s" % ROOT, file=sys.stderr)
        return 2
    if argv[1:] == ["--update"]:
        LIST.write_text("".join(line + "\n" for line in sorted(found)), encoding="utf-8")
        print("%d tests written to %s" % (len(found), LIST))
        return 0
    listed = set(LIST.read_text(encoding="utf-8").splitlines())
    problems = differences(listed, found)
    for line in problems:
        print(line)
    if problems:
        print("If the change is meant, run scripts/check_test_list.py --update and commit the list.")
        return 1
    print("TEST LIST OK: %d acceptance tests" % len(found))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
