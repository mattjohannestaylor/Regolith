//! REQ-QC-1 (owner QC order, 2026-11-27): the static half of the formatting-row check.
//!
//! The real-window suite (`tests/x11_capture.rs::every_formatting_button_is_reachable_by_mouse`)
//! proves at runtime that each model button's click reached the app. This test catches the cheaper
//! failure before a 17-minute window run: a button added to `FORMAT_BUTTONS` with no click in the
//! `formatting` scenario, or a lost log assertion. The inventory is derived from the sources by
//! `scripts/inventory_buttons.py`, never from a hand-written list.

use std::path::Path;
use std::process::Command;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn req_qc_1_every_formatting_button_has_a_click() {
    let root = root();
    let report = Command::new("python3")
        .arg(root.join("scripts/inventory_buttons.py"))
        .current_dir(&root)
        .output()
        .expect("run the formatting-row inventory");
    assert!(
        report.status.success(),
        "the formatting-row inventory failed: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    let text = String::from_utf8(report.stdout).expect("the inventory is UTF-8");
    let uncovered: Vec<String> = text
        .lines()
        .filter_map(|line| line.strip_prefix("UNCOVERED "))
        .map(str::to_owned)
        .collect();
    let total = text
        .lines()
        .find_map(|line| {
            line.strip_prefix("TOTAL ")
                .and_then(|n| n.parse::<usize>().ok())
        })
        .expect("the inventory prints a TOTAL");
    assert!(
        total >= 50,
        "the formatting row should have dozens of buttons"
    );
    assert!(
        uncovered.is_empty(),
        "{total} formatting buttons declared; {} have no real click or no log assertion: {uncovered:?}",
        uncovered.len()
    );
}
