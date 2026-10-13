//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_draw_1_pending() {
    pending(
        "REQ-DRAW-1",
        r##"SVG renders through a Rust SVG renderer. `[V]` gpui-component depends on resvg; writ depends on resvg.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_draw_2_pending() {
    pending(
        "REQ-DRAW-2",
        r##"A draw.io SVG (the SVG embeds the diagram source) is detected, rendered, and offers "open in external editor" with a configurable command. The file is watched and re-rendered on change. `[U]` Detection by the embedded diagram attribute on the root element.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_draw_3_pending() {
    pending(
        "REQ-DRAW-3",
        r##"Raw `.drawio` files show a file card with "open externally".  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_draw_4_pending() {
    pending(
        "REQ-DRAW-4",
        r##"Audio, video and unknown types show a file card.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_img_1_pending() {
    pending(
        "REQ-IMG-1",
        r##"The pipeline above, with a per-vault policy and an optional "ask each time" dialog.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_img_2_pending() {
    pending(
        "REQ-IMG-2",
        r##"Batch tools: convert, compress or rename existing images in a folder or the vault, with a dry-run list, a snapshot first, and link updates when extensions or names change.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_img_3_pending() {
    pending(
        "REQ-IMG-3",
        r##"Drag-resize in the editor writes the size suffix into the link text. Default syntax follows Obsidian (`![[img.webp\|300]]` and `![alt\|300](path)`); see D15.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_img_4_pending() {
    pending(
        "REQ-IMG-4",
        r##"Image editor (modal): crop (free and fixed aspect), rotate (90 degrees and free), flip, resize, annotate (arrow, line, rectangle, ellipse, text, pen, highlighter, blur or pixelate, numbered markers), undo and redo, save as new or replace (replace takes a snapshot).  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}

#[test]
fn req_img_5_pending() {
    pending(
        "REQ-IMG-5",
        r##"Thumbnails are cached under `.regolith/cache/`.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}
