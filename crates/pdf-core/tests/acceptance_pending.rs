//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_pdf_1_pending() {
    pending(
        "REQ-PDF-1",
        r##"Page-virtualized viewer: continuous scroll, zoom and fit modes, thumbnails, outline, text layer for selection and search, internal and external links, dark-mode invert, password prompt, a clear reason on failure with "open in system viewer".  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_2_pending() {
    pending(
        "REQ-PDF-2",
        r##"Rendering backend behind a trait (D7). `[V]` Zorite's gpui-pdf uses the pure-Rust hayro renderer. `[U]` PDFium bindings are the high-fidelity alternative; MuPDF is AGPL.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_3_pending() {
    pending(
        "REQ-PDF-3",
        r##"Link and embed syntax: `[[file.pdf#page=3]]` and `![[file.pdf#page=3]]`.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_4_pending() {
    pending(
        "REQ-PDF-4",
        r##"Highlights (text selection or area) with color and optional note. Stored in a sidecar JSON file with stable annotation IDs (D14). The PDF itself is never modified.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_5_pending() {
    pending(
        "REQ-PDF-5",
        r##"Copy selection as a quote with a backlink: inserts a blockquote and a link of the form `[[file.pdf#annot=<id>\|file, p. 3]]`.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_6_pending() {
    pending(
        "REQ-PDF-6",
        r##"The PDF's side panel lists notes that reference it, grouped by page.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_7_pending() {
    pending(
        "REQ-PDF-7",
        r##"PDF++ link compatibility is page-level only. `[U]` PDF++ selection indices refer to the text-item numbering of the JavaScript PDF library it uses, which another renderer cannot reproduce reliably. Import `page=` and ignore `selection=`.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}

#[test]
fn req_pdf_8_pending() {
    pending(
        "REQ-PDF-8",
        r##"Memory bounded: rendered pages live in an LRU cache keyed by page and zoom (PDF pages are vault content, so raster output is allowed under HC-9; see D32). A 1,000-page PDF opens and scrolls within budget.  ACCEPTANCE: Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests."##,
    );
}
