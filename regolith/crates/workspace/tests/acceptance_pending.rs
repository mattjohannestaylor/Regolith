//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_win_10_memory_with_one_two_and_five_windows_stays_within_budget() {
    pending(
        "REQ-WIN-10",
        r##"AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within the budget in 7.5, and closing the last window returns the session's memory. A benchmark with a regression threshold (resident memory), not a unit test; the live-object counts are tested in req_win_10_five_windows_share_one_watcher_and_one_index_and_the_last_close_releases_both."##,
    );
}
