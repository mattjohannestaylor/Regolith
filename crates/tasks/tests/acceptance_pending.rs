//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_task_1_pending() {
    pending(
        "REQ-TASK-1",
        r##"A task is a list item with a checkbox. Status is any single character: space is to-do, `x` or `X` is done, others are custom statuses.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_2_pending() {
    pending(
        "REQ-TASK-2",
        r##"Metadata stays in the line as plain text, in either of two syntaxes, both parsed. Emoji tokens (Tasks plugin style) `[U]`: due, start, scheduled, created, done, cancelled, recurrence, priority, id, depends-on. Dataview-style inline fields: `[due:: 2026-10-12]`. The writer format is configurable (D24).  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_3_pending() {
    pending(
        "REQ-TASK-3",
        r##"Completing a task toggles the box and optionally stamps a done date. Completing a recurring task inserts the next occurrence per the rule, for both "fixed schedule" and "when done" modes.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_4_pending() {
    pending(
        "REQ-TASK-4",
        r##"Recurrence subset: every N days, weeks, months or years; weekday lists; day-of-month and "last day"; month-end clamping; time-zone and DST-safe date math.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_5_pending() {
    pending(
        "REQ-TASK-5",
        r##"A task panel with filters (status, due ranges, tags, path, priority), grouping, sorting and limits. Saved views are TOML files in `.regolith/views/` (tracked). Clicking jumps to the line; the checkbox toggles in place.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_6_pending() {
    pending(
        "REQ-TASK-6",
        r##"In-place toggles from the panel use a verified targeted edit: re-read the file, locate the line by number and text hash, and abort and re-index if it changed.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_7_pending() {
    pending(
        "REQ-TASK-7",
        r##"Quick-add captures a task into a configured inbox note.  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}

#[test]
fn req_task_8_pending() {
    pending(
        "REQ-TASK-8",
        r##"No query DSL inside note bodies (P4). Embedding a saved view in a note is a conscious trade-off and is out by default (D27).  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}
