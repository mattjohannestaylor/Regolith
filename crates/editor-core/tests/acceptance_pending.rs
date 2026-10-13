//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_ed_14_a_5_mb_note_opens_and_edits_within_budget() {
    pending(
        "REQ-ED-14",
        r##"Notes up to 5 MB or 100k lines open and edit within budget via virtualization and incremental updates (budgets in 7.5, fixture F3). A benchmark with a regression threshold, not a unit test."##,
    );
}

#[test]
fn req_ed_14_pending() {
    pending(
        "REQ-ED-14",
        r##"Notes up to 5 MB or 100k lines open and edit within budget via virtualization and incremental parsing."##,
    );
}

#[test]
fn req_toc_2_pending() {
    pending(
        "REQ-TOC-2",
        r##"A `[TOC]` line renders as a live clickable table of contents and is never replaced by generated text. `[V]` Markion uses the same marker. Optionally interpret the TOC plugin's code-fence form read-only `[U]`."##,
    );
}
