//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement (or a clause of one: `req_blk_3b_pending` is what is left of REQ-BLK-3 after its logic was tested in `acceptance.rs`) of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_blk_13b_pending() {
    pending(
        "REQ-BLK-13",
        r##"Every block has a text alternative for assistive technology: a title or alt key if given, otherwise a generated summary ("Chart: bar, 3 series, 12 points"). Query results are exposed as a list or a table with roles, not as a picture. Acceptance: see 6.18.11 (AC-BLK, AC-QRY). Left to do here: exposing `BlockOutput::alt()` and the result roles to the platform accessibility tree, and the focus order inside a rendered block. The text alternatives are tested in `acceptance.rs`."##,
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
