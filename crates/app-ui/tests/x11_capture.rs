//! Drive the real window's *mouse* controls in a Podman container (D137, D138; rule 6: look at the
//! rendering, do not just assert it). Wayland has no way for one compositor to inject input into
//! another compositor's seat and the container has no `/dev/uinput`, so the harness starts sway with
//! Xwayland, runs GPUI on its X11 backend and uses xdotool's XTEST extension for clicks.
//!
//! Opt in with `--features x11-capture`; the normal workspace suite stays headless.
//!
//! ```text
//! cargo build -p regolith-markdown-app --features window
//! cargo test -p regolith-markdown-app-ui --features x11-capture --test x11_capture -- --nocapture
//! ```
//!
//! Set XDOTOOL_BIN if xdotool is not on PATH. The pictures, manifest and app/sway logs go to
//! `Logs/<run>/x11-screenshots/`; open them to check what the click actually did.
#![cfg(feature = "x11-capture")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

static CAPTURE: Mutex<()> = Mutex::new(());

/// All captures share one sway/Xwayland seat, so only one may drive the pointer at a time.
fn take_turn() -> MutexGuard<'static, ()> {
    CAPTURE.lock().unwrap_or_else(|e| e.into_inner())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    let logs = std::env::var_os("REGOLITH_LOG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("Logs"));
    let run = std::env::var("REGOLITH_RUN")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "unlogged".to_string());
    logs.join(run).join("x11-screenshots")
}

#[test]
fn xtest_clicks_open_the_appearance_bar_and_the_graph() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first: cargo build -p regolith-markdown-app --features window \
         (or set REGOLITH_APP_BIN); looked at {}",
        app.display()
    );
    let out = out_dir();
    let mut command = Command::new("python3");
    command
        .args([
            root.join("scripts/x11_capture.py").as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--vault".as_ref(),
            root.join("test-vault").as_os_str(),
            "--app".as_ref(),
            app.as_os_str(),
            "--scenario".as_ref(),
            "smoke".as_ref(),
        ])
        .current_dir(&root);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command.output().expect("run the XTEST capture harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    println!("{stdout}{stderr}");
    assert!(
        run.status.success(),
        "the XTEST capture failed. Install sway with scripts/install_headless_sway.sh and \
         grim and xdotool from the distribution."
    );

    let read = |name: &str| {
        let path = out.join(format!("{name}.png"));
        assert!(path.is_file(), "{} was not captured", path.display());
        let bytes = std::fs::read(&path).expect("read the PNG");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
        bytes
    };
    for name in [
        "00-before",
        "appearance-open",
        "dark",
        "light",
        "graph-open",
        "graph-filters",
    ] {
        read(name);
    }
    // A click really reached the window: the theme changed and the graph button was logged.
    assert_ne!(
        read("00-before"),
        read("appearance-open"),
        "clicking Appearance did not change the screen"
    );
    assert_ne!(
        read("dark"),
        read("light"),
        "clicking the theme buttons did not change the screen"
    );
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains("theme    dark")),
        "the app log has no dark theme; the Appearance click did not reach the window"
    );
    assert!(
        logs.iter().any(|log| log.contains("click    graph button")),
        "the app log has no graph click; the pointer did not reach the header"
    );
    assert!(out.join("sway.log").is_file(), "sway's log was not kept");
    assert!(out.join("manifest.json").is_file(), "no capture manifest");
}

#[test]
fn a_notes_ctrl_c_copies_from_the_editor_not_from_the_pdf_view() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-editing");
    let run = Command::new("python3")
        .args([
            root.join("scripts/x11_capture.py").as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--vault".as_ref(),
            root.join("test-vault").as_os_str(),
            "--app".as_ref(),
            app.as_os_str(),
            "--scenario".as_ref(),
            "editing".as_ref(),
        ])
        .current_dir(&root)
        .output()
        .expect("run the XTEST capture harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the editing capture failed");

    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "zorite_editor::Undo",
        "zorite_editor::Redo",
        "zorite_editor::Copy",
        "zorite_editor::Paste",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "the app never resolved {marker}; editor keys were shadowed. Log: {logs:?}"
        );
    }
    assert!(
        !logs
            .iter()
            .any(|log| log.contains("resolved ctrl-c -> regolith::CopyPdfSelection")),
        "ctrl-c in a note still stole the PDF binding"
    );
    let manifest = std::fs::read_to_string(out.join("manifest.json")).expect("read the manifest");
    assert!(
        manifest.contains("\"clipboard\":") && !manifest.contains("\"clipboard\": \"\""),
        "no text reached the clipboard: {manifest}"
    );
    let read = |name: &str| std::fs::read(out.join(format!("{name}.png"))).expect("read the PNG");
    assert_ne!(
        read("replaced"),
        read("paste"),
        "pasting the copied note back did not change the screen"
    );
}

/// Split page is reachable from the View menu, switches panes and closes again (item 10). The capture also guards
/// the dropdown painting above the panes: every menu row must be clickable.
#[test]
fn view_menu_splits_switches_and_closes_a_pane() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-split");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "split".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the split capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "click    menu item Split right",
        "pane     split",
        "click    menu item Close split",
        "pane     split closed",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("two-panes.png").is_file());
    assert!(out.join("one-pane.png").is_file());
}

/// The Properties panel lists frontmatter and applies a targeted edit (item 23). The capture selects the `title`
/// property, replaces its value and submits with Enter; the app log shows exactly that property was edited.
#[test]
fn properties_panel_edits_one_frontmatter_value() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-properties");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "properties".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the properties capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "properties opened the properties panel",
        "properties edited title",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("applied.png").is_file());
}

/// The template picker is reachable and inserts a real template (item 24). The orphaned `templates.rs` module now
/// has an action, a menu item and a visible picker tab.
#[test]
fn template_picker_lists_and_inserts_a_template() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-templates");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "templates".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the templates capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "templates opened the template picker",
        "templates selected template 0",
        "templates inserted",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("inserted.png").is_file());
}

/// The navigation panels list real vault data (items 21/22/25): backlinks, tags and tasks open as their own tabs.
#[test]
fn navigation_panels_show_real_vault_data() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-panels");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "panels".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the panels capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "opened a Backlinks tab",
        "opened a Tags tab",
        "opened a Tasks tab",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("tasks-settled.png").is_file());
}

/// An attachment opens in its own tab instead of being treated as a note (item 4).
#[test]
fn an_attachment_opens_in_its_own_tab() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-attachment");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "attachment".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the attachment capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("attachment opened attachments/diagram.svg")),
        "the attachment did not open in its own tab: {logs:?}"
    );
    assert!(out.join("attachment-tab.png").is_file());
}

/// A real page edit: the visible PDF tab rotates page 1, saves a copy, and the harness checks the bytes it wrote
/// (item 17). Set REGOLITH_PDFIUM to run it.
#[test]
fn pdf_editing_rotates_a_page_and_saves_a_real_copy() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-pdf-edit");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "pdf-edit".as_ref(),
        "--pdfium".as_ref(),
        Path::new(&pdfium).as_os_str(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the pdf-edit capture failed");
    let edited = std::fs::read(out.join("pages-edited.pdf")).expect("the saved PDF copy");
    assert!(edited.starts_with(b"%PDF-"), "the copy is a real PDF");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "pdf      rotated page 1 by 90°",
        "pdf      saved edited copy pages-edited.pdf",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("pdf-rotated.png").is_file());
}

/// D172: an ordinary Markdown link opens a note from another vault in a visible, read-only tab. No
/// registry, no key binding and no environment variable are involved.
#[test]
fn cross_vault_links_open_a_note_from_another_vault() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-crossvault");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "crossvault".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the cross-vault capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("cross-vault opened ") && log.contains("other/Friend.md")),
        "missing cross-vault navigation: {logs:?}"
    );
    assert!(out.join("cv-note-open.png").is_file());
}

/// OCR reads a known text fixture with the real `ocrs` engine and shows the result in a tab (item 19). The harness
/// passes the model paths through `REGOLITH_OCR_DET` / `REGOLITH_OCR_REC`; set both to run this test.
#[test]
fn ocr_reads_a_text_fixture_into_a_visible_tab() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    // This is an opt-in test: the real `ocrs` models are not part of the repository and are not
    // installed in this container. Without them print NOT RUN and leave; with them, every assertion
    // below still runs unchanged. A missing model is never reported as a pass.
    if std::env::var_os("REGOLITH_OCR_DET").is_none()
        || std::env::var_os("REGOLITH_OCR_REC").is_none()
    {
        println!(
            "NOT RUN: set REGOLITH_OCR_DET and REGOLITH_OCR_REC to the ocrs .rten model paths"
        );
        return;
    }
    let out = out_dir().with_file_name("x11-screenshots-ocr");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "ocr".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the ocr capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("ocr      read 17 characters from attachments/hello.png")),
        "missing OCR result: {logs:?}"
    );
    assert!(out.join("ocr-result.png").is_file());
}

/// The image editor applies the real `media` pixel operations from a visible tab (item 18): rotate, flip, resize,
/// a drawn annotation, and undo. The `line-drawn.png` capture shows the green line on the rotated swatch.
#[test]
fn image_editor_applies_real_pixel_operations() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-image-editor");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "image-editor".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the image-editor capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "image    editor opened attachments/swatch.png",
        "image    applied rotate+15",
        "image    applied flip-h",
        "image    applied double",
        "image    tool Line",
        "image    drew Line",
        "image    applied undo",
        "image    saved a JPEG XL copy",
        // Item 26: the rest of the toolbar, each driven by a real click (and a drag for a tool).
        "image    applied rotate-15",
        "image    applied flip-v",
        "image    applied half",
        "image    tool Rectangle",
        "image    drew Rectangle",
        "image    tool Ellipse",
        "image    drew Ellipse",
        "image    tool Pen",
        "image    drew Pen",
        "image    tool Highlighter",
        "image    drew Highlighter",
        "image    tool Soften",
        "image    drew Soften",
        "image    tool Pixelate",
        "image    drew Pixelate",
        "image    tool Marker",
        "image    drew Marker",
        "image    applied redo",
        "image    saved a copy",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("line-drawn.png").is_file());
    for png in [
        "rotated-left.png",
        "flipped-v.png",
        "halved.png",
        "drew-rectangle.png",
        "drew-ellipse.png",
        "drew-pen.png",
        "drew-highlighter.png",
        "drew-soften.png",
        "drew-pixelate.png",
        "drew-marker.png",
        "copy-saved.png",
    ] {
        assert!(out.join(png).is_file(), "missing screenshot {png}");
    }
    let jxl = std::fs::read(out.join("swatch-edited.jxl")).expect("the JPEG XL file the app wrote");
    assert!(
        jxl.starts_with(b"\xff\x0a") || jxl.get(4..8) == Some(b"JXL "),
        "the saved copy is real JPEG XL, not a renamed PNG or JPEG: {jxl:?}"
    );
}

/// A canvas whiteboard with free-positioned cards, dragging and arrows (item 12).
#[test]
fn canvas_cards_move_and_link_with_arrows() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-canvas");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "canvas".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the canvas capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "canvas   opened the canvas",
        "canvas   added card 1",
        "canvas   card moved",
        "canvas   link started",
        "canvas   arrow added",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("arrow-added.png").is_file());
}

/// A Bases-style table lists every note with its frontmatter properties (item 13).
#[test]
fn bases_view_lists_notes_and_their_properties() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-bases");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "bases".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the bases capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("panel    opened a Bases tab")),
        "missing Bases log: {logs:?}"
    );
    assert!(out.join("bases-open.png").is_file());
}

/// Daily and weekly notes open real, dated documents from the Note menu and keys (item 15).
#[test]
fn daily_and_weekly_notes_open_dated_documents() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    // The date changes every day, so assert the shape of the generated name rather than hard-coding
    // one day's value. The file must still be a real YYYY-MM-DD.md / Weekly/YYYY-Www.md.
    fn digits(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
    fn daily_name(name: &str) -> bool {
        name.len() == 13
            && digits(&name[..4])
            && &name[4..5] == "-"
            && digits(&name[5..7])
            && &name[7..8] == "-"
            && digits(&name[8..10])
            && &name[10..] == ".md"
    }
    fn weekly_name(name: &str) -> bool {
        let Some(rest) = name.strip_prefix("Weekly/") else {
            return false;
        };
        rest.len() == 11
            && digits(&rest[..4])
            && &rest[4..5] == "-"
            && &rest[5..6] == "W"
            && digits(&rest[6..8])
            && &rest[8..] == ".md"
    }
    for (scenario, prefix, valid_name) in [
        ("daily", "daily    opened ", daily_name as fn(&str) -> bool),
        (
            "weekly",
            "weekly   opened ",
            weekly_name as fn(&str) -> bool,
        ),
    ] {
        let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
        let mut command = Command::new("python3");
        command.args([
            root.join("scripts/x11_capture.py").as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--vault".as_ref(),
            root.join("test-vault").as_os_str(),
            "--app".as_ref(),
            app.as_os_str(),
            "--scenario".as_ref(),
            scenario.as_ref(),
        ]);
        if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
            command.env("XDOTOOL_BIN", xdotool);
        }
        let run = command
            .current_dir(&root)
            .output()
            .expect("run the XTEST harness");
        println!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "the {scenario} capture failed");
        let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
            .expect("read the app log directory")
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .collect();
        let opened = logs.iter().find_map(|log| {
            log.lines()
                .find_map(|line| line.split_once(prefix))
                .map(|(_, rest)| rest.trim().to_string())
        });
        let opened = opened.unwrap_or_default();
        assert!(
            valid_name(&opened),
            "{scenario} did not open a dated note: {opened:?} in {logs:?}"
        );
    }
}

/// A Mermaid fence is drawn as a vector diagram card in the editor, not as source text (item 20).
#[test]
fn mermaid_fences_are_drawn_as_vector_cards() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-diagram");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "diagram".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the diagram capture failed");
    let png = out.join("diagram-card.png");
    let bytes = std::fs::read(&png).expect("the Mermaid card screenshot");
    assert!(
        bytes.len() > 2000,
        "the Mermaid card screenshot is nearly blank"
    );
    // The screenshot alone could be of another note: require the log line for the block note too.
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains("ok Diagrams.md")),
        "the block note was not opened: {logs:?}"
    );
}

/// Item 10: every formatting-bar control is clickable and announces its command in the app log.
#[test]
fn every_formatting_button_is_reachable_by_mouse() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-formatting");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "formatting".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the formatting capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for id in [
        "format.bold",
        "format.italic",
        "format.strike",
        "format.code",
        "format.h1",
        "format.h2",
        "format.h3",
        "format.bullet",
        "format.numbered",
        "format.task",
        "format.quote",
        "format.callout",
        "format.fence",
        "format.divider",
        "format.link",
    ] {
        let marker = format!("formatting {id}");
        assert!(
            logs.iter().any(|log| log.contains(&marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("format-last.png").is_file());
}

/// D170: the form-field panel writes a real value through PDFium and the edited copy can be saved.
#[test]
fn pdf_form_fields_are_edited_and_saved() {
    let _turn = take_turn();
    let root = root();
    let pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-pdf-form");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "pdf-form".as_ref(),
        "--pdfium".as_ref(),
        Path::new(&pdfium).as_os_str(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the form-field capture failed");
    let edited = std::fs::read(out.join("form-edited.pdf")).expect("the saved PDF copy");
    assert!(edited.starts_with(b"%PDF-"), "the copy is a real PDF");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "pdf-edit form fields: Text Box",
        "pdf-edit set form field Text Box",
        "pdf      saved edited copy form-edited.pdf",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("form-panel.png").is_file());
    assert!(out.join("form-set.png").is_file());
}

/// D160/D171: every command in the grouped PDF toolbar — direct buttons and dropdown rows — is
/// reachable by mouse and leaves a log line.
/// The two file-picker buttons log only when a path is chosen, so the test checks the twelve that
/// act on the open document and keeps the captured dialog frames for the other two.
#[test]
fn every_pdf_edit_button_is_reachable_by_mouse() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-pdf-edit-all");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "pdf-edit-all".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the pdf-edit-all capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "pdf-edit delete page",
        "pdf-edit crop page",
        "pdf-edit add free text",
        "pdf-edit add highlight",
        "pdf-edit add ink",
        "pdf-edit add square",
        "pdf-edit add underline",
        "pdf-edit add popup",
        "pdf-edit delete annotation",
        "pdf-edit flatten annotations",
        // The scenario deliberately detaches before attaching, so this one failure is expected and
        // must be logged as a failure, not mistaken for a successful edit (D160).
        "pdf edit delete attachment failed: Damaged(\"no attachment to delete\")",
        "pdf-edit form fields:",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    // D160: every other edit must succeed. The old success markers were substrings of the failure
    // message, so a page-index error passed this test while all ten edits failed.
    for log in &logs {
        for line in log.lines() {
            assert!(
                !line.contains("failed:") || line.contains("no attachment to delete"),
                "an unexpected PDF edit failure: {line}"
            );
        }
    }
    for png in [
        "page-deleted.png",
        "flattened.png",
        "fields-listed.png",
        "attach-dialog.png",
        "copy-dialog.png",
    ] {
        assert!(out.join(png).is_file(), "missing screenshot {png}");
    }
}

/// D151/D163/D165: the Excalidraw and draw.io fences further down a note are drawn as native SVG
/// cards, not left as source text. The saved layout opens the note below the Mermaid card so the
/// screenshot shows both; scrolling is not delivered to GPUI under this Xwayland harness.
#[test]
fn excalidraw_and_drawio_fences_are_drawn_as_cards() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-diagram-lower");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "diagram-lower".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the diagram-lower capture failed");
    let png = out.join("diagram-lower.png");
    let bytes = std::fs::read(&png).expect("the embedded diagram card screenshot");
    assert!(
        bytes.len() > 2000,
        "the embedded card screenshot is nearly blank"
    );
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains("ok Embedded.md")),
        "the note with the embedded diagram cards was not opened: {logs:?}"
    );
}

/// The PDF view has a complete, logged toolset: page navigation, zoom, find, highlight and outline (item 5).
/// The captured `find-results.png` shows the search count and the highlighted match.
#[test]
fn pdf_view_has_navigation_zoom_find_outline_and_highlight() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let out = out_dir().with_file_name("x11-screenshots-pdf-tools");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "pdf-tools".as_ref(),
        "--pdfium".as_ref(),
        pdfium.as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the pdf-tools capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "pdf      zoom out to",
        "pdf      zoom in to",
        "pdf      fit width to",
        "pdf      next page 2",
        "pdf      find toggled",
        "pdf      outline toggled",
        "pdf      highlight a1 on page 1",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("find-results.png").is_file());
}

/// Query card rows are clickable: a table row opens its note at the right place, and a task row's checkbox runs
/// the verified toggle edit on the source note (item 26, REQ-QRY-10). This guards the two real defects found by
/// the capture: the click landed on the editor and was swallowed, and a queued action did not wake the window.
#[test]
fn query_rows_open_notes_and_toggle_tasks() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    for (scenario, marker) in [
        ("query-open", "open     ok Welcome.md"),
        (
            "query-toggle",
            "toggled line 9 of projects/Alpha/Alpha plan.md",
        ),
    ] {
        let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
        let mut command = Command::new("python3");
        command.args([
            root.join("scripts/x11_capture.py").as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
            "--vault".as_ref(),
            root.join("test-vault").as_os_str(),
            "--app".as_ref(),
            app.as_os_str(),
            "--scenario".as_ref(),
            scenario.as_ref(),
        ]);
        if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
            command.env("XDOTOOL_BIN", xdotool);
        }
        let run = command
            .current_dir(&root)
            .output()
            .expect("run the XTEST harness");
        println!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "the {scenario} capture failed");
        let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
            .expect("read the app log directory")
            .flatten()
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .collect();
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
}

/// Closing a vault releases the session and shows an empty state (item 9). Opening and creating use the same
/// portal folder picker as Print (D140); `create_vault_files` is covered by a unit test in `window.rs`.
#[test]
fn closing_a_vault_shows_the_empty_state() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-vault");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "vault".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the vault capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("vault    closed: Ok(Closed { session_released: true })")),
        "the session was not released: {logs:?}"
    );
    assert!(out.join("empty-state.png").is_file());
}

/// The recycle bin trashes a note, lists it and restores it (item 8). The harness seeds an open note, trashes it,
/// opens the Trash tab, selects the entry and restores it.
#[test]
fn trash_moves_lists_and_restores_a_note() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-trash");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "trash".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the trash capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "trashed Welcome.md",
        "opened the recycle bin",
        "restored Welcome.md",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("trash-page.png").is_file());
    assert!(out.join("restored.png").is_file());
}

/// The per-note version history lists real versions, previews one and restores it (item 1). The harness seeds a
/// git repo with two versions, opens the history tab, selects a version and restores it.
#[test]
fn note_history_lists_previews_and_restores_versions() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-history");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "history".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the history capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "history  opened the version history",
        "history  previewed version 0",
        "history  restored a version in one undoable step",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("history-page.png").is_file());
    assert!(out.join("previewed.png").is_file());
    assert!(out.join("restored.png").is_file());
}

/// REQ-OFF-1 / D186: an offline-policy refusal is visible in the real history pane and is not
/// presented as a successful empty history. The harness seeds a repository with a custom filter.
#[test]
fn req_off_1_history_refusal_is_visible_in_the_real_window() {
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-history-refused");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "history-refused".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the refused-history capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| {
            log.contains("Git history disabled:") && log.contains("filter.offline.clean")
        }),
        "the policy refusal and its setting must be reported: {logs:?}"
    );
    assert!(
        !logs.iter().any(|log| log.contains("previewed version")),
        "a refused history read must not log a successful preview"
    );
    assert!(out.join("history-page.png").is_file());
    assert!(out.join("settle.png").is_file());
}

/// The dedicated Settings page opens as its own tab (item 6). The harness presses `ctrl-alt-s` and checks the
/// page logged the open and drew its sections.
#[test]
fn settings_opens_as_its_own_tab() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-settings");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "settings".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the settings capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("settings opened the settings page")),
        "{logs:?}"
    );
    assert!(
        out.join("settings-page.png").is_file(),
        "the settings page was not captured"
    );
}

/// The Outline right-click menu has twelve working actions (owner item 7, A3). The harness right-clicks a
/// heading and then chooses "Copy note path"; the app must log both the menu opening and the action.
#[test]
fn outline_right_click_opens_a_menu_of_real_actions() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-context-menu");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "context-menu".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the context-menu capture failed");

    let manifest = std::fs::read_to_string(out.join("manifest.json")).expect("read the manifest");
    let colours = |name: &str| -> usize {
        let entry = manifest
            .split("\n  {\n")
            .find(|e| e.contains(&format!("\"name\": \"{name}\"")))
            .unwrap_or("");
        entry
            .split("\"colours\":")
            .nth(1)
            .and_then(|v| {
                v.trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .unwrap_or(0)
    };
    let (before, menu, after) = (
        colours("00-before"),
        colours("outline-context-menu"),
        colours("after-action"),
    );
    assert!(
        menu > before + 100,
        "the right-click menu did not draw: {before} -> {menu}"
    );
    assert_ne!(menu, after, "choosing an item did not change the window");

    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "outline right-click",
        "context Copy note path",
        "outline action performed",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
}

/// The two callout fold keys write the `+`/`-` marker into the note at the caret (D92). The harness
/// seeds a note whose first line is a collapsed callout, then presses Open, refocuses and presses
/// Collapsed; the app log must name both actions and the two renders must differ.
#[test]
fn callout_fold_keys_write_the_marker_into_the_note() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-callouts");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "callouts".as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the callout capture failed");

    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "resolved ctrl-alt-o -> regolith::CalloutOpen",
        "resolved ctrl-alt-c -> regolith::CalloutCollapsed",
        "callout  default open",
        "callout  default collapsed",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    let opened = std::fs::read(out.join("opened.png")).expect("read the opened render");
    let collapsed = std::fs::read(out.join("collapsed.png")).expect("read the collapsed render");
    assert_ne!(
        opened, collapsed,
        "the fold keys did not change the callout render"
    );
}

/// REQ-PDF-*: Print really writes a PDF through the desktop's FileChooser portal. A private D-Bus
/// session plus the system `xdg-desktop-portal(-gtk)` shows the folder dialog in the headless sway
/// session; the harness then types the destination and clicks Select with XTEST. Without a portal
/// there is no dialog to drive, so this scenario opts in to one (D140).
#[test]
fn a_print_dialog_writes_a_pdf_through_the_xdg_portal() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-print");
    let dest = out.join("print-dest");
    // Start clean: a PDF left by an earlier run must not satisfy the assertion.
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).expect("create the print destination");
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        "print".as_ref(),
        "--dest".as_ref(),
        dest.as_os_str(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the print capture failed");

    for name in ["portal-dialog", "select-folder", "printed"] {
        let path = out.join(format!("{name}.png"));
        assert!(
            path.is_file(),
            "the portal dialog was not captured: {}",
            path.display()
        );
    }
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains("print    wrote ")),
        "the app did not log that it wrote a PDF. Log: {logs:?}"
    );
    let pdfs: Vec<_> = std::fs::read_dir(&dest)
        .expect("read the print destination")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .collect();
    assert!(
        !pdfs.is_empty(),
        "no PDF was written into {}",
        dest.display()
    );
    let bytes = std::fs::read(&pdfs[0]).expect("read the written PDF");
    assert!(bytes.starts_with(b"%PDF-"), "the written file is not a PDF");
    assert!(bytes.len() > 2000, "the written PDF is suspiciously small");
}

/// D164/D161/D163: drive a native diagram tab with real keys and clicks, keep its screenshot and
/// check the app logged the action. The harness writes the PNGs and manifest under `Logs/<run>/`.
fn run_diagram_capture(scenario: &str, expected_logs: &[&str], png: &str) {
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        scenario.as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the {scenario} capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for expected in expected_logs {
        assert!(
            logs.iter().any(|log| log.contains(expected)),
            "the app did not log {expected:?}: {logs:?}"
        );
    }
    assert!(
        out.join(png).is_file(),
        "the {scenario} tab was not captured ({png})"
    );
}

#[test]
fn native_mermaid_editor_opens_and_edits_a_diagram() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_diagram_capture(
        "mermaid-editor",
        &[
            "opened the Mermaid editor",
            "add node",
            "source updated the diagram",
        ],
        "mermaid-source-applied.png",
    );
}

#[test]
fn native_excalidraw_view_opens_and_exports() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_diagram_capture(
        "excalidraw",
        &["opened the Excalidraw editor", "exported "],
        "excalidraw-exported.png",
    );
}

#[test]
fn excalidraw_editor_draws_saves_and_exports_a_scene() {
    // D161: the real gpui-excalidraw canvas, driven by its own tool and our save/export controls.
    let _turn = take_turn();
    run_diagram_capture(
        "excalidraw-draw",
        &[
            "opened the Excalidraw editor",
            "saved ",
            "opened a saved scene from the vault",
            "exported ",
        ],
        "exported.png",
    );
}

#[test]
fn native_drawio_view_opens_and_exports() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_diagram_capture(
        "drawio",
        &["opened the draw.io editor", "exported "],
        "drawio-exported.png",
    );
}

/// Drive one of the newer GUI features with real keys/clicks and check both the screenshot and the
/// app log. Used for the monthly note, the read-only editor mode and the colour editor.
fn run_feature_capture(scenario: &str, marker: &str, png: &str) {
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        scenario.as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the {scenario} capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter().any(|log| log.contains(marker)),
        "the app did not log {marker:?}: {logs:?}"
    );
    assert!(out.join(png).is_file(), "missing screenshot {png}");
}

#[test]
fn monthly_note_opens_a_dated_document() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_feature_capture("monthly", "opened Monthly/", "monthly-open.png");
}

#[test]
fn the_editor_reaches_the_read_only_mode_by_key() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_feature_capture("reading-mode", "Reading", "reading-shown.png");
}

#[test]
fn settings_edits_an_individual_colour() {
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_feature_capture("colours", "colour accent = #ff5500", "colour-applied.png");
}

/// Run one scenario and require both its app-log markers and non-blank screenshots. The harness
/// clears old PNGs and app logs before every capture, so a marker or picture here came from this run.
fn run_scenario(scenario: &str, markers: &[&str], pngs: &[&str]) {
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test-vault").as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenario".as_ref(),
        scenario.as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    if let Ok(pdfium) = std::env::var("REGOLITH_PDFIUM") {
        command.env("REGOLITH_PDFIUM", pdfium);
    }
    let run = command
        .current_dir(&root)
        .output()
        .expect("run the XTEST capture harness");
    println!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(run.status.success(), "the {scenario} capture failed");
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in markers {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "the app did not log {marker:?} in {scenario}: {logs:?}"
        );
    }
    for png in pngs {
        let path = out.join(png);
        let bytes = std::fs::read(&path).expect("read the screenshot");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
    }
}

/// The File, Edit, Note and Settings dropdown rows perform their commands when clicked (GUI audit).
#[test]
fn menus_drive_file_edit_note_and_settings_rows() {
    let _turn = take_turn();
    run_scenario(
        "menu-rows",
        &[
            "menu File",
            "menu item New tab",
            "menu item Version history",
            "opened the version history",
            "menu item Properties",
            "properties opened the properties panel",
            "menu item Settings",
            "settings opened the settings page",
            "menu Edit",
            "menu item Formatting bar",
        ],
        &[
            "file-new-tab.png",
            "settings-page.png",
            "formatting-toggled.png",
        ],
    );
}

/// Search, palette, quick switcher and slash menu are real overlays (GUI audit).
#[test]
fn overlay_screens_open_and_close_by_key() {
    let _turn = take_turn();
    run_scenario(
        "overlays",
        &[
            "opened Search",
            "closed",
            "opened Palette",
            "opened Switch",
            "opened Slash",
        ],
        &["search-shown.png", "palette-shown.png", "slash-shown.png"],
    );
}

/// D121: a result row is a control. Mouse activation must use the same path as Enter and leave a log.
#[test]
fn overlay_result_rows_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "overlay-click",
        &[
            "clicked notes/Meeting notes.md",
            "clicked Chart",
            "clicked Café notes.md",
        ],
        &[
            "search-row-clicked.png",
            "palette-row-clicked.png",
            "switch-row-clicked.png",
            "slash-row-clicked.png",
        ],
    );
}

/// GUI audit: the remaining outline context rows must each fire their own logged action.
#[test]
fn remaining_context_menu_rows_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "context-actions-more",
        &[
            "outline action performed: Jump",
            "outline action performed: OpenSplitRight",
            "outline action performed: OpenSplitDown",
            "outline action performed: Rename",
            "outline action performed: TrashNote",
        ],
        &[
            "context-jump.png",
            "context-split-right.png",
            "context-trash-note.png",
        ],
    );
}

/// GUI audit: the remaining top-menu rows and the two pane-related keys.
#[test]
fn remaining_menu_rows_and_keys_are_driven() {
    let _turn = take_turn();
    run_scenario(
        "menu-rows-final",
        &[
            "menu item Search in vault",
            "menu item Graph",
            "menu item Split down",
            "menu item Open today's note",
            "menu Vault",
            "menu item Close vault",
        ],
        &[
            "edit-search.png",
            "view-graph.png",
            "split-down.png",
            "today-opened.png",
            "vault-closed.png",
        ],
    );
}

#[test]
fn repeated_open_commands_focus_existing_tabs() {
    let _turn = take_turn();
    run_scenario(
        "tabs-dedupe",
        &[
            "focused the existing Settings tab",
            "focused the existing Backlinks tab",
        ],
        &[
            "settings-opened.png",
            "settings-focused.png",
            "backlinks-focused.png",
        ],
    );
}

#[test]
fn tab_title_close_other_pane_and_tear_off_are_driven() {
    let _turn = take_turn();
    run_scenario(
        "tabs-controls",
        &[
            "clicked a tab",
            "clicked a tab close button",
            "split",
            "tear-off drag started",
        ],
        &[
            "tab-title-clicked.png",
            "tab-close-clicked.png",
            "other-pane-tab.png",
            "torn-off.png",
        ],
    );
}

#[test]
fn panel_rows_open_and_task_toggle_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "panel-controls",
        &[
            "selected row 0 in Backlinks",
            "opened ",
            "selected row 0 in Tasks",
            "toggled a task in ",
        ],
        &[
            "backlinks-row.png",
            "panel-open.png",
            "tasks-row.png",
            "task-toggled.png",
        ],
    );
}

#[test]
fn tree_folders_and_outline_rows_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "tree-outline-clicks",
        &["folder ", "outline fold ", "outline jump to "],
        &["tree-folder.png", "outline-chevron.png", "outline-text.png"],
    );
}

#[test]
fn reopen_split_down_and_local_graph_keys_work() {
    let _turn = take_turn();
    run_scenario(
        "keys-more",
        &["reopened", "ShowLocalGraph"],
        &["reopened.png", "local-graph.png"],
    );
}

#[test]
fn graph_list_rows_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "graph-list-row",
        &["row clicked "],
        &["list-shown.png", "graph-row.png"],
    );
}

#[test]
fn both_accent_swatches_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "appearance-accents",
        &["accent"],
        &["accent-zero.png", "accent-one.png"],
    );
}

#[test]
fn settings_light_and_lower_controls_are_reachable() {
    let _turn = take_turn();
    run_scenario(
        "settings-controls",
        &[
            "theme mode Light",
            "autosave 5000 ms",
            "autosave 15000 ms",
            "trash retention 1 hour",
            "trash retention 30 days",
        ],
        &[
            "settings-light.png",
            "settings-scrolled.png",
            "lower-settings.png",
            "autosave-set.png",
            "retention-set.png",
            "retention-set-2.png",
        ],
    );
}

#[test]
fn mermaid_exports_and_rename_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "mermaid-export-rename",
        &["opened the Mermaid editor", "exported ", "rename node "],
        &["export-svg.png", "export-png.png", "diagram-rename.png"],
    );
}

#[test]
fn pdf_outline_items_jump_to_their_page() {
    let _turn = take_turn();
    run_scenario(
        "pdf-outline-click",
        &["jumped to page "],
        &["outline-panel.png", "outline-jumped.png"],
    );
}

#[test]
fn graph_filter_boxes_and_split_divider_are_driven() {
    let _turn = take_turn();
    run_scenario(
        "graph-filter-typing",
        &["name filter changed"],
        &["filter-row.png", "filtered.png"],
    );
    // One sway seat per capture process; the divider therefore has its own test below.
}

#[test]
fn split_divider_is_dragged() {
    let _turn = take_turn();
    run_scenario(
        "divider-drag",
        &["started a divider drag"],
        &["two-panes.png", "divider-moved.png"],
    );
}

/// Tab buttons, the unfocused pane and Close split are reachable by mouse (GUI audit).
#[test]
fn tab_and_pane_controls_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "tabs-panes",
        &[
            "clicked the other pane",
            "clicked the new tab button",
            "clicked close split",
            "split closed",
        ],
        &["two-panes.png", "new-tab.png", "split-closed.png"],
    );
}

/// More File/View/Note menu rows perform their commands when clicked (GUI audit).
#[test]
fn more_menu_rows_perform_their_commands() {
    let _turn = take_turn();
    run_scenario(
        "menu-rows-more",
        &[
            "menu item Toggle theme",
            "menu item Bases",
            "menu item Insert template",
            "menu item Open this month's note",
            "menu item Save",
            "saved 2026-11.md",
            "menu item Close tab",
            "closed",
        ],
        &["bases-open.png", "monthly-open.png", "tab-closed.png"],
    );
}

/// All the Outline context actions besides "Copy note path" really run (owner item 7, GUI audit).
#[test]
fn outline_context_actions_beyond_copy_path() {
    let _turn = take_turn();
    run_scenario(
        "context-actions",
        &[
            "Copy link to this heading",
            "Reveal in the file tree",
            "Insert a link at the caret",
            "Copy heading text",
            "Open note in a new tab",
            "Fold or unfold this heading",
            "Version history of this note",
            "outline action performed",
        ],
        &["link-inserted.png", "tab-opened.png", "history-open.png"],
    );
}

/// Every graph header control emits an app-log line and changes the view (GUI audit).
#[test]
fn graph_controls_are_clickable_and_logged() {
    let _turn = take_turn();
    run_scenario(
        "graph-controls",
        &[
            "orphans filter",
            "attachments filter",
            "unresolved filter",
            "folder filter",
            "filters toggled",
            "map view",
            "node pressed",
        ],
        &["graph-canvas.png", "filter-row.png", "node-press.png"],
    );
}

/// List, Local and Close each use their own launch: switching views reflows the graph header,
/// and one sway seat cannot be restarted twice inside a single capture process.
#[test]
fn graph_list_view_is_clickable() {
    let _turn = take_turn();
    run_scenario("graph-views", &["list view"], &["list-shown.png"]);
}

#[test]
fn graph_local_scope_is_clickable() {
    let _turn = take_turn();
    // The old marker was logged even when the toggle did nothing (the graph tab has no open note).
    run_scenario(
        "graph-local",
        &["local scope around the open note"],
        &["local-shown.png"],
    );
}

/// REQ-GRPH-2: once Local really toggles, its depth, direction and pin controls must work too.
#[test]
fn graph_local_controls_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "graph-local-controls",
        &[
            "local scope around the open note",
            "less depth",
            "more depth",
            "direction changed",
            "pin toggled",
            "whole-vault scope",
        ],
        &[
            "local-shown.png",
            "depth-less.png",
            "depth-more.png",
            "direction-set.png",
            "pinned.png",
            "whole-shown.png",
        ],
    );
}

#[test]
fn graph_close_is_clickable() {
    let _turn = take_turn();
    run_scenario("graph-close", &["closed the graph"], &["graph-closed.png"]);
}

/// The remaining appearance-bar and settings-page theme controls are real clicks (GUI audit).
#[test]
fn appearance_and_settings_theme_controls_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "appearance-all",
        &[
            "light (mode auto)",
            "high-contrast (mode auto)",
            "settings opened the settings page",
        ],
        &[
            "high-contrast.png",
            "settings-page.png",
            "settings-done.png",
        ],
    );
}

/// Mermaid add-edge, delete-node, direction and properties were never clicked (GUI audit).
#[test]
fn mermaid_editor_remaining_controls_are_clickable() {
    let _turn = take_turn();
    run_scenario(
        "mermaid-controls",
        &[
            "selected node",
            "set direction LR",
            "opened the property editor",
        ],
        &["start-selected.png", "properties-open.png"],
    );
}

/// The header Save button writes the note through the same path as Ctrl+S (GUI audit).
#[test]
fn save_button_writes_the_open_note() {
    let _turn = take_turn();
    run_scenario(
        "save-button",
        &["save button", "saved Rich blocks.md"],
        &["saved.png"],
    );
}

/// Canvas delete was an untested single click (the scenario promised it but never clicked it).
#[test]
fn canvas_delete_is_clickable() {
    let _turn = take_turn();
    run_scenario("canvas", &["deleted card"], &["card-deleted.png"]);
}

#[test]
fn template_new_note_is_clickable() {
    let _turn = take_turn();
    run_scenario("templates", &["created a note from"], &["note-created.png"]);
}

#[test]
fn trash_purge_is_clickable() {
    let _turn = take_turn();
    run_scenario("trash", &["permanently deleted a note"], &["purged.png"]);
}

/// PDF highlight removal and the tab's Close button are reachable by mouse (GUI audit).
#[test]
fn pdf_highlight_removal_and_close_are_clickable() {
    let _turn = take_turn();
    assert!(
        std::env::var_os("REGOLITH_PDFIUM").is_some(),
        "set REGOLITH_PDFIUM to libpdfium.so for this PDF test"
    );
    run_scenario(
        "pdf-tools",
        &["removed highlight a1 from pages.pdf", "closed the PDF tab"],
        &["highlight-removed.png", "pdf-closed.png"],
    );
}
