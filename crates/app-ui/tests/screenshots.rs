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
    // One meaning for `REGOLITH_LOG_DIR` (audit F5/D356): pinned to the exact run folder by
    // `cargo xtask logged` and the verify gate (used as-is plus the subfolder); only with no
    // pin does the run name join the repo `Logs/` folder.
    if let Some(logs) = std::env::var_os("REGOLITH_LOG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(logs).join("screenshots");
    }
    let run = std::env::var("REGOLITH_RUN")
        .ok()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "unlogged".to_string());
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Logs")
        .join(run)
        .join("screenshots")
}

#[test]
fn every_test_vault_page_is_drawn_and_saved() {
    let _turn = take_turn();
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_vaults/test_vault_primary");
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
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_vaults/test_vault_primary");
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

/// Item 9: the window surfaces are drawn at both reference sizes. The XTEST suite drives the live
/// window at 1920x1080 (D368), so this headless pass is what shows Settings, the Graph, PDF, menus
/// and the rest in a 1280x720 window as well.
#[test]
fn every_surface_is_drawn_at_both_reference_sizes() {
    let _turn = take_turn();
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_vaults/test_vault_primary");
    let out = screenshot_folder();
    for (width, height) in [(1280.0_f32, 720.0_f32), (1920.0, 1080.0)] {
        let dir = out.join(format!("surfaces-{width:.0}x{height:.0}"));
        let shots = regolith_markdown_app_ui::capture_surfaces_at(&vault, &dir, width, height)
            .expect("capture every surface");
        assert_eq!(
            shots.len(),
            15,
            "expected the editor and fourteen surfaces at {width}x{height}, got {shots:?}"
        );
        for shot in &shots {
            println!(
                "{}: {} colours, mean brightness {}",
                shot.path.display(),
                shot.colours,
                shot.average_luma
            );
            assert!(
                shot.path.is_file(),
                "{} was not written",
                shot.path.display()
            );
            assert!(
                shot.colours > 1,
                "{} is one colour: the surface did not draw",
                shot.path.display()
            );
            assert!(
                shot.average_luma < 110,
                "{} is not a dark frame (mean brightness {})",
                shot.path.display(),
                shot.average_luma
            );
        }
        let name = |surface: &str| {
            let wanted = format!("surface-{surface}.dark.png");
            shots
                .iter()
                .find(|s| {
                    s.path
                        .file_name()
                        .is_some_and(|f| f.to_string_lossy() == wanted)
                })
                .unwrap_or_else(|| panic!("no capture for {surface}"))
        };
        // A surface that drew only its chrome is not enough: each of these has text or a control
        // whose absence would leave most of the frame one colour.
        for surface in [
            "editor",
            "start",
            "settings",
            "graph",
            "history",
            "trash",
            "templates",
            "properties",
            "canvas",
            "attachment",
            "backlinks",
            "pdf",
            "menu",
            "palette",
            "diagram",
        ] {
            assert!(
                name(surface).colours > 8,
                "{surface} at {width}x{height} has too few colours to have drawn its content"
            );
        }
        // The editor and the Settings page at 1920 are the two width-sensitive surfaces in the
        // review; keep a page capture at the same size beside them.
        if width > 1500.0 {
            let pages = regolith_markdown_app_ui::capture_vault_pages_at(
                &vault,
                &out.join("pages-1920x1080"),
                &[
                    "blocks/Rich blocks.md",
                    "notes/Tables.md",
                    "日本語のノート.md",
                ],
                width,
                height,
            )
            .expect("capture wide pages");
            assert_eq!(pages.len(), 3);
            for shot in &pages {
                assert!(shot.colours > 1, "{} did not draw", shot.path.display());
                assert_eq!(
                    shot.cards_ready,
                    shot.cards,
                    "{}: a block had no output",
                    shot.path.display()
                );
            }
        }
    }
}

/// D358: Tab walks every custom control on every surface in tab order, wraps around, reverses
/// with Shift-Tab, and every focused frame paints the cream focus ring. The first focused frame
/// of each surface is saved beside the regular captures for visual review.
#[test]
fn every_surface_tabs_through_its_controls_with_a_visible_focus_ring() {
    let _turn = take_turn();
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_vaults/test_vault_primary");
    let out = screenshot_folder().join("focus");
    let audits = regolith_markdown_app_ui::capture_focus_audit(&vault, &out, 1920.0, 1080.0)
        .expect("audit keyboard focus");
    assert_eq!(audits.len(), 15, "audited surfaces: {audits:?}");
    let mut total_stops = 0;
    let mut total_ring_frames = 0;
    for audit in &audits {
        println!(
            "{}: {} stops, {} ring frames, reverse {}",
            audit.surface, audit.stops, audit.ring_frames, audit.reverse_ok
        );
        assert!(
            audit.stops >= 1,
            "{} has no keyboard tab stops",
            audit.surface
        );
        assert!(
            audit.path.is_file(),
            "{}: {} was not written",
            audit.surface,
            audit.path.display()
        );
        assert_eq!(
            audit.ring_pixels.len(),
            audit.stops,
            "{}: one ring measurement per stop",
            audit.surface
        );
        assert!(
            audit.ring_frames >= 1,
            "{}: no focused control painted the focus ring: {:?}",
            audit.surface,
            audit.ring_pixels
        );
        // Modal or overlay surfaces cover some underlying controls, so their rings are not
        // all on screen; every uncovered surface must ring on every stop.
        if !matches!(audit.surface.as_str(), "settings" | "menu" | "palette") {
            assert_eq!(
                audit.ring_frames, audit.stops,
                "{}: the focus ring was missing on some stops: {:?}",
                audit.surface, audit.ring_pixels
            );
        }
        assert!(
            audit.reverse_ok,
            "{}: Shift-Tab did not return from the first stop to the last",
            audit.surface
        );
        total_stops += audit.stops;
        total_ring_frames += audit.ring_frames;
    }
    assert!(
        total_stops >= 400,
        "expected the surfaces to expose the custom controls as tab stops, found {total_stops}"
    );
    assert!(
        total_ring_frames >= 200,
        "expected the focused controls to paint the cream ring, found {total_ring_frames} frames"
    );
}

/// D358: the 1920x1080 and 1.25-scale geometry pass. Every surface and a representative set of
/// pages (including the wide table, the Rich blocks page and the CJK note) draws at both sizes
/// under 125 % UI scale without becoming an empty or light frame.
#[test]
fn surfaces_and_pages_render_at_ui_scale_125() {
    let _turn = take_turn();
    let vault = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_vaults/test_vault_primary");
    let out = screenshot_folder();
    for (width, height) in [(1280.0_f32, 720.0_f32), (1920.0, 1080.0)] {
        let dir = out.join(format!("surfaces-125-{width:.0}x{height:.0}"));
        let shots =
            regolith_markdown_app_ui::capture_surfaces_at_scale(&vault, &dir, width, height, 1.25)
                .expect("capture every surface at 125 %");
        assert_eq!(shots.len(), 15);
        for shot in &shots {
            println!(
                "{}: {} colours, mean brightness {}",
                shot.path.display(),
                shot.colours,
                shot.average_luma
            );
            assert!(shot.path.is_file(), "{} not written", shot.path.display());
            assert!(
                shot.colours > 8,
                "{} has too few colours at 125 %",
                shot.path.display()
            );
            assert!(
                shot.average_luma < 110,
                "{} is not a dark frame at 125 %",
                shot.path.display()
            );
        }
    }
    let pages = regolith_markdown_app_ui::capture_vault_pages_at_scale(
        &vault,
        &out.join("pages-1920x1080-125"),
        &[
            "Welcome.md",
            "blocks/Rich blocks.md",
            "notes/Tables.md",
            "日本語のノート.md",
        ],
        1920.0,
        1080.0,
        1.25,
    )
    .expect("capture wide pages at 125 %");
    assert_eq!(pages.len(), 4);
    for shot in &pages {
        assert!(shot.colours > 1, "{} did not draw", shot.path.display());
        assert_eq!(
            shot.cards_ready,
            shot.cards,
            "{}: a block had no output",
            shot.path.display()
        );
    }
}

/// D360: a code block with a language is drawn in the colours of the theme, and the same code without a language in
/// one colour. The two pictures differ in nothing else.
#[test]
fn a_code_block_with_a_language_is_drawn_in_colours() {
    let _turn = take_turn();
    let out = screenshot_folder();
    let code = "// a comment\nfn main() {\n    let answer = 42;\n    println!(\"hello\");\n}\n";
    let strong_colours = |name: &str, language: &str| {
        let vault = regolith_markdown_testkit::tempdir::TempDir::new(name).expect("a vault");
        let note = format!("# Code\n\n```{language}\n{code}```\n");
        std::fs::write(vault.path().join("Code.md"), note).expect("the note");
        let shots = regolith_markdown_app_ui::capture_vault_pages(vault.path(), &out.join(name))
            .expect("a picture");
        let png = std::fs::read(&shots[0].path).expect("the picture");
        let raster = regolith_markdown_media::decode_picture(&png).expect("a PNG");
        let mut count = std::collections::BTreeMap::<[u8; 3], usize>::new();
        for pixel in raster.rgba.as_chunks::<4>().0 {
            let (low, high) = pixel[..3]
                .iter()
                .fold((255, 0), |(low, high), c| (low.min(*c), high.max(*c)));
            if high - low > 50 {
                *count.entry([pixel[0], pixel[1], pixel[2]]).or_default() += 1;
            }
        }
        count.retain(|_, pixels| *pixels >= 8);
        count
    };
    let plain = strong_colours("code-plain", "");
    let mut coloured = strong_colours("code-rust", "rust");
    coloured.retain(|colour, _| !plain.contains_key(colour));
    assert!(
        coloured.len() >= 3,
        "text, number, keyword and name have colours of their own, got {coloured:?}"
    );
}
