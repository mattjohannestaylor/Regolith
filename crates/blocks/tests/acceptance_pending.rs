//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement (or a clause of one: `req_blk_3b_pending` is what is left of REQ-BLK-3 after its logic was tested in `acceptance.rs`) of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.

// REQ-QRY-10's remaining clause (a click on a row opens its note; a task checkbox runs the verified edit in the
// window) is now covered by the permanent XTEST `query_rows_open_notes_and_toggle_tasks` in
// `crates/app-ui/tests/x11_capture.rs`. Its typed row targets and verified edit remain tested in `acceptance.rs`.
//
// REQ-QRY-14's remaining clause (list/table roles in the window, with row and column counts announced) is now
// covered by `req_qry_14_query_cards_have_list_table_and_count_roles_with_labels` in
// `crates/app-ui/tests/acceptance.rs`. The typed rows and the count strings remain tested in `acceptance.rs` here.
