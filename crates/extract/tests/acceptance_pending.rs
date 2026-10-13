//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_ocr_1_pending() {
    pending(
        "REQ-OCR-1",
        r##"Sources: PDF text layers (fast path), scanned PDFs and images (OCR). Output feeds the `extracted` search field and is cached by content hash under `.regolith/cache/`.  ACCEPTANCE: Fixture images and PDFs with known text meet a recall threshold for supported languages; cache hits skip work; the queue honors cancellation; CPU stays within a budget while the UI is responsive."##,
    );
}

#[test]
fn req_ocr_2_pending() {
    pending(
        "REQ-OCR-2",
        r##"An `OcrEngine` trait with interchangeable implementations. Release scope is Latin-script languages only (D8). `[V]` The pure-Rust ocrs engine is early preview and recognizes Latin script only. `[U]` Its accuracy on accented characters (French, German and similar) is untested. `[U]` Tesseract bindings cover many languages and are the fallback if ocrs is not accurate enough. `[U]` Platform engines (Windows OCR API, macOS Vision) are candidates.  ACCEPTANCE: Fixture images and PDFs with known text meet a recall threshold for supported languages; cache hits skip work; the queue honors cancellation; CPU stays within a budget while the UI is responsive."##,
    );
}

#[test]
fn req_ocr_3_pending() {
    pending(
        "REQ-OCR-3",
        r##"A prioritized job queue: files the user opened first, then the rest. Low CPU priority, user-visible progress, pause and resume, cancel, configurable concurrency. Disabled by default until the user opts in and picks languages.  ACCEPTANCE: Fixture images and PDFs with known text meet a recall threshold for supported languages; cache hits skip work; the queue honors cancellation; CPU stays within a budget while the UI is responsive."##,
    );
}

#[test]
fn req_ocr_4_pending() {
    pending(
        "REQ-OCR-4",
        r##"Extraction failures never block indexing of the rest.  ACCEPTANCE: Fixture images and PDFs with known text meet a recall threshold for supported languages; cache hits skip work; the queue honors cancellation; CPU stays within a budget while the UI is responsive."##,
    );
}
