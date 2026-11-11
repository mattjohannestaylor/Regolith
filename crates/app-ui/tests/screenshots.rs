//! Screenshots of every page of the test vault, drawn in a headless window (the `screenshots` feature).
//!
//! Run with: `cargo test -p regolith-markdown-app-ui --features screenshots --test screenshots -- --nocapture`.
//! The PNGs go to `Logs/<run>/screenshots/`, so a run's logs and pictures are kept and deleted together.
//! `REGOLITH_LOG_DIR` and `REGOLITH_RUN` change the folder; the xtask sets `REGOLITH_RUN` for its runs.
#![cfg(feature = "screenshots")]

use std::path::{Path, PathBuf};

fn screenshot_folder() -> PathBuf {
    let logs = std::env::var_os("REGOLITH_LOG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Logs"));
    let run = std::env::var("REGOLITH_RUN")
        .ok()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "unlogged".to_string());
    logs.join(run).join("screenshots")
}

#[test]
fn every_test_vault_page_is_drawn_and_saved() {
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-vault");
    let out = screenshot_folder();
    let shots = regolith_markdown_app_ui::capture_vault_pages(&vault, &out)
        .expect("capture the test vault");
    assert!(
        shots.len() >= 10,
        "expected a screenshot of each note, got {}",
        shots.len()
    );
    for shot in &shots {
        assert!(shot.path.is_file(), "{} was not written", shot.path.display());
        assert!(
            shot.colours > 1,
            "{} is one colour: the window did not draw the page",
            shot.path.display()
        );
    }
}
