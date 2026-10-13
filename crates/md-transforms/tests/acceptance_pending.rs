//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_lnk_4_pending() {
    pending(
        "REQ-LNK-4",
        r##"New-link format is configurable: wikilink or markdown link; shortest, relative or absolute path.  ACCEPTANCE: Golden tests of resolution over a fixture vault including ambiguity, aliases, Unicode, and nested headings; property tests that rename-with-update leaves every previously-resolving link resolving to the same target."##,
    );
}

#[test]
fn req_tbl_2_enter_moves_down_and_shift_enter_scaffolds_the_delimiter_row() {
    pending(
        "REQ-TBL-2",
        r##"Enter moves down a row; Shift-Enter on a typed header row scaffolds the delimiter and a body row. Needs the smart-typing input API of 5.9."##,
    );
}

#[test]
fn req_tbl_3_pending() {
    pending(
        "REQ-TBL-3",
        r##"Typing a new header cell grows the delimiter row and all body rows in place. Backspace on a fresh empty row removes it.  ACCEPTANCE: Table operations are pure functions with table-driven tests and property tests (operations preserve the cell grid; format is idempotent). Paste conversion uses clipboard payloads captured from real Excel, Sheets, Numbers and LibreOffice and stored as fixtures."##,
    );
}

#[test]
fn req_tbl_3_typing_a_header_cell_grows_the_delimiter_and_body_rows() {
    pending(
        "REQ-TBL-3",
        r##"Typing a new header cell grows the delimiter row and all body rows in place. Backspace on a fresh empty row removes it. Needs the smart-typing input API of 5.9, not in the md-transforms contract yet."##,
    );
}

#[test]
fn req_tbl_8_pending() {
    pending(
        "REQ-TBL-8",
        r##"Formulas `[D10]`. Default: out. If in: results are written as plain cell text and the formula lives in a trailing HTML comment, so notes degrade gracefully.  ACCEPTANCE: Table operations are pure functions with table-driven tests and property tests (operations preserve the cell grid; format is idempotent). Paste conversion uses clipboard payloads captured from real Excel, Sheets, Numbers and LibreOffice and stored as fixtures."##,
    );
}

#[test]
fn req_xls_3_pending() {
    pending(
        "REQ-XLS-3",
        r##"The plain-paste shortcut always bypasses conversion.  ACCEPTANCE: Table operations are pure functions with table-driven tests and property tests (operations preserve the cell grid; format is idempotent). Paste conversion uses clipboard payloads captured from real Excel, Sheets, Numbers and LibreOffice and stored as fixtures."##,
    );
}

#[test]
fn req_xls_3_the_plain_paste_shortcut_always_bypasses_conversion() {
    pending(
        "REQ-XLS-3",
        r##"The plain-paste shortcut always bypasses conversion. The check is on the paste path in the editor, where convert_paste must not be called."##,
    );
}
