//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_draw_1_svg_renders_match_golden_images() {
    pending(
        "REQ-DRAW-1",
        r##"SVG renders through resvg to golden images. Needs the renderer; detection of SVG and draw.io SVG is tested in acceptance.rs."##,
    );
}

#[test]
fn req_img_1_exif_orientation_is_applied_and_location_is_stripped_from_jpeg() {
    pending(
        "REQ-IMG-1",
        r##"Step 2 of the pipeline: EXIF orientation fixtures (all eight orientations) come out with the pixels turned and the orientation tag gone; location (GPS) metadata is removed by default. Needs a JPEG decoder and fixtures the testkit cannot generate yet (F5 JPEG)."##,
    );
}

#[test]
fn req_img_1_photographs_become_lossy_webp_or_jpeg_within_the_size_tolerance() {
    pending(
        "REQ-IMG-1",
        r##"Step 4 of the pipeline: a photographic fixture is encoded lossy at the configured quality and its output stays within a size tolerance; a flat fixture stays lossless. Needs the lossy encoders."##,
    );
}

#[test]
fn req_img_2_a_batch_run_equals_its_dry_run_and_links_follow_extension_changes() {
    pending(
        "REQ-IMG-2",
        r##"Batch tools: the dry-run list equals what the batch does; a snapshot is taken first (workspace, REQ-WIN-8); links are updated when extensions or names change (vault-core rename). Needs the codecs and the session-level operation."##,
    );
}

#[test]
fn req_img_4_annotation_tools_and_free_rotation_match_golden_images() {
    pending(
        "REQ-IMG-4",
        r##"Image editor: free rotation, arrow, line, rectangle, ellipse, text, pen, highlighter, blur or pixelate and numbered markers match golden images; replace takes a snapshot. The exact pixel operations (crop, quarter turns, flips, resize) are tested in acceptance.rs."##,
    );
}

#[test]
fn req_img_5_pending() {
    pending(
        "REQ-IMG-5",
        r##"Thumbnails are cached under `.regolith/cache/`.  ACCEPTANCE: Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures."##,
    );
}
