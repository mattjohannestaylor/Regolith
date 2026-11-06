//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;


#[test]
fn req_vlt_8_pending() {
    pending(
        "REQ-VLT-8",
        r##"STILL PENDING (the Windows-name, collision and symlink-loop checks are written and tested). Left to do: the case-insensitive and normalizing file system runs on real macOS and Windows, long paths on Windows, and AC-VLT-5 (CI on macOS and Windows). AC-VLT-1 (req_vlt_2), AC-VLT-2 (req_vlt_3), AC-VLT-3 (req_vlt_4) and AC-VLT-4 (req_vlt_7) are tested in acceptance.rs. Acceptance text for reference: AC-VLT-1: hash the vault tree before and after open, index, browse and mode-switch; identical. AC-VLT-2: fault injection kills the process at each step of the save protocol; the file is always entirely old or entirely new. AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI and ends with a consistent index. AC-VLT-4: rename matrix over link styles, case-insensitive pairs and Unicode names. AC-VLT-5: CI runs the path tests on macOS and Windows."##,
    );
}
