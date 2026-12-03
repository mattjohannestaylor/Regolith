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
        r##"PARTLY DONE: `tests/pdfium_corpus.rs` now does both halves of the render clause with the backend the release ships. `req_pdf_1_every_corpus_file_draws_or_fails_with_a_reason_in_pdfium` opens and draws page 1 of all 242 files in `fixtures/pdf-corpus` (211 draw, 31 fail with a stated reason) and records `fixtures/pdf-corpus/pdfium-baseline.txt`, so a file that used to draw and stops fails. `req_pdf_1_pdfium_render_matches_the_reference_renderer_on_a_representative_set` renders 12 files (text, both page counts, a crop box, fonts, an annotation appearance stream, a form, a big table, the scanned photograph, a blank page, a form page and a linearised file) at 144 dpi and compares each with Poppler's `pdftoppm`; the block-mean threshold is 5 (9 for the scanned page, which the two rasterisers resample differently) and the measured worst is 7.50. Password prompt and clear failure reasons are unit-tested in `acceptance.rs`. NOT MET: math-heavy, CJK and large files are not in the corpus (it is PDFium's small test resources plus one scanned page), so those clauses have no fixture yet. To close this stub: add one representative math, CJK and large PDF each, with a reference render, and assert them in the same test. REQ-PDF-1."##,
    );
}
