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
        r##"Dates and times use the local timezone. Month and weekday names follow the locale (REQ-SET-4). The template picker is a searchable list using the quick-switcher matcher (REQ-SRCH-10).  ACCEPTANCE: Golden expansion over a template fixture (every variable, format tokens, bracketed literals, unknown variables, frontmatter merge). Date edge cases: DST changes, leap day, year boundary, midnight rollover while the app stays open, formats containing slashes, characters invalid in paths. AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the untouched buffer; identical. Invoking the command twice opens the same note. Previous and next work across gaps in the dates."##,
    );
}

#[test]
fn req_vlt_3_a_crash_at_every_step_of_a_save_leaves_the_file_entirely_old_or_entirely_new() {
    pending(
        "REQ-VLT-3",
        r##"AC-VLT-2: fault injection kills the process at each step of the save protocol (create temp, write temp, flush temp, rename, flush directory). After each kill the file is entirely the old content or entirely the new content, never partial, and no temp file is mistaken for a note. Needs a FileSystem abstraction with fault injection (7.1), not in the contract yet."##,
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
        r##"Path edge cases: case-insensitive filesystems with two names differing by case; Unicode normalization (compare normalized, preserve the actual name); Windows reserved names, trailing dots and spaces, long paths; symlink loops; hidden files.  ACCEPTANCE: AC-VLT-1: hash the vault tree before and after open, index, browse and mode-switch; identical. AC-VLT-2: fault injection kills the process at each step of the save protocol; the file is always entirely old or entirely new. AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI and ends with a consistent index. AC-VLT-4: rename matrix over link styles, case-insensitive pairs and Unicode names. AC-VLT-5: CI runs the path tests on macOS and Windows."##,
    );
}
