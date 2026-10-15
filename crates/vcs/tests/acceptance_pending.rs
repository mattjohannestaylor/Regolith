//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_git_9_credentials_are_never_stored_or_prompted_for_by_regolith() {
    pending(
        "REQ-GIT-9",
        r##"Authentication is git's: credential helpers, the SSH agent and askpass. Regolith stores no credentials and never asks for them itself; a missing credential surfaces as git's own error in the log panel (REQ-GIT-9)."##,
    );
}
