//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_pdf_1_render_matches_the_reference_renderer_over_the_corpus() {
    pending(
        "REQ-PDF-1",
        r##"Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; password prompt and clear failure reasons in the viewer. Needs a backend; reasons are unit-tested in the contract."##,
    );
}

#[test]
fn req_pdf_8_a_thousand_page_pdf_opens_and_scrolls_within_budget() {
    pending(
        "REQ-PDF-8",
        r##"A 1,000-page PDF opens and scrolls within the budget in 7.5 with memory bounded by the page cache. Needs a backend and a window; the cache and the virtualization arithmetic are tested in acceptance.rs."##,
    );
}
