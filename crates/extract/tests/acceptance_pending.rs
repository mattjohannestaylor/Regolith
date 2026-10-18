//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_ocr_2_fixture_images_meet_the_recall_threshold_for_supported_languages() {
    pending(
        "REQ-OCR-2",
        r##"Fixture images and PDFs with known text meet a word-recall threshold (word_recall in the contract) for every supported Latin-script language, with accented French and German fixtures (the open question of REQ-OCR-2). Needs a real engine."##,
    );
}

#[test]
fn req_ocr_3_cpu_stays_within_budget_while_the_ui_stays_responsive() {
    pending(
        "REQ-OCR-3",
        r##"Low CPU priority and configurable concurrency: while a queue of OCR jobs runs, CPU stays within the budget of 7.5 and the UI thread stays responsive. A benchmark, not a unit test."##,
    );
}
