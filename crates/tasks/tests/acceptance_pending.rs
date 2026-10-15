//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_task_8_pending() {
    pending(
        "REQ-TASK-8",
        r##"No query DSL inside note bodies (P4). Embedding a saved view in a note is a conscious trade-off and is out by default (D27).  ACCEPTANCE: Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes."##,
    );
}
