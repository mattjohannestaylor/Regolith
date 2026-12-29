#!/usr/bin/env python3
"""Summarize a `cargo test` log: real failures first, pending-requirement stubs counted apart.

    cargo xtask logged cargo test --workspace --no-fail-fast
    python3 scripts/test_summary.py            # reads the newest cargo-test log in Logs/
    python3 scripts/test_summary.py Logs/<file>.log
    python3 scripts/test_summary.py Logs/<file>.log --allowed-pending REQ-OCR-2,REQ-VLT-8,REQ-WIN-11

A failing test counts as a pending stub (the stubs of Gate 0, task G0-6) only when all of these hold:

  1. It is defined in `tests/acceptance_pending.rs` of its crate (cargo prints the test binary it ran).
  2. Its name follows `req_<area>_<n>_<rest>`, which gives its requirement `REQ-<AREA>-<n>`.
  3. It panicked exactly once, and that panic's message is `ACCEPTANCE PENDING [REQ-<AREA>-<n>]: <check>`,
     with the same requirement ID as its name.

Anything else that fails, and every build error, is reported in full with the reason it was not
classified as a stub. A log with no cargo-test output is an error.

Until 0.3.34 `cargo xtask logged` read cargo's stderr and the test binaries' stdout as two pipes on two threads and wrote
each line as it arrived, so cargo's own lines (`Running ...`, `error: test failed, to rerun pass ...`, `Doc-tests ...`)
could land in the middle of a test binary's output, and a later binary's `Running` line could come before an earlier
binary's failure block. Logs made since 0.3.34 are in the order the command wrote them (one pipe). This script still finds
a failure's block by its name, not by where the `Running` lines fall, and drops cargo's stderr lines from a block before it
reads the panic message, so the logs made before 0.3.34 read correctly too (0.3.33).

A failure that cargo reports in a result summary but that has no `FAILED` line (a doctest name with
spaces, a test binary that crashed or was killed before printing its result) is reported too, never
counted as a pass. A `process didn't exit successfully` line, an empty `test failed` report and a log
with test output but no `test result` summary are treated as real failures for the same reason.

Exit status is 0 only when there are no real failures, no unaccounted failures and no build errors.
With `--allowed-pending ID,ID,...`, any pending requirement ID outside that allowlist is an error too.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LOG_DIR = ROOT / "Logs"
STUB_BINARY = "tests/acceptance_pending.rs"

RUNNING_RE = re.compile(r"^\s*Running (.+?) \(", re.M)
# Rust doctest names contain spaces (`src/lib.rs - foo (line 1)`), so a test name is any non-empty
# run of characters, not one whitespace-delimited token.
FAILED_RE = re.compile(r"^test (.+?) \.\.\. FAILED$", re.M)
BLOCK_RE = re.compile(r"^---- (.+?) stdout ----\n(.*?)(?=^---- .+? stdout ----\n|^failures:\n|^test result:|\Z)", re.M | re.S)
RESULT_RE = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed", re.M)
CRASH_RE = re.compile(r"^.*process didn't exit successfully.*$", re.M)
# Lines cargo writes to stderr, which the log can splice into a test binary's stdout (see the module docstring).
CARGO_NOISE_RE = re.compile(
    r"^(?:\s*Running .+ \(.+\)"
    r"|\s*Doc-tests .+"
    r"|\s*(?:Compiling|Finished|Fresh|Blocking) .*"
    r"|error: test failed, to rerun pass .*"
    r"|error: \d+ targets? failed:?"
    r"|\s+`cargo test .*`)$"
)
TEST_NAME_RE = re.compile(r"^req_([a-z]+)_(\d+)[a-z]?_(\w+)$")
OLD_PANIC_RE = re.compile(r"^thread '.*' panicked at '(.*)', \S+:\d+:\d+$")
PENDING_MSG_RE = re.compile(r"^ACCEPTANCE PENDING \[(REQ-[A-Z]+-\d+)\]: (.+)$", re.S)


def without_cargo_noise(output):
    """A test's captured output without the cargo stderr lines that were spliced into it."""
    if output is None:
        return None
    return "\n".join(line for line in output.split("\n") if not CARGO_NOISE_RE.match(line)).strip()


def panic_message(block):
    """Return (number of panics, message or None) for one test's captured output."""
    lines = block.split("\n")
    headers = [i for i, line in enumerate(lines) if "panicked at" in line]
    if len(headers) != 1:
        return len(headers), None
    line = lines[headers[0]]
    old = OLD_PANIC_RE.match(line)
    if old:  # older rustc: thread 'x' panicked at 'MESSAGE', file:line:col
        return 1, old.group(1)
    message = []  # newer rustc: the message follows on the next lines, up to a blank line or a note
    for following in lines[headers[0] + 1:]:
        if following.strip() == "" or following.startswith("note:"):
            break
        message.append(following)
    return 1, "\n".join(message) if message else None


def expected_requirement(test_name):
    """REQ-<AREA>-<n> for a test named req_<area>_<n>_<rest>, or None."""
    m = TEST_NAME_RE.match(test_name)
    if not m:
        return None
    return "REQ-%s-%s" % (m.group(1).upper(), m.group(2))


def stub_sources(root):
    """(names defined in a tests/acceptance_pending.rs, names defined in a tests/acceptance.rs) under `root`.

    Cargo prints each test binary's failures in an order that does not always match its `Running` lines (the lines
    for all binaries come first), so the binary a failure belongs to cannot always be read from the log. The source
    files say where each name is defined instead.
    """
    fn_re = re.compile(r"^\s*fn (\w+)\s*\(", re.M)
    stubs, real = set(), set()
    for path in (root / "crates").glob("*/tests/*.rs"):
        names = set(fn_re.findall(path.read_text(encoding="utf-8", errors="replace")))
        if path.name == "acceptance_pending.rs":
            stubs |= names
        elif path.name == "acceptance.rs":
            real |= names
    return stubs, real


def classify(name, binary, output, panics, message, sources=None):
    """Return ('pending', None) or ('real', reason) for one failed test.

    `sources` is the pair from `stub_sources`, or None. With it, a name defined only in a stub file is a stub
    whatever binary the log attributes the failure to. Without it, the binary named in the log decides.
    """
    if output is None:
        return "real", "no output captured for the failure"
    stub_by_source = sources is not None and name in sources[0] and name not in sources[1]
    if binary != STUB_BINARY and not stub_by_source:
        where = binary or "an unknown binary"
        if message and PENDING_MSG_RE.match(message):
            return "real", "calls pending() outside %s (found in %s)" % (STUB_BINARY, where)
        return "real", "not in %s (found in %s)" % (STUB_BINARY, where)
    want = expected_requirement(name)
    if want is None:
        return "real", "name does not follow req_<area>_<n>_<rest>"
    if panics != 1:
        return "real", "panicked %d times (a stub panics once)" % panics
    m = PENDING_MSG_RE.match(message or "")
    if not m:
        return "real", "the panic message is not an ACCEPTANCE PENDING message"
    if m.group(1) != want:
        return "real", "the stub's message names %s but the test is for %s" % (m.group(1), want)
    return "pending", None


def analyze(text, sources=None):
    """Classify every failure in a cargo-test log. `sources` is as in `classify`."""
    if not RESULT_RE.search(text) and not RUNNING_RE.search(text):
        raise ValueError("no cargo test output in this log")
    runs = [(m.start(), m.group(1)) for m in RUNNING_RE.finditer(text)]
    blocks = [(m.start(), m.group(1), m.group(2).strip()) for m in BLOCK_RE.finditer(text)]

    def binary_at(pos):
        found = None
        for start, name in runs:
            if start < pos:
                found = name
            else:
                break
        return found

    # A failure's block is the nearest one of that name after its `FAILED` line that no earlier failure has taken. The
    # `Running` lines are not used to bound the search: they can come before the block they precede (see the docstring).
    taken = set()

    def block_for(name, pos):
        for i, (start, bname, out) in enumerate(blocks):
            if bname == name and start > pos and i not in taken:
                taken.add(i)
                return without_cargo_noise(out)
        return None

    pending, real = [], []
    for m in FAILED_RE.finditer(text):
        name, pos = m.group(1), m.start()
        binary = binary_at(pos)
        output = block_for(name, pos)
        panics, message = panic_message(output) if output is not None else (0, None)
        kind, reason = classify(name, binary, output, panics, message, sources)
        if kind == "pending":
            pending.append(name)
        else:
            real.append((name, binary, reason, output))

    results = RESULT_RE.findall(text)
    passed = sum(int(n) for n, _ in results)
    failed_in_results = sum(int(n) for _, n in results)
    accounted = len(pending) + len(real)
    if failed_in_results > accounted:
        missing = failed_in_results - accounted
        real.append((
            "<unaccounted failures>",
            None,
            "test result summaries report %d failed test(s) but only %d FAILED line(s) were found "
            "(a crashed binary, a doctest or a test name the summary reader missed)"
            % (failed_in_results, accounted),
            None,
        ))
    # A test binary that aborts or is killed can print `process didn't exit successfully` or cargo's
    # `error: test failed` with no `test ... FAILED` line and no result summary at all.
    for m in CRASH_RE.finditer(text):
        line = m.group(0).strip()
        if "(exit status: 0)" not in line:
            real.append(("<crashed test process>", None, line, None))
    failed_lines = list(FAILED_RE.finditer(text))
    if (re.search(r"^error: test failed, to rerun pass", text, re.M)
            and not failed_lines and failed_in_results == 0):
        real.append((
            "<aborted test run>",
            None,
            "cargo reported `test failed` with no FAILED test line or result summary",
            None,
        ))
    # Compile errors only: rustc's `error[E....]` lines and cargo's `could not compile` lines. Cargo's own summary
    # lines (`error: test failed ...`, `error: 12 targets failed`) report failures already counted above.
    build_errors = [line for line in text.split("\n")
                    if re.match(r"^error\[E\d+\]: ", line) or "could not compile" in line]
    if RUNNING_RE.search(text) and not results and not build_errors and not real:
        real.append((
            "<truncated test run>",
            None,
            "the log has test output but no `test result` summary; the run crashed or was killed",
            None,
        ))
    pending_ids = sorted({expected_requirement(name) for name in pending} - {None})
    return {
        "passed": passed,
        "pending": pending,
        "pending_ids": pending_ids,
        "real": real,
        "build_errors": build_errors,
    }


def newest_test_log():
    """The newest log in Logs/ whose header records a `cargo test` command."""
    if not LOG_DIR.is_dir():
        return None
    for path in sorted(LOG_DIR.rglob("*.log"), key=lambda p: p.stat().st_mtime, reverse=True):
        head = path.read_text(encoding="utf-8", errors="replace")[:2000]
        if re.search(r"^# command:.*cargo test", head, re.M):
            return path
    return None


def parse_args(argv):
    """Return (log path or None, allowed pending ids or None, error or None)."""
    path = None
    allowed_pending = None
    args = list(argv[1:])
    index = 0
    while index < len(args):
        arg = args[index]
        if arg == "--allowed-pending":
            if index + 1 >= len(args):
                return None, None, "--allowed-pending needs a comma-separated list of requirement IDs"
            value = args[index + 1]
            index += 2
            allowed_pending = {part.strip() for part in value.split(",") if part.strip()}
        elif arg.startswith("--allowed-pending="):
            value = arg.split("=", 1)[1]
            index += 1
            allowed_pending = {part.strip() for part in value.split(",") if part.strip()}
        elif arg.startswith("-"):
            return None, None, "unknown option %s" % arg
        elif path is None:
            path = pathlib.Path(arg)
            index += 1
        else:
            return None, None, "unexpected argument %s" % arg
    return path, allowed_pending, None


def main(argv):
    path, allowed_pending, error = parse_args(argv)
    if error is not None:
        print("test_summary.py: %s" % error, file=sys.stderr)
        return 2
    if path is None:
        path = newest_test_log()
        if path is None:
            print("no cargo-test log found in Logs/; pass the log path as an argument", file=sys.stderr)
            return 2
    if not path.is_file():
        print("no such log: %s" % path, file=sys.stderr)
        return 2
    text = path.read_text(encoding="utf-8", errors="replace")
    try:
        result = analyze(text, sources=stub_sources(ROOT))
    except ValueError as e:
        print("%s: %s" % (path, e), file=sys.stderr)
        return 2

    unapproved = (
        sorted(set(result["pending_ids"]) - allowed_pending)
        if allowed_pending is not None
        else []
    )
    print("log: %s" % path)
    print("passed: %d   pending stubs: %d   REAL failures: %d   build errors: %d" % (
        result["passed"], len(result["pending"]), len(result["real"]), len(result["build_errors"])))
    print("pending requirements: %s" % (" ".join(result["pending_ids"]) or "(none)"))
    if allowed_pending is not None:
        print("allowed pending requirements: %s" % (" ".join(sorted(allowed_pending)) or "(none)"))
        if unapproved:
            print("UNAPPROVED PENDING REQUIREMENTS: %s" % " ".join(unapproved))
    if result["build_errors"]:
        print("\nBUILD ERRORS:")
        for line in result["build_errors"]:
            print(" ", line)
    for name, binary, reason, output in result["real"]:
        print("\n=== FAILED: %s   (in %s)" % (name, binary or "unknown binary"))
        print("why not a pending stub: %s" % reason)
        print(output or "(no output captured)")
    if not result["real"] and not result["build_errors"] and not unapproved:
        print("\nno real failures")
    return 1 if result["real"] or result["build_errors"] or unapproved else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
