//! Screenshots of every page of the test vault, drawn in a headless window (the `screenshots` feature).
//!
//! Run with: `cargo test -p regolith-markdown-app-ui --features screenshots --test screenshots -- --nocapture`.
//! The PNGs go to `Logs/<run>/screenshots/`, so a run's logs and pictures are kept and deleted together.
//! `REGOLITH_LOG_DIR` and `REGOLITH_RUN` change the folder; the xtask sets `REGOLITH_RUN` for its runs.
#![cfg(feature = "screenshots")]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// A capture owns the scratch folder and the headless window of its process, so the tests take turns.
static CAPTURE: Mutex<()> = Mutex::new(());

fn take_turn() -> MutexGuard<'static, ()> {
    CAPTURE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
    let _turn = take_turn();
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
        assert!(
            shot.path.is_file(),
            "{} was not written",
            shot.path.display()
        );
        assert!(
            shot.colours > 1,
            "{} is one colour: the window did not draw the page",
            shot.path.display()
        );
    }

    // The pictures are only worth looking at when the blocks in them were drawn: a page whose blocks never arrived
    // still makes a plausible PNG, because the editor shows the code of a block until its drawing is in. The capture
    // lets the blocks finish before the last frame; this says what a right run holds (REQ-BLK-17, REQ-QRY-10,
    // REQ-TOC-1). It is one test, not several: a capture owns the scratch folder and the headless window of its process.
    for shot in &shots {
        println!(
            "{}: {} colours, {} of {} blocks drawn {:?}",
            shot.path.display(),
            shot.colours,
            shot.cards_ready,
            shot.cards,
            shot.card_list
        );
        assert_eq!(
            shot.cards_ready,
            shot.cards,
            "{}: a block had no output when the picture was taken",
            shot.path.display()
        );
    }
    let cards_of = |name: &str| {
        shots
            .iter()
            .find(|s| s.path.file_name().is_some_and(|f| f == name))
            .map(|s| s.cards)
    };
    assert!(
        cards_of("blocks__Queries.md.dark.png") >= Some(3),
        "the Queries page holds three query blocks"
    );
    assert!(
        cards_of("blocks__Rich blocks.md.dark.png") >= Some(3),
        "the Rich blocks page holds a chart, an html block and an svg block"
    );
    assert!(
        cards_of("blocks__Diagrams.md.dark.png") >= Some(1),
        "the Diagrams page holds a Mermaid fence drawn as a vector card"
    );
    assert!(
        cards_of("blocks__Embedded.md.dark.png") >= Some(2),
        "the Embedded page holds an Excalidraw and a draw.io card (D151, D163, D165)"
    );
    assert!(
        cards_of("Welcome.md.dark.png") >= Some(1),
        "the Welcome page holds a [TOC]"
    );
    for shot in &shots {
        assert!(
            shot.average_luma < 110,
            "{} is not a dark frame (mean brightness {}); D213 makes every capture dark",
            shot.path.display(),
            shot.average_luma
        );
    }

    // The counts are of the last frame, so a page does not carry the blocks of the one before it.
    for shot in &shots {
        let name = shot.path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let has_blocks = [
            "blocks__Queries.md.dark.png",
            "blocks__Rich blocks.md.dark.png",
            "blocks__Diagrams.md.dark.png",
            "blocks__Embedded.md.dark.png",
            "notes__Code and math.md.dark.png",
            "Welcome.md.dark.png",
        ]
        .contains(&name);
        assert!(
            has_blocks || shot.cards == 0,
            "{name} holds no blocks, but the last frame asked for {:?}",
            shot.card_list
        );
    }
}

/// Blocks follow the window's theme (D111). D213 makes every window dark, so this checks that the
/// block pages are dark and every block drew. It stays a test of its own so a second headless window
/// in the process cannot take the full-vault capture down with it.
#[test]
fn the_block_pages_are_drawn_in_a_dark_window() {
    let _turn = take_turn();
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-vault");
    let out = screenshot_folder();
    let pages = ["Welcome.md", "blocks/Queries.md", "blocks/Rich blocks.md"];
    let shots = regolith_markdown_app_ui::capture_vault_pages_with(&vault, &out, &pages)
        .expect("capture the dark pages");
    assert_eq!(shots.len(), pages.len());
    for shot in &shots {
        println!(
            "{}: {} colours, mean brightness {}, {} of {} blocks drawn {:?}",
            shot.path.display(),
            shot.colours,
            shot.average_luma,
            shot.cards_ready,
            shot.cards,
            shot.card_list
        );
        assert!(shot.colours > 1, "{} is one colour", shot.path.display());
        assert!(
            shot.average_luma < 110,
            "{} is not a dark frame (mean brightness {})",
            shot.path.display(),
            shot.average_luma
        );
        assert!(shot.cards >= 1, "{} holds blocks", shot.path.display());
        assert_eq!(
            shot.cards_ready,
            shot.cards,
            "{}: a block had no output when the picture was taken",
            shot.path.display()
        );
    }
}
