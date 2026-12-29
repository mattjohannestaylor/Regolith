#!/usr/bin/env python3
"""Tests for scripts/test_summary.py. Run with: python3 scripts/test_test_summary.py

The logs below imitate cargo's output. They need no cargo, so they can be run in any environment.
"""
import os
import pathlib
import sys
import tempfile
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import test_summary as ts  # noqa: E402

STUB = "tests/acceptance_pending.rs"
ACCEPTANCE = "tests/acceptance.rs"


def section(binary, name, panic, stdout_before=""):
    """One test binary's run in which `name` fails, laid out the way cargo prints it.

    `panic` is the list of lines printed after the panic header (the message and anything else).
    """
    body = "\n".join(panic)
    return f"""     Running {binary} (target/debug/deps/t-1)

running 1 test
test {name} ... FAILED

failures:

---- {name} stdout ----
{stdout_before}thread '{name}' panicked at {binary.split()[-1]}:3:5:
{body}

note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

failures:
    {name}

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

"""


def pending_msg(req, check="the check text"):
    return "ACCEPTANCE PENDING [%s]: %s" % (req, check)


class Classification(unittest.TestCase):
    def assert_pending(self, text):
        result = ts.analyze(text)
        self.assertEqual(result["real"], [], result["real"])
        return result

    def assert_real(self, text, reason_part=None):
        result = ts.analyze(text)
        self.assertEqual(result["pending"], [])
        self.assertEqual(len(result["real"]), 1, result)
        if reason_part is not None:
            self.assertIn(reason_part, result["real"][0][2])
        return result

    def test_a_stub_in_the_stub_file_with_its_own_id_is_pending(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])
        result = self.assert_pending(text)
        self.assertEqual(result["pending"], ["req_blk_3_pending"])

    def test_a_clause_letter_in_the_name_still_matches_its_base_requirement(self):
        text = section(STUB, "req_blk_3b_pending", [pending_msg("REQ-BLK-3")])
        self.assertEqual(ts.analyze(text)["pending"], ["req_blk_3b_pending"])

    def test_an_old_style_panic_line_is_read_too(self):
        text = f"""     Running {STUB} (target/debug/deps/t-1)

test req_vis_1_pending ... FAILED

failures:

---- req_vis_1_pending stdout ----
thread 'req_vis_1_pending' panicked at '{pending_msg("REQ-VIS-1")}', {STUB}:3:5

failures:
    req_vis_1_pending

test result: FAILED. 0 passed; 1 failed
"""
        self.assertEqual(ts.analyze(text)["pending"], ["req_vis_1_pending"])

    def test_a_real_assertion_that_quotes_the_phrase_is_not_pending(self):
        # The old classifier hid this: the phrase appears in the output, but the panic is an assertion.
        text = section(ACCEPTANCE, "req_blk_3_real", [
            "assertion `left == right` failed: ACCEPTANCE PENDING [REQ-BLK-3]: looks like a stub",
            "  left: 1", " right: 2"])
        self.assert_real(text, "not in tests/acceptance_pending.rs")

    def test_the_phrase_printed_before_a_real_panic_is_not_pending(self):
        text = section(STUB, "req_blk_3_pending", ["assertion failed: x == 2"],
                       stdout_before="ACCEPTANCE PENDING [REQ-BLK-3]: printed, then a real assertion\n")
        self.assert_real(text, "not an ACCEPTANCE PENDING message")

    def test_pending_called_outside_the_stub_file_is_real(self):
        text = section(ACCEPTANCE, "req_blk_3_real", [pending_msg("REQ-BLK-3")])
        self.assert_real(text, "calls pending() outside")

    def test_a_stub_whose_message_names_another_requirement_is_real(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-4")])
        self.assert_real(text, "names REQ-BLK-4 but the test is for REQ-BLK-3")

    def test_a_stub_that_panics_twice_is_real(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3"), "panicked at again"])
        self.assert_real(text, "panicked 2 times")

    def test_a_stub_with_a_name_outside_the_convention_is_real(self):
        text = section(STUB, "pending_blk", [pending_msg("REQ-BLK-3")])
        self.assert_real(text, "does not follow req_<area>_<n>_<rest>")

    def test_a_failure_with_no_captured_output_is_real(self):
        text = f"""     Running {ACCEPTANCE} (target/debug/deps/t-1)

test req_blk_3_real ... FAILED

test result: FAILED. 0 passed; 1 failed
"""
        self.assert_real(text, "no output captured")

    def test_the_same_name_in_two_binaries_is_classified_per_binary(self):
        text = (section(STUB, "req_blk_3_same", [pending_msg("REQ-BLK-3")])
                + section(ACCEPTANCE, "req_blk_3_same", ["assertion failed"]))
        result = ts.analyze(text)
        self.assertEqual(result["pending"], ["req_blk_3_same"])
        self.assertEqual(len(result["real"]), 1)
        self.assertEqual(result["real"][0][1], ACCEPTANCE)

    def test_a_build_error_is_reported_even_with_no_failing_test(self):
        text = """error[E0308]: mismatched types
error: could not compile `regolith-markdown-blocks` (test "acceptance") due to 1 previous error
"""
        result = ts.analyze(text + "test result: ok. 3 passed; 0 failed\n")
        self.assertTrue(result["build_errors"])

    def test_a_stub_followed_by_a_backtrace_is_still_pending(self):
        # logged sets RUST_BACKTRACE=1, so a backtrace follows the message instead of the note.
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3"), "", "stack backtrace:",
                                                    "   0: std::panicking::begin_panic"])
        self.assertEqual(ts.analyze(text)["pending"], ["req_blk_3_pending"])

    def test_cargos_summary_lines_are_not_counted_as_build_errors(self):
        # The owner's log of 0.3.5 had "error: 12 targets failed:" and "error: test failed, to rerun pass ...".
        text = """error: test failed, to rerun pass `-p regolith-markdown-editor-engine --lib`
error: 12 targets failed:
test result: FAILED. 0 passed; 1 failed
"""
        self.assertEqual(ts.analyze(text)["build_errors"], [])

    def test_a_log_without_cargo_output_is_an_error(self):
        with self.assertRaises(ValueError):
            ts.analyze("just some text\n")
    def test_a_failing_doctest_with_spaces_in_its_name_is_real(self):
        text = """   Doc-tests regolith_markdown_foo

running 1 test
test src/lib.rs - foo (line 1) ... FAILED

failures:

---- src/lib.rs - foo (line 1) stdout ----
thread 'src/lib.rs - foo (line 1)' panicked at src/lib.rs:1:1:
assertion failed

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
"""
        result = ts.analyze(text)
        self.assertEqual(result["pending"], [])
        self.assertEqual(len(result["real"]), 1, result)
        self.assertEqual(result["real"][0][0], "src/lib.rs - foo (line 1)")

    def test_a_crashed_test_process_is_real(self):
        text = f"""     Running {ACCEPTANCE} (target/debug/deps/t-1)

running 1 test
test req_blk_3_real ... error: test failed, to rerun pass `--test acceptance`

Caused by:
  process didn't exit successfully: `target/debug/deps/t-1` (signal: 11, SIGSEGV: invalid memory reference)
"""
        result = ts.analyze(text)
        self.assertTrue(result["real"], result)
        self.assertIn("process didn't exit successfully", result["real"][0][2])

    def test_a_result_summary_with_more_failures_than_failed_lines_is_real(self):
        text = section(ACCEPTANCE, "req_blk_3_real", ["assertion failed"])
        text = text.replace("1 failed", "2 failed")
        result = ts.analyze(text)
        self.assertEqual(len(result["real"]), 2, result)
        self.assertTrue(any("unaccounted" in entry[2].lower() or "report 2 failed" in entry[2]
                            for entry in result["real"]))

    def test_pending_requirements_lists_the_ids_of_pending_stubs(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])
        result = ts.analyze(text)
        self.assertEqual(result["pending_ids"], ["REQ-BLK-3"])


class Arguments(unittest.TestCase):
    def test_allowed_pending_accepts_both_spellings_and_commas(self):
        self.assertEqual(
            ts.parse_args(["test_summary.py", "--allowed-pending", "REQ-OCR-2, REQ-VLT-8"]),
            (None, {"REQ-OCR-2", "REQ-VLT-8"}, None),
        )
        path, allowed, error = ts.parse_args(
            ["test_summary.py", "--allowed-pending=REQ-WIN-11", "log.txt"]
        )
        self.assertEqual((path.name, allowed, error), ("log.txt", {"REQ-WIN-11"}, None))

    def test_allowed_pending_without_a_value_is_an_error(self):
        self.assertIsNotNone(ts.parse_args(["test_summary.py", "--allowed-pending"])[2])


def without_running_line(text):
    """Drop the `Running` line of a section, as if cargo printed it elsewhere."""
    return "\n".join(line for line in text.split("\n") if not line.lstrip().startswith("Running "))


class SourceAttribution(unittest.TestCase):
    # The log of the owner's 0.3.19 run (Logs_1.zip, 22:57): the editor-ui stub's failure sits under the
    # `Running` line of a different binary, so the binary named in the log is wrong for it.
    def misattributed_stub(self, name):
        return (f"     Running {ACCEPTANCE} (target/debug/deps/t-2)\n"
                + without_running_line(section(STUB, name, [pending_msg("REQ-BLK-3")])))

    def test_a_stub_named_under_another_binary_is_pending_when_its_source_says_so(self):
        text = self.misattributed_stub("req_blk_3_pending")
        result = ts.analyze(text, sources=({"req_blk_3_pending"}, set()))
        self.assertEqual(result["pending"], ["req_blk_3_pending"])
        self.assertEqual(result["real"], [])

    def test_without_source_information_the_logged_binary_still_decides(self):
        text = self.misattributed_stub("req_blk_3_pending")
        result = ts.analyze(text)
        self.assertEqual(result["pending"], [])
        self.assertIn("calls pending() outside tests/acceptance_pending.rs", result["real"][0][2])

    def test_a_name_defined_in_both_kinds_of_file_is_not_a_stub(self):
        text = self.misattributed_stub("req_blk_3_pending")
        result = ts.analyze(text, sources=({"req_blk_3_pending"}, {"req_blk_3_pending"}))
        self.assertEqual(result["pending"], [])
        self.assertEqual(len(result["real"]), 1)

    def test_a_stub_with_a_wrong_message_is_still_real_under_source_attribution(self):
        text = (f"     Running {ACCEPTANCE} (target/debug/deps/t-2)\n"
                + without_running_line(section(STUB, "req_blk_3_pending", ["assertion failed: x == 2"])))
        result = ts.analyze(text, sources=({"req_blk_3_pending"}, set()))
        self.assertEqual(result["pending"], [])
        self.assertIn("not an ACCEPTANCE PENDING message", result["real"][0][2])

    def test_stub_sources_reads_the_names_each_kind_of_file_defines(self):
        with tempfile.TemporaryDirectory() as d:
            root = pathlib.Path(d)
            tests = root / "crates" / "a" / "tests"
            tests.mkdir(parents=True)
            (tests / "acceptance_pending.rs").write_text("#[test]\nfn req_a_1_pending() {}\n")
            (tests / "acceptance.rs").write_text("#[test]\nfn req_a_2_real() {}\n")
            stubs, real = ts.stub_sources(root)
            self.assertEqual(stubs, {"req_a_1_pending"})
            self.assertEqual(real, {"req_a_2_real"})


class ExitStatus(unittest.TestCase):
    def run_main(self, text, *args):
        with tempfile.TemporaryDirectory() as d:
            path = pathlib.Path(d) / "test.log"
            path.write_text(text, encoding="utf-8")
            return ts.main(["test_summary.py", str(path), *args])

    def test_only_stubs_gives_zero(self):
        self.assertEqual(self.run_main(section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])), 0)

    def test_any_real_failure_gives_one(self):
        self.assertEqual(self.run_main(section(ACCEPTANCE, "req_blk_3_real", ["assertion failed"])), 1)

    def test_a_build_error_gives_one(self):
        text = "error: could not compile `x` due to 1 previous error\ntest result: ok. 1 passed; 0 failed\n"
        self.assertEqual(self.run_main(text), 1)

    def test_a_pending_id_inside_the_allowlist_gives_zero(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])
        self.assertEqual(
            self.run_main(text, "--allowed-pending", "REQ-BLK-3,REQ-OCR-2"), 0
        )
        self.assertEqual(self.run_main(text, "--allowed-pending=REQ-BLK-3"), 0)

    def test_a_pending_id_outside_the_allowlist_gives_one(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])
        self.assertEqual(
            self.run_main(text, "--allowed-pending", "REQ-OCR-2,REQ-VLT-8,REQ-WIN-11"), 1
        )

    def test_an_empty_allowlist_rejects_any_pending_id(self):
        text = section(STUB, "req_blk_3_pending", [pending_msg("REQ-BLK-3")])
        self.assertEqual(self.run_main(text, "--allowed-pending", ""), 1)

    def test_an_unapproved_pending_id_cannot_hide_alongside_an_approved_one(self):
        text = (
            f"     Running {STUB} (target/debug/deps/t-1)\n\nrunning 2 tests\n"
            "test req_blk_3_pending ... FAILED\n"
            "test req_blk_4_pending ... FAILED\n\nfailures:\n\n"
            "---- req_blk_3_pending stdout ----\n"
            "thread 'req_blk_3_pending' panicked at tests/acceptance_pending.rs:3:5:\n"
            f"{pending_msg('REQ-BLK-3')}\n\n"
            "---- req_blk_4_pending stdout ----\n"
            "thread 'req_blk_4_pending' panicked at tests/acceptance_pending.rs:9:5:\n"
            f"{pending_msg('REQ-BLK-4')}\n\n"
            "failures:\n    req_blk_3_pending\n    req_blk_4_pending\n\n"
            "test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n"
        )
        self.assertEqual(self.run_main(text, "--allowed-pending", "REQ-BLK-3"), 1)


class NewestLog(unittest.TestCase):
    def test_the_newest_cargo_test_log_is_chosen_and_others_are_skipped(self):
        with tempfile.TemporaryDirectory() as d:
            logs = pathlib.Path(d)
            (logs / "20261109-100000_cargo_check.log").write_text("# command:  cargo check --workspace\n")
            (logs / "20261109-110000_cargo_test.log").write_text("# command:  cargo test --workspace\n")
            (logs / "20261109-120000_python3_scripts_test_summary.py.log").write_text("# command:  python3 scripts/test_summary.py\n")
            saved = ts.LOG_DIR
            ts.LOG_DIR = logs
            try:
                self.assertEqual(ts.newest_test_log().name, "20261109-110000_cargo_test.log")
            finally:
                ts.LOG_DIR = saved

    def test_newest_uses_the_write_time_not_the_path_order(self):
        with tempfile.TemporaryDirectory() as d:
            logs = pathlib.Path(d)
            # Curated evidence under Logs/review sorts after a run folder by name, but the
            # command that just ran wrote its log last and is the one to summarize.
            curated = logs / "review" / "old_cargo_test.log"
            curated.parent.mkdir()
            curated.write_text("# command:  cargo test --workspace\n")
            latest = logs / "20261126-091146" / "new_cargo_test.log"
            latest.parent.mkdir()
            latest.write_text("# command:  cargo test --workspace\n")
            now = time.time()
            os.utime(curated, (now - 3600, now - 3600))
            os.utime(latest, (now, now))
            saved = ts.LOG_DIR
            ts.LOG_DIR = logs
            try:
                self.assertEqual(ts.newest_test_log(), latest)
            finally:
                ts.LOG_DIR = saved


class Interleaving(unittest.TestCase):
    """cargo's stderr lines spliced into a test binary's output, as `cargo xtask logged` can write them (0.3.32 log)."""

    HEAD = f"""     Running {STUB} (target/debug/deps/t-1)

running 1 test
test req_blk_3_pending ... FAILED
"""

    def failure(self, between_failed_and_block="", after_panic_header="", in_backtrace="", message=None):
        message = message if message is not None else pending_msg("REQ-BLK-3")
        return (self.HEAD + between_failed_and_block + """
failures:

---- req_blk_3_pending stdout ----
thread 'req_blk_3_pending' panicked at tests/acceptance_pending.rs:3:5:
""" + after_panic_header + message + """

stack backtrace:
   0: rust_begin_unwind
""" + in_backtrace + """note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.

failures:
    req_blk_3_pending

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
""")

    def test_a_running_line_between_the_failed_line_and_its_block_does_not_hide_the_block(self):
        text = self.failure(between_failed_and_block="     Running unittests src/lib.rs (target/debug/deps/other-2)\n")
        result = ts.analyze(text)
        self.assertEqual(result["real"], [], result["real"])
        self.assertEqual(result["pending"], ["req_blk_3_pending"])

    def test_a_cargo_line_right_after_the_panic_header_does_not_replace_the_message(self):
        text = self.failure(after_panic_header="error: test failed, to rerun pass `-p regolith-markdown-media --test acceptance_pending`\n")
        result = ts.analyze(text)
        self.assertEqual(result["real"], [], result["real"])
        self.assertEqual(result["pending"], ["req_blk_3_pending"])

    def test_a_running_line_inside_the_backtrace_changes_nothing(self):
        text = self.failure(in_backtrace="     Running tests/hayro_backend.rs (target/debug/deps/h-3)\n")
        self.assertEqual(ts.analyze(text)["pending"], ["req_blk_3_pending"])

    def test_the_noise_is_not_shown_in_the_report_of_a_real_failure(self):
        text = self.failure(
            after_panic_header="error: test failed, to rerun pass `-p x --test acceptance_pending`\n",
            message="assertion `left == right` failed\n  left: 1\n right: 2",
        )
        result = ts.analyze(text)
        self.assertEqual(result["pending"], [])
        self.assertEqual(len(result["real"]), 1)
        shown = result["real"][0][3]
        self.assertIn("left: 1", shown)
        self.assertNotIn("to rerun pass", shown)

    def test_every_failure_finds_its_own_block_when_the_blocks_come_after_all_the_failed_lines(self):
        text = f"""     Running {STUB} (target/debug/deps/t-1)

running 2 tests
test req_blk_3_pending ... FAILED
test req_blk_4_pending ... FAILED
     Running tests/other.rs (target/debug/deps/o-2)

failures:

---- req_blk_3_pending stdout ----
thread 'req_blk_3_pending' panicked at tests/acceptance_pending.rs:3:5:
{pending_msg("REQ-BLK-3")}

---- req_blk_4_pending stdout ----
thread 'req_blk_4_pending' panicked at tests/acceptance_pending.rs:9:5:
{pending_msg("REQ-BLK-4")}

failures:
    req_blk_3_pending
    req_blk_4_pending

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
"""
        result = ts.analyze(text)
        self.assertEqual(result["real"], [], result["real"])
        self.assertEqual(sorted(result["pending"]), ["req_blk_3_pending", "req_blk_4_pending"])


if __name__ == "__main__":
    unittest.main()
