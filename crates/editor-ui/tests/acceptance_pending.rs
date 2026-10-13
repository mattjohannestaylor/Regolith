//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_ed_4_pending() {
    pending(
        "REQ-ED-4",
        r##"Proportional prose fonts are supported; monospace is used for code."##,
    );
}

#[test]
fn req_ed_7_pending() {
    pending(
        "REQ-ED-7",
        r##"Correct IME composition, bidirectional text, grapheme-cluster editing, emoji and CJK."##,
    );
}

#[test]
fn req_ed_8_pending() {
    pending(
        "REQ-ED-8",
        r##"Screen-reader exposure of text, caret and selection; full keyboard operation; high-contrast and reduced-motion support."##,
    );
}

#[test]
fn req_ed_9_pending() {
    pending(
        "REQ-ED-9",
        r##"Performance budgets in 7.5."##,
    );
}

#[test]
fn req_ed_10_pending() {
    pending(
        "REQ-ED-10",
        r##"Spell-check through the operating system's service; ignores code and URLs."##,
    );
}
