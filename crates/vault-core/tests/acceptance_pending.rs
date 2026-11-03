//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_tpl_5_pending() {
    pending(
        "REQ-TPL-5",
        r##"STILL PENDING, one item: the date edge case of a daylight-saving change, which needs a time-zone database in the test (bundled or system). English month and weekday names follow the locale through the locale data of app-model (D58), and the rest of the acceptance (golden expansion, leap day, year boundary, midnight rollover, daily-note commands) is tested by req_tpl_* and req_daily_* in vault-core and workspace."##,
    );
}

#[test]
fn req_vlt_4_a_burst_of_ten_thousand_changes_ends_with_a_consistent_state() {
    pending(
        "REQ-VLT-4",
        r##"AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI, overflow is handled with a reconcile scan (VaultEvent::NeedsReconcile), and the vault ends with a consistent listing."##,
    );
}

#[test]
fn req_vlt_8_pending() {
    pending(
        "REQ-VLT-8",
        r##"STILL PENDING (the Windows-name, collision and symlink-loop checks are written and tested). Case-insensitive and normalizing file systems, long paths on Windows, and the full acceptance run: AC-VLT-1: hash the vault tree before and after open, index, browse and mode-switch; identical. AC-VLT-2: fault injection kills the process at each step of the save protocol; the file is always entirely old or entirely new. AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI and ends with a consistent index. AC-VLT-4: rename matrix over link styles, case-insensitive pairs and Unicode names. AC-VLT-5: CI runs the path tests on macOS and Windows."##,
    );
}
