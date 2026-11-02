//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement (or a clause of one: `req_blk_3b_pending` is what is left of REQ-BLK-3 after its logic was tested in `acceptance.rs`) of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_blk_3b_pending() {
    pending(
        "REQ-BLK-3",
        r##"Blocks are drawn off the UI thread through the render service of 6.10: a request returns at once, the result arrives later, results are cached by (kind, content hash, theme, width bucket, and for queries the index version and the date), a slow block times out (default 2 s, a setting) and cancels, and a stale result stays visible with a "refreshing" mark until the new one arrives. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: the render service that runs `render_block` off the interface thread, applies the `blocks.timeout_ms` setting (default 2 s, `DEFAULT_BLOCK_TIMEOUT`), and draws the placeholder and the "refreshing" mark while a stale output is shown. The cache key, the stale rule, the width bucket and the timeout constant are tested in `acceptance.rs`."##,
    );
}

#[test]
fn req_blk_8b_pending() {
    pending(
        "REQ-BLK-8",
        r##"rg-html is sanitized against the allowlist of 6.18.4 before it is laid out. Disallowed elements, attributes, CSS properties and URL schemes are removed, never repaired into something else, and the block shows a count of what was removed. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: the badge in the block's chrome that shows `SanitizeReport::summary()`. The sanitizer and the count are tested in `acceptance.rs`."##,
    );
}

#[test]
fn req_blk_13b_pending() {
    pending(
        "REQ-BLK-13",
        r##"Every block has a text alternative for assistive technology: a title or alt key if given, otherwise a generated summary ("Chart: bar, 3 series, 12 points"). Query results are exposed as a list or a table with roles, not as a picture. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: exposing `BlockOutput::alt()` and the result roles to the platform accessibility tree, and the focus order inside a rendered block. The text alternatives are tested in `acceptance.rs`."##,
    );
}

#[test]
fn req_blk_14b_pending() {
    pending(
        "REQ-BLK-14",
        r##"Printing draws blocks at print size with the same renderers (D69). A block that fits on a page is not split; a wider one is scaled to the page width. rg-html may be a bitmap at print resolution (D57); charts, SVG and diagrams stay vector. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: the print pipeline calling `plan_print`, rasterizing `rg-html` blocks at print resolution, and writing charts and SVG as vectors into the PDF. The placement rule and the vector output are tested in `acceptance.rs`."##,
    );
}

#[test]
fn req_blk_17_pending() {
    pending(
        "REQ-BLK-17",
        r##"The editor engine adapter exposes a **fenced-block provider** hook (D68): given the kind and source, the width and the theme, it returns a view and its height, or None to leave the fence as code. Acceptance: see 6.18.11 (AC-BLK, AC-QRY)."##,
    );
}

#[test]
fn req_qry_10b_pending() {
    pending(
        "REQ-QRY-10",
        r##"Clicking a row opens its note at the right place. In tasks view the checkbox toggles the task by the verified edit of REQ-TASK-6; no other action in a block writes. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: a click on a row opens its note (and the heading or line) and the checkbox of a task row runs the verified edit in the window. The row targets and the verified edit are tested in `acceptance.rs`."##,
    );
}

#[test]
fn req_qry_14b_pending() {
    pending(
        "REQ-QRY-14",
        r##"Query results are exposed to assistive technology as a list or a table with roles, with the row and column counts announced. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: the list and table drawn with list and table roles in the window, with row and column counts announced (REQ-VIS-7 audit). The typed rows and the announcements are tested in `acceptance.rs`."##,
    );
}
