//! REQ-QC-2 (owner QC order, 2026-12-03): every real-window scenario is run and asserted.
//!
//! `scripts/check_ui_coverage.py` derives the scenario lists from the harness and the Rust suite,
//! checks that they match, and requires each scenario to be referenced by an assertion outside the
//! list itself. This test makes the headless suite fail when a scenario or button is added without
//! its click or assertion, so "run once" is a structural guarantee rather than a review habit.

use std::path::Path;
use std::process::Command;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn req_qc_2_every_xtest_scenario_has_an_assertion() {
    let root = root();
    let report = Command::new("python3")
        .arg(root.join("scripts/check_ui_coverage.py"))
        .current_dir(&root)
        .output()
        .expect("run the UI coverage gate");
    assert!(
        report.status.success(),
        "the UI coverage gate failed:\n{}{}",
        String::from_utf8_lossy(&report.stdout),
        String::from_utf8_lossy(&report.stderr)
    );
    let text = String::from_utf8_lossy(&report.stdout);
    assert!(
        text.contains("UI COVERAGE OK"),
        "the coverage gate did not report success: {text}"
    );
}
