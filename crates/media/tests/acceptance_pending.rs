//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_img_4_text_annotation_matches_a_golden_image() {
    pending(
        "REQ-IMG-4",
        r##"PARTLY DONE: the golden-image clause is met for every annotation tool the editor has. `req_img_4_editor_annotations_are_pixel_stable` renders a scene with a rectangle, an ellipse, a line, a pen stroke, a highlighter, a blur, a pixelate and a numbered marker against `tests/golden/img/editor_annotations_v2.png`, and `req_img_4_free_rotation_is_pixel_stable` compares free rotation with `tests/golden/img/free_rotation_30.png`; both pass with `CI=1`, so a missing golden is not mistaken for a match. The SVGs' golden is `tests/golden/svg/shapes_160x120.png`. NOT DONE: the text annotation (it needs an outline font; the bundled editor fonts arrived, but no text annotation is drawn yet) and "replace takes a snapshot". An arrow tool is not in the `Annotation` enum; the editor's Line is the straight stroke that exists. To close this stub: draw text on an image, add its golden, and assert a Replace writes the snapshot first. (§ of `ARCHITECTURE_AND_DESIGN.md`: REQ-IMG-4, D89.)"##,
    );
}
