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
fn req_img_4_annotation_tools_and_free_rotation_match_golden_images() {
    pending(
        "REQ-IMG-4",
        r##"Image editor: free rotation, arrow, line, rectangle, ellipse, text, pen, highlighter, blur or pixelate and numbered markers match golden images; replace takes a snapshot. The exact pixel operations (crop, quarter turns, flips, resize) are tested in acceptance.rs."##,
    );
}
