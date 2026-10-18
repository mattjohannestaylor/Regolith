//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_grph_3_layout_cost_per_step_grows_like_n_log_n_not_n_squared() {
    pending(
        "REQ-GRPH-3",
        r##"Repulsion uses a spatial approximation: the time of a step at 1,000, 10,000 and 50,000 nodes grows far slower than quadratically, and a settled graph uses no CPU. A benchmark with a regression threshold (7.5)."##,
    );
}

#[test]
fn req_grph_7_a_vault_of_ten_thousand_notes_shows_its_first_frame_within_budget() {
    pending(
        "REQ-GRPH-7",
        r##"For 10,000 notes and 50,000 links the first frame appears from a cached layout within the budget in 7.5, then refines in the background. Above a configurable node count the default view hides ghost and attachment nodes and says so. A benchmark plus a UI check."##,
    );
}
