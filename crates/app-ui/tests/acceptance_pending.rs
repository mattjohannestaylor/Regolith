//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_win_11_pending() {
    pending(
        "REQ-WIN-11",
        r##"Every window has its own focus, IME context, accessibility tree and scale factor, and can sit on a monitor with a different scale from another window (7.7). All windows are driven by the one UI thread and one event loop `[U]`; verify in the bake-off (E18).  ACCEPTANCE: AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order."##,
    );
}
