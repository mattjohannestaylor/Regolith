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

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};

use regolith_markdown_testkit::tempdir::tree_digest;

static CAPTURE: Mutex<()> = Mutex::new(());

/// The scenarios the assertions below read. The harness runs all of them in one process and one
/// sway session, so this opt-in suite does not start a fresh compositor for every test (D183 fix).
const SCENARIOS: &[&str] = &[
    "appearance-all",
    "attachment",
    "attachment-edit",
    "autocomplete",
    "callouts",
    "canvas",
    "canvas-create",
    "canvas-edges",
    "canvas-embed",
    "canvas-face",
    "canvas-fitted",
    "canvas-file",
    "canvas-groups",
    "canvas-group-bg",
    "canvas-link",
    "canvas-colours",
    "canvas-export",
    "canvas-locate",
    "canvas-toolbar",
    "canvas-viewport",
    "canvas-wheel",
    "conflict",
    "context-actions",
    "context-actions-more",
    "context-menu",
    "context-print",
    "crossvault",
    "diagram",
    "diagram-lower",
    "divider-drag",
    "editing",
    "formatting",
    "frontmatter-index",
    "graph-close",
    "graph-controls",
    "graph-filter-typing",
    "graph-list-row",
    "graph-local",
    "graph-local-controls",
    "graph-menu",
    "graph-views",
    "history",
    "history-ask",
    "history-ask-decline",
    "history-refused",
    "image-editor",
    "images",
    "keys-more",
    "loose-file",
    "loose-file-picker",
    "menu-rows",
    "folder-new-menu",
    "new-files",
    "save-as",
    "menu-rows-final",
    "menu-rows-more",
    "menu-edit-rest",
    "insert-menu",
    "insert-files",
    "settings-menu",
    "text-weight",
    "vault-switcher",
    "vault-safety",
    "view-function-menus",
    "menu-note-rest",
    "menu-views-rest",
    "menu-file-edit",
    "menu-hover",
    "mermaid-controls",
    "mermaid-export-rename",
    "mermaid-file",
    "mermaid-socket",
    "monthly",
    "note-find",
    "ocr",
    "overlay-click",
    "outline-levels",
    "note-clicks",
    "formula",
    "spelling",
    "folders",
    "folding",
    "caret-follow",
    "keys-after-palette",
    "overlays",
    "panel-controls",
    "panels",
    "panes-resize",
    "picker-choose",
    "picker-empty",
    "picker-portal",
    "picker-recent",
    "paste-files",
    "pdf-edit",
    "pdf-edit-all",
    "pdf-form",
    "pdf-outline-click",
    "pdf-tools",
    "print",
    "print-pdf",
    "properties",
    "properties-card",
    "reading-mode",
    "reference-main",
    "reference-picker",
    "reference-search",
    "reference-settings",
    "reference-sidebar",
    "reference-toolbar",
    "save-button",
    "search-vault-text",
    "settings",
    "settings-controls",
    "settings-font",
    "settings-scale-text",
    "settings-scale-ui",
    "settings-vault",
    "sidebar",
    "split",
    "tabs-controls",
    "tabs-dedupe",
    "tabs-panes",
    "tab-close-last",
    "templates",
    "theme-portal",
    "toolbar-overflow",
    "trash",
    "tree-menu",
    "tree-outline-clicks",
    "vault",
    "vault-portal",
    "vault-recent-menu",
    "vault-switch",
    "file-arg",
    "fixture-vault",
    "daily",
    "drawio",
    "drawio-edit",
    "drawio-inspector",
    "base-edit",
    "base-toolbar",
    "base-create",
    "calendar-todo",
    "excalidraw",
    "excalidraw-draw",
    "mermaid-editor",
    "query-open",
    "query-toggle",
    "weekly",
];

static BATCH: OnceLock<Result<(), String>> = OnceLock::new();

/// The fixture vault's digest taken before the batch starts (D266): the `fixture-vault` scenario is
/// handed the repository's own vault, and this is what the test compares the tree against afterwards.
static FIXTURE_BEFORE: OnceLock<u64> = OnceLock::new();

/// The two OCR model files: the `REGOLITH_OCR_*` paths, or the folder
/// `scripts/fetch_ocr_models.py` installs them into when those variables are unset. The app looks in
/// both places; the XTEST harness clears `XDG_STATE_HOME` for its scratch vault, so it passes the
/// paths explicitly instead.
fn ocr_models() -> Option<(PathBuf, PathBuf)> {
    if let (Some(det), Some(rec)) = (
        std::env::var_os("REGOLITH_OCR_DET"),
        std::env::var_os("REGOLITH_OCR_REC"),
    ) {
        return Some((PathBuf::from(det), PathBuf::from(rec)));
    }
    let state = match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?)
            .join(".local")
            .join("state"),
    };
    let models = state.join("regolith").join("Models");
    let det = models.join("text-detection.onnx");
    let rec = models.join("text-recognition.onnx");
    (det.is_file() && rec.is_file()).then_some((det, rec))
}

/// How many parallel shards the batch uses (D221). Each shard runs its own sway, Xwayland and app
/// on llvmpipe, so they compete for cores; a third of the machine, capped at six, measured best on
/// the reference 12-thread machine. `REGOLITH_X11_SHARDS` overrides it (1 restores the serial run).
fn shard_count() -> usize {
    match std::env::var("REGOLITH_X11_SHARDS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
    {
        Some(count) => count.max(1),
        None => (std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            / 3)
        .clamp(1, 6),
    }
}

/// One shard's harness process, wired the same way for every shard.
fn batch_command(
    root: &Path,
    app: &Path,
    out: &Path,
    scenarios: &str,
    shards: usize,
    shard: usize,
) -> Command {
    let mut command = Command::new("python3");
    command.args([
        root.join("scripts/x11_capture.py").as_os_str(),
        "--all".as_ref(),
        "--out".as_ref(),
        out.as_os_str(),
        "--vault".as_ref(),
        root.join("test_vaults")
            .join("test_vault_primary")
            .as_os_str(),
        "--app".as_ref(),
        app.as_os_str(),
        "--scenarios".as_ref(),
        scenarios.as_ref(),
        "--pace".as_ref(),
        "0.25".as_ref(),
        "--shards".as_ref(),
        shards.to_string().as_ref(),
        "--shard".as_ref(),
        shard.to_string().as_ref(),
    ]);
    if let Some(xdotool) = std::env::var_os("XDOTOOL_BIN") {
        command.env("XDOTOOL_BIN", xdotool);
    }
    if let Some((det, rec)) = ocr_models() {
        command.env("REGOLITH_OCR_DET", det);
        command.env("REGOLITH_OCR_REC", rec);
    }
    if let Ok(pdfium) = std::env::var("REGOLITH_PDFIUM") {
        command.env("REGOLITH_PDFIUM", pdfium);
    }
    command.current_dir(root);
    command
}

/// Run every scenario once, on the first call, as `shards` parallel processes each owning its own
/// sway/Xwayland seat and a disjoint slice of the scenarios (D221). Each `#[test]` still checks its
/// own screenshots and app-log markers; they share this one batch instead of spawning 58 processes.
fn ensure_batch() {
    // A scenario that failed fails its own tests and `every_scenario_of_the_batch_finished`; the
    // others are still judged on what they did (D360).
    if let Err(reason) = batch() {
        println!("{reason}");
    }
}

fn batch() -> &'static Result<(), String> {
    BATCH
        .get_or_init(|| {
            let root = root();
            let app = std::env::var_os("REGOLITH_APP_BIN")
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join("target/debug/regolith"));
            assert!(
                app.is_file(),
                "build the window binary first: cargo build -p regolith-markdown-app --features window"
            );
            let out = out_dir();
            let _ = FIXTURE_BEFORE.set(
                tree_digest(&root.join("test_vaults").join("test_vault_primary")).expect("digest the repository's test vault"),
            );
            // A named subset lets a failed scenario be re-run alone without weakening any
            // assertion; the full suite still uses every scenario when this is unset.
            let mut scenarios: Vec<String> = std::env::var("REGOLITH_X11_SCENARIOS")
                .unwrap_or_else(|_| SCENARIOS.join(","))
                .split(',')
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect();
            // The OCR models are 12 MB of data not in the repository. Without them the OCR test
            // below reports NOT RUN, so running the `ocr` scenario in the shared batch would make
            // every XTEST test fail on its missing log marker (D358). Skip it and say so.
            if ocr_models().is_none() {
                let before = scenarios.len();
                scenarios.retain(|name| name != "ocr");
                if scenarios.len() != before {
                    println!(
                        "XTEST batch: skipping `ocr` (the models are not installed; run `python3 scripts/fetch_ocr_models.py`)"
                    );
                }
            }
            let scenarios = scenarios.join(",");
            let shards = shard_count();
            println!("XTEST batch: {shards} parallel shard(s)");
            let mut children = Vec::new();
            for shard in 0..shards {
                let mut command = batch_command(&root, &app, &out, &scenarios, shards, shard);
                command.stdout(Stdio::piped()).stderr(Stdio::piped());
                let mut child = command
                    .spawn()
                    .unwrap_or_else(|error| panic!("start shard {shard} of the XTEST harness: {error}"));
                let label = format!("[shard {}/{}]", shard + 1, shards);
                // Stream rather than collect: a shard that stalls shows its last scenario instead
                // of leaving the gate silent for as long as the caller waits (D221).
                for stream in [
                    child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
                    child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
                ]
                .into_iter()
                .flatten()
                {
                    let label = label.clone();
                    std::thread::spawn(move || {
                        for line in BufReader::new(stream).lines().map_while(Result::ok) {
                            println!("{label} {line}");
                        }
                    });
                }
                children.push((shard, child));
            }
            let mut failures = Vec::new();
            for (shard, mut child) in children {
                let status = child
                    .wait()
                    .unwrap_or_else(|error| panic!("wait for shard {shard} of the XTEST harness: {error}"));
                if !status.success() {
                    failures.push(format!("shard {shard} failed: {status}"));
                }
            }
            if failures.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "the XTEST batch harness failed: {}",
                    failures.join("; ")
                ))
            }
        })
}

/// The harness leaves a `FAILED` file with the reason in the folder of a scenario that failed.
fn assert_scenario_finished(folder: &Path) {
    if let Ok(reason) = std::fs::read_to_string(folder.join("FAILED")) {
        panic!("{}: {reason}", folder.display());
    }
}

/// Every scenario of the shared batch ran to its end.
#[test]
fn every_scenario_of_the_batch_finished() {
    let _turn = take_turn();
    if let Err(reason) = batch() {
        panic!("{reason}");
    }
}

/// All captures share one sway/Xwayland seat, so only one may drive the pointer at a time.
fn take_turn() -> MutexGuard<'static, ()> {
    CAPTURE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether this process is responsible for `scenario`. A Release artifact-test shard sets
/// `REGOLITH_X11_SCENARIOS` to its disjoint scenario slice; the normal full run leaves it unset
/// and every test runs. Each shard still runs the same assertions for its own scenarios.
fn scenario_in_shard(scenario: &str) -> bool {
    match std::env::var("REGOLITH_X11_SCENARIOS") {
        Ok(list) if !list.trim().is_empty() => list.split(',').any(|name| name.trim() == scenario),
        _ => true,
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    // One meaning for `REGOLITH_LOG_DIR` (audit F5/D356): both `cargo xtask logged` and the
    // verify gate pin it to the exact run folder, so it is used as-is plus the subfolder.
    // Only with no such pin does the run name join the repo `Logs/` folder.
    if let Some(logs) = std::env::var_os("REGOLITH_LOG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(logs).join("x11-screenshots");
    }
    let run = std::env::var("REGOLITH_RUN")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "unlogged".to_string());
    root().join("Logs").join(run).join("x11-screenshots")
}

#[test]
fn xtest_clicks_open_the_appearance_bar_and_the_graph() {
    if !scenario_in_shard("appearance-all") {
        return;
    }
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
    ensure_batch();

    let read = |scenario: &str, name: &str| {
        let path = out
            .with_file_name(format!("x11-screenshots-{scenario}"))
            .join(format!("{name}.png"));
        assert!(path.is_file(), "{} was not captured", path.display());
        let bytes = std::fs::read(&path).expect("read the PNG");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
        bytes
    };
    for name in [
        "00-before",
        "appearance-open",
        "appearance-settings",
        "settings-open",
        "settings-reset-done",
    ] {
        read("appearance-all", name);
    }
    for name in ["00-before", "graph-open"] {
        read("graph-views", name);
    }
    // A click really reached the window: the appearance summary changed the screen, its Settings
    // shortcut opened the page, and the graph button was logged.
    assert_ne!(
        read("appearance-all", "00-before"),
        read("appearance-all", "appearance-open"),
        "clicking Appearance did not change the screen"
    );
    assert_ne!(
        read("appearance-all", "appearance-open"),
        read("appearance-all", "appearance-settings"),
        "the appearance bar's Settings shortcut did not change the screen"
    );
    assert_ne!(
        read("graph-views", "00-before"),
        read("graph-views", "graph-open"),
        "clicking Graph did not change the screen"
    );
    let appearance_logs = scenario_logs("appearance-all");
    assert!(
        appearance_logs.contains("click    appearance button"),
        "the app log has no appearance click; the pointer did not reach the header"
    );
    // D257: the Appearance click now comes from Settings > Appearance... in the top row.
    assert!(
        appearance_logs.contains("menu item menu.settings_appearance"),
        "Settings > Appearance... was not clicked"
    );
    assert!(
        appearance_logs.contains("opened the settings page"),
        "the appearance bar's Settings shortcut did not reach the app"
    );
    // The harness seeds the legacy `appearance.theme = "light"` setting. D213 keeps that file
    // readable but starts dark anyway; the startup line must name what was actually applied.
    assert!(
        appearance_logs.contains("theme dark") && !appearance_logs.contains("theme light"),
        "a legacy light setting was not ignored: the app did not start in the dark theme"
    );
    let graph_logs = scenario_logs("graph-views");
    assert!(
        graph_logs.contains("click    graph button"),
        "the app log has no graph click; the pointer did not reach the header"
    );
    assert!(out.join("sway.log").is_file(), "sway's log was not kept");
    for scenario in ["appearance-all", "graph-views"] {
        let manifest = out
            .with_file_name(format!("x11-screenshots-{scenario}"))
            .join("manifest.json");
        assert!(manifest.is_file(), "no capture manifest for {scenario}");
    }
}

#[test]
fn a_notes_ctrl_c_copies_from_the_editor_not_from_the_pdf_view() {
    if !scenario_in_shard("editing") {
        return;
    }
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
    ensure_batch();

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
    // D261: the status bar names the note's save state, and typing made it unsaved before it was saved again.
    for marker in ["status   unsaved", "status   saved"] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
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
    if !scenario_in_shard("split") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "click    menu item menu.split_right",
        "pane     split",
        "click    menu item menu.close_split",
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

/// D277: each side pane collapses to a rail with its own button, comes back at its stored width, and drags its inner
/// edge to a new width. The markers prove each press reached its handler and the commit recorded the width.
#[test]
fn side_panes_resize_collapse_and_keep_their_widths() {
    if !scenario_in_shard("panes-resize") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "panes-resize",
        &[
            "started a files pane drag",
            "files pane 340 px",
            "collapse files",
            "expand files",
            "started an outline pane drag",
            "outline pane 340 px",
            "collapse outline",
            "expand outline",
        ],
        &[
            "files-collapsed-shot.png",
            "files-expanded-shot.png",
            "files-dragged-shot.png",
            "sidebar-collapsed-shot.png",
            "sidebar-expanded-shot.png",
            "sidebar-dragged-shot.png",
        ],
    );
}

/// The Properties tab of the sidebar lists frontmatter and applies a targeted edit (item 23, D260). The capture
/// double-clicks the `title` value, replaces it and submits with Enter; the app log shows exactly that property was
/// edited.
#[test]
fn properties_panel_edits_one_frontmatter_value() {
    if !scenario_in_shard("properties") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "sidebar  tab properties",
        "sidebar  editing property title",
        "property edited title",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("applied.png").is_file());
    // D292 (F2): the edit reached disk. The harness copies the saved file out of its
    // (deleted) scratch vault; pin its new content against the pristine fixture here.
    let saved = std::fs::read_to_string(out.join("saved-Welcome.md"))
        .expect("the harness must copy out the saved Welcome.md (D292)");
    let pristine = std::fs::read_to_string(root.join("test_vaults/test_vault_primary/Welcome.md"))
        .expect("read the fixture");
    assert_ne!(saved, pristine, "the property edit was never saved to disk");
    assert!(
        saved.contains("title: Renamed"),
        "saved Welcome.md must carry the edited title: {saved:?}"
    );
}

/// The template picker is reachable and inserts a real template (item 24). The orphaned `templates.rs` module now
/// has an action, a menu item and a visible picker tab.
#[test]
fn template_picker_lists_and_inserts_a_template() {
    if !scenario_in_shard("templates") {
        return;
    }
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
    ensure_batch();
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

/// The navigation panels list real vault data (items 21/22/25): backlinks and tags in the sidebar (D260), tasks in
/// a tab of its own.
#[test]
fn navigation_panels_show_real_vault_data() {
    if !scenario_in_shard("panels") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "sidebar  tab backlinks",
        "sidebar  tab tags",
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
    if !scenario_in_shard("attachment") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("click    file attachments/diagram.svg")),
        "the sidebar row did not log its click: {logs:?}"
    );
    assert!(
        logs.iter()
            .any(|log| log.contains("attachment opened attachments/diagram.svg")),
        "the attachment did not open in its own tab: {logs:?}"
    );
    // D260 (SURF-13): both ways out to the system were clicked (the harness keeps them to a log line).
    for marker in [
        "attachment open with attachments/diagram.svg",
        "attachment reveal attachments/diagram.svg",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("attachment-tab.png").is_file());
}

/// A real page edit: the visible PDF tab rotates page 1, saves a copy, and the harness checks the bytes it wrote
/// (item 17). Set REGOLITH_PDFIUM to run it.
#[test]
fn pdf_editing_rotates_a_page_and_saves_a_real_copy() {
    if !scenario_in_shard("pdf-edit") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let _pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-pdf-edit");
    ensure_batch();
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
    if !scenario_in_shard("crossvault") {
        return;
    }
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
    ensure_batch();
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

/// D279 / REQ-WIN-12: "Open With" passes two Markdown files outside every vault in one launch. The
/// running window opens one editable tab per file, focuses the first, saves an edit in place and
/// never creates a `.regolith` folder or a second vault session.
#[test]
fn loose_files_open_in_tabs_and_save_in_place() {
    if !scenario_in_shard("loose-file") {
        return;
    }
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
    ensure_batch();
    let logs = scenario_logs("loose-file");
    assert_eq!(
        logs.matches("loose    opened ").count(),
        2,
        "one tab per file: {logs:?}"
    );
    assert!(
        logs.contains("loose    opened ") && logs.contains("second.md"),
        "the second file was opened: {logs:?}"
    );
    assert!(
        logs.contains("loose saved one-off.md"),
        "the edited loose file was saved: {logs:?}"
    );
    assert_eq!(
        logs.matches("vault    opened,").count(),
        1,
        "a loose launch must not open a second vault session: {logs:?}"
    );
    let out = out_dir().with_file_name("x11-screenshots-loose-file");
    for png in ["loose-shown.png", "done.png"] {
        let path = out.join(png);
        let bytes = std::fs::read(&path).expect("read the screenshot");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
    }
    let saved = std::fs::read_to_string(out.join("saved-loose.md")).expect("the saved loose file");
    assert!(saved.contains("EDITED"), "the edit was written: {saved:?}");
}

/// D279 / FILE-2: a loose file on a window with no vault shows as a tab over the picker. The
/// window must not force a vault choice before the file can be read or edited.
#[test]
fn loose_files_open_over_the_picker_without_a_vault() {
    if !scenario_in_shard("loose-file-picker") {
        return;
    }
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    ensure_batch();
    let logs = scenario_logs("loose-file-picker");
    assert!(
        logs.contains("vault picker shown"),
        "the window must start on the picker: {logs:?}"
    );
    assert_eq!(
        logs.matches("vault    opened,").count(),
        0,
        "no vault may open for a loose launch: {logs:?}"
    );
    let opened = logs.matches("loose    opened ").count();
    assert_eq!(opened, 1, "one loose tab, no more: {logs:?}");
    assert!(
        logs.contains("loose    opened ") && logs.contains("one-off.md"),
        "the loose file was opened: {logs:?}"
    );
    let out = out_dir().with_file_name("x11-screenshots-loose-file-picker");
    for png in ["picker-launch.png", "loose-shown.png", "done.png"] {
        let path = out.join(png);
        let bytes = std::fs::read(&path).expect("read the screenshot");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
    }
}

/// OCR reads a known text fixture with the real `ocrs` engine and shows the result in a tab (item 19). The harness
/// passes the model paths through `REGOLITH_OCR_DET` / `REGOLITH_OCR_REC`; set both to run this test.
#[test]
fn ocr_reads_a_text_fixture_into_a_visible_tab() {
    if !scenario_in_shard("ocr") {
        return;
    }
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
    // This is an opt-in test only in the sense that the real `ocrs` models are 12 MB of CC-BY-SA data
    // and are not in the repository. `scripts/fetch_ocr_models.py` installs them; with them present
    // every assertion below runs, and without them the test says NOT RUN instead of passing.
    if ocr_models().is_none() {
        println!(
            "NOT RUN: install the ocrs models with `python3 scripts/fetch_ocr_models.py`, or set \
             REGOLITH_OCR_DET and REGOLITH_OCR_REC to their paths"
        );
        return;
    }
    let out = out_dir().with_file_name("x11-screenshots-ocr");
    ensure_batch();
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

/// Slice 8 (D353): a note's `![](src)` pictures draw in the editor — the seeded
/// Images.md holds one standalone line and one mid-text image naming
/// attachments/hello.png, and the app logs the decode once it lands. The
/// `done.png` capture is the rendered note with both pictures drawn.
#[test]
fn note_images_draw_in_the_editor() {
    if !scenario_in_shard("images") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_scenario(
        "images",
        &["image    ready attachments/hello.png"],
        &["done.png"],
    );
}

/// The image editor applies the real `media` pixel operations from a visible tab (item 18): rotate, flip, resize,
/// a drawn annotation, and undo. The `line-drawn.png` capture shows the green line on the rotated swatch.
#[test]
fn image_editor_applies_real_pixel_operations() {
    if !scenario_in_shard("image-editor") {
        return;
    }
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
    ensure_batch();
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
        // D231: the text annotation, by mouse: choose the tool, place, select, drag, restyle and
        // replace the original (which snapshots first; the workspace test proves the snapshot).
        "image    tool Text",
        "image    placed text",
        "image    selected text",
        "image    moved text",
        "image    text size 28",
        "image    text size 24",
        "image    text colour white",
        "image    text colour yellow",
        "trash    kept the old picture as attachments/swatch before edit.png",
        "image    replaced attachments/swatch.png",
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
        "text-placed.png",
        "text-moved.png",
        "text-resized.png",
        "text-white.png",
        "text-yellow.png",
        "replaced.png",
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
    if !scenario_in_shard("canvas") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        // C4: the command asks for a name first and creates the file; the board then opens.
        "canvas   created Canvas.canvas",
        "canvas   opened the board Canvas.canvas",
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
    // C2 (D288): `Ctrl+Z` on the canvas tab undoes the delete and `Ctrl+Shift+Z` redoes it; the
    // markers prove the key reached the board, and a second undo steps back through the earlier
    // additions, which a note editor's history could not do.
    let text: String = logs.concat();
    for marker in ["canvas   undo", "canvas   redo"] {
        assert!(text.contains(marker), "missing {marker}: {text:?}");
    }
}

/// The frontmatter index lists every note with its frontmatter properties (item 13).
#[test]
fn frontmatter_index_view_lists_notes_and_their_properties() {
    if !scenario_in_shard("frontmatter-index") {
        return;
    }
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
    let out = out_dir().with_file_name("x11-screenshots-frontmatter-index");
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    assert!(
        logs.iter()
            .any(|log| log.contains("panel    opened a FrontmatterIndex tab")),
        "missing frontmatter index log: {logs:?}"
    );
    // D260 (SURF-4): the table sorts by its Note header, and a second click reverses it.
    for marker in [
        "frontmatter sorted by note ascending",
        "frontmatter sorted by note descending",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("frontmatter-index-open.png").is_file());
}

/// Daily and weekly notes open real, dated documents from the Note menu and keys (item 15).
#[test]
fn daily_and_weekly_notes_open_dated_documents() {
    if !scenario_in_shard("daily") {
        return;
    }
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
    // D241: the capture runs on a pinned clock (`scripts/x11_capture.py` sets REGOLITH_FAKE_UNIX
    // to 2026-12-04 12:00 UTC), so the generated names are asserted exactly. A shape check let a
    // whole day's date pass without the note being the one the menu names.
    for (scenario, prefix, expected) in [
        ("daily", "daily    opened ", "2026-12-04.md"),
        ("weekly", "weekly   opened ", "Weekly/2026-W49.md"),
    ] {
        let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
        ensure_batch();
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
        assert_eq!(
            opened, expected,
            "{scenario} opened the wrong dated note: {opened:?} in {logs:?}"
        );
    }
}

/// A Mermaid fence is drawn as a vector diagram card in the editor, not as source text (item 20).
#[test]
fn mermaid_fences_are_drawn_as_vector_cards() {
    if !scenario_in_shard("diagram") {
        return;
    }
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
    ensure_batch();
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
    if !scenario_in_shard("formatting") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-formatting");
    ensure_batch();
    // The Insert group's six buttons have a scenario of their own.
    let logs = [scenario_logs("formatting"), scenario_logs("insert-files")];
    // D192: every button in the model must have been reached by a real click. Reading the model
    // here keeps the assertion in step with the row instead of a stale hard-coded list.
    let buttons = regolith_markdown_app_ui::format_buttons();
    assert_eq!(buttons.len(), 62, "every button of the bar");
    for b in buttons {
        let marker = format!("formatting {}", b.id);
        assert!(
            logs.iter().any(|log| log.contains(&marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("format-last.png").is_file());
    // D292 (F1): button/date/block edits reached disk, not just the log. The harness copies
    // the saved file out of its (deleted) scratch vault; it must differ from the pristine
    // fixture and carry what the clicks inserted: the rg-chart/rg-query fences (block
    // inserts) and an ISO date (the format.date click; observed 2026-12-10 — the fake
    // clock does not pin this button, so match the shape, not a literal day).
    let saved = std::fs::read_to_string(out.join("saved-Tables.md"))
        .expect("the harness must copy out the saved Tables.md (D292)");
    let pristine =
        std::fs::read_to_string(root.join("test_vaults/test_vault_primary/notes/Tables.md"))
            .expect("read the fixture");
    assert_ne!(saved, pristine, "no formatting edit was ever saved to disk");
    let has_iso_date = saved.as_bytes().windows(10).any(|w| {
        w[4] == b'-'
            && w[7] == b'-'
            && w.iter()
                .enumerate()
                .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    });
    assert!(
        saved.contains("```rg-chart") && saved.contains("```rg-query") && has_iso_date,
        "saved Tables.md must carry the inserted blocks and date: {saved:?}"
    );
    // D267: Paragraph and H1-H6 are direct buttons again (the loop above clicks each); the Table
    // group appears only with the caret in a table.
    for marker in [
        "formatting format.paragraph",
        "formatting format.h1",
        "formatting format.h6",
        "toolbar table group ready",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
}

/// D256 / TB-4: with the caret in a table at 1280 px the blocks group moves into the `»` menu,
/// and a row there runs its command like the bar's button.
#[test]
fn the_toolbar_overflow_menu_holds_the_groups_that_do_not_fit() {
    if !scenario_in_shard("toolbar-overflow") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "toolbar-overflow",
        &[
            "toolbar table group ready",
            "toolbar overflow blocks",
            "toolbar overflow menu toggled",
            "formatting format.date",
        ],
        &["overflow-menu.png", "overflow-done.png"],
    );
}

/// D170: the form-field panel writes a real value through PDFium and the edited copy can be saved.
#[test]
fn pdf_form_fields_are_edited_and_saved() {
    if !scenario_in_shard("pdf-form") {
        return;
    }
    let _turn = take_turn();
    let root = root();
    let _pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-pdf-form");
    ensure_batch();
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
    if !scenario_in_shard("pdf-edit-all") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-pdf-edit-all");
    ensure_batch();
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
        // D358: Attach and Copy pages each log that their file chooser was requested.
        "pdf-edit attach dialog opened",
        "pdf-edit copy page dialog opened",
        // The grouped toolbar's chevrons (D171) are controls of their own.
        "pdf toolbar Page",
        "pdf toolbar Markup",
        "pdf toolbar Objects",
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
    if !scenario_in_shard("diagram-lower") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name("x11-screenshots-diagram-lower");
    ensure_batch();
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
    if !scenario_in_shard("pdf-tools") {
        return;
    }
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
    let _pdfium = std::env::var("REGOLITH_PDFIUM").expect("set REGOLITH_PDFIUM to libpdfium.so");
    let out = out_dir().with_file_name("x11-screenshots-pdf-tools");
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "pdf      zoom out to",
        "pdf      zoom in to",
        "pdf      fit width to",
        "pdf      fit page to",
        "pdf      jumped to page 2",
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
    if !scenario_in_shard("query-open") {
        return;
    }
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
        ensure_batch();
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

/// Closing a vault releases the session and shows an empty state (item 9). Opening and creating the
/// vault are exercised by `vault_menu_rows_open_and_create_a_vault_through_the_portal` below.
#[test]
fn closing_a_vault_shows_the_empty_state() {
    if !scenario_in_shard("vault") {
        return;
    }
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
    ensure_batch();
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
    assert!(
        logs.iter()
            .any(|log| log.contains("tree     0 rows: the file list is empty")),
        "the closed vault's file tree was still drawn: {logs:?}"
    );
    assert!(out.join("empty-state.png").is_file());
}

/// The Vault menu's Open and New rows drive the real system folder chooser through the portal
/// (item 9, D140). The harness types a folder under the scenario's destination and confirms it.
#[test]
fn vault_menu_rows_open_and_create_a_vault_through_the_portal() {
    if !scenario_in_shard("vault-portal") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "vault-portal",
        &[
            "menu item menu.open_vault",
            "this window shows another vault",
            "menu item menu.new_vault",
        ],
        &[
            "vault-open-dialog.png",
            "opened-another-vault.png",
            "vault-new-dialog.png",
            "created-another-vault.png",
        ],
    );
}

/// D250/D251: a launch with no argument and no recent vault shows the picker. Nothing is scanned,
/// and neither the formatting toolbar nor an Untitled editor is drawn.
#[test]
fn a_launch_without_a_vault_shows_the_picker_and_scans_nothing() {
    if !scenario_in_shard("picker-empty") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "picker-empty",
        &["vault picker shown", "toolbar hidden: no vault"],
        &["picker-shown.png"],
    );
    let logs = scenario_logs("picker-empty");
    assert!(
        !logs.contains("vault    opened"),
        "the picker scanned a vault: {logs:?}"
    );
}

/// D250: with no argument the newest recent vault that still exists reopens; a missing newer one
/// is skipped and no picker is shown.
#[test]
fn a_launch_without_a_vault_reopens_the_newest_existing_recent_vault() {
    if !scenario_in_shard("picker-recent") {
        return;
    }
    let _turn = take_turn();
    run_scenario("picker-recent", &["vault    opened"], &["reopened.png"]);
    assert!(
        !scenario_logs("picker-recent").contains("vault picker shown"),
        "the picker was shown although a recent vault exists"
    );
}

/// D251: a missing recent folder only says so when clicked; its Remove button takes it off the list.
#[test]
fn the_picker_says_a_missing_vault_is_gone_and_removes_it() {
    if !scenario_in_shard("picker-choose") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "picker-choose",
        &[
            "vault picker shown",
            "click    picker recent row 0",
            "picker row missing",
            "click    picker remove 0",
            "recent removed",
        ],
        &["picker-row-missing.png", "picker-row-removed.png"],
    );
    assert!(
        !scenario_logs("picker-choose").contains("vault    opened"),
        "a missing vault must not open"
    );
}

/// D251: the picker's Open and Create buttons use the real folder chooser through the portal.
#[test]
fn the_picker_buttons_open_and_create_a_vault_through_the_portal() {
    if !scenario_in_shard("picker-portal") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "picker-portal",
        &[
            "click    picker open folder",
            "vault    opened",
            "click    picker create vault",
        ],
        &[
            "picker-open-dialog.png",
            "picker-opened-vault.png",
            "picker-new-dialog.png",
            "picker-created-vault.png",
        ],
    );
    let logs = scenario_logs("picker-portal");
    assert!(
        logs.matches("vault    opened").count() >= 2,
        "both the opened and the created vault must open: {logs:?}"
    );
}

/// D251: the Vault menu lists the other recent vault with its date; its row opens it here.
#[test]
fn the_vault_menu_lists_recent_vaults_and_opens_one() {
    if !scenario_in_shard("vault-recent-menu") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "vault-recent-menu",
        &[
            "menu item vault.recent 0",
            "this window shows another vault",
        ],
        &["recent-listed.png", "recent-opened.png"],
    );
    assert!(
        scenario_logs("vault-recent-menu")
            .matches("vault    opened")
            .count()
            >= 2,
        "the recent vault did not open"
    );
}

/// D251: Switch vault shows the picker over the open vault; Back returns to it unchanged.
#[test]
fn switch_vault_shows_the_picker_and_back_restores_the_window() {
    if !scenario_in_shard("vault-switch") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "vault-switch",
        &[
            "menu item menu.switch_vault",
            "vault picker shown",
            "click    picker back",
            "vault picker back",
            "click    vault name button",
        ],
        &[
            "switch-picker.png",
            "switch-back-done.png",
            "vault-name-picker.png",
        ],
    );
    assert!(
        !scenario_logs("vault-switch").contains("vault    closed"),
        "Switch vault closed the vault before another was chosen"
    );
}

/// D253: Settings → Note text font. System serif and CommitMono are saved as `fonts.prose`; a
/// typed Custom family is applied with Apply. The chrome stays CommitMono (looked at in the PNGs).
#[test]
fn settings_note_font_choices_are_saved_and_applied() {
    if !scenario_in_shard("settings-font") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings-font",
        &[
            "setting fonts.prose = serif",
            "setting fonts.prose = \n",
            "note font custom chosen",
            "click    settings font apply",
            "setting fonts.prose = DejaVu Sans",
        ],
        &[
            "note-serif.png",
            "font-default-set.png",
            "custom-applied.png",
        ],
    );
}

/// VAULT-5 (D251): Settings shows the vault with Reveal, Remove from recents and Open another
/// vault, and the log folder with its own Reveal.
#[test]
fn settings_vault_actions_reveal_remove_and_switch() {
    if !scenario_in_shard("settings-vault") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings-vault",
        &[
            "click    settings reveal vault",
            "click    settings reveal log",
            "vault    reveal ",
            "click    settings remove from recents",
            "recent removed",
            "click    settings open another vault",
            "vault picker shown",
            "vault picker back",
        ],
        &[
            "recent-removed.png",
            "settings-picker.png",
            "settings-back-done.png",
        ],
    );
}

/// D250 / VAULT-6: a file argument opens the vault that holds it, with that note active.
#[test]
fn a_file_argument_opens_its_vault_with_the_note_active() {
    if !scenario_in_shard("file-arg") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "file-arg",
        &["vault    opened", "tab opened notes/Tables.md"],
        &["file-arg-open.png"],
    );
}

/// The recycle bin trashes a note, lists it and restores it (item 8). The harness seeds an open note, trashes it,
/// opens the Trash tab, selects the entry and restores it.
#[test]
fn trash_moves_lists_and_restores_a_note() {
    if !scenario_in_shard("trash") {
        return;
    }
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
    ensure_batch();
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
    if !scenario_in_shard("history") {
        return;
    }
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
    ensure_batch();
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "history  opened the version history",
        "history  showing recent saves",
        "history  showing the timeline",
        "history  pinned a version",
        "history  previewed version 0",
        "history  restored a version in one undoable step",
        "history  previewed version 2",
        "history  showing the changes",
        // The scenario itself checks that the file then holds the old text (D21).
        "saved Welcome.md",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    assert!(out.join("history-page.png").is_file());
    assert!(out.join("previewed.png").is_file());
    assert!(out.join("restored.png").is_file());
    // D268 §8.5: the timeline is a different frame from the list, not a repainted row list.
    assert!(out.join("timeline-drawn.png").is_file());
    let read = |name: &str| std::fs::read(out.join(name)).expect("read the PNG");
    assert_ne!(
        read("timeline-drawn.png"),
        read("restored.png"),
        "the timeline logs its switch but the frame still shows the list"
    );
}

/// D268: a vault with no repository shows the centred turn-on card, and its **Turn on** button
/// creates the repository and the first version. The card is gone from the next frame.
#[test]
fn history_ask_card_turns_version_history_on() {
    if !scenario_in_shard("history-ask") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "history-ask",
        &[
            "click    history turn on",
            "history  turned version history on",
        ],
        &["card-shown.png", "history-on.png"],
    );
    let dir = out_dir().with_file_name("x11-screenshots-history-ask");
    let read = |name: &str| std::fs::read(dir.join(name)).expect("read the PNG");
    assert_ne!(
        read("card-shown.png"),
        read("history-on.png"),
        "the card logged its click but the frame still shows it"
    );
}

/// D268: **Not now** remembers the answer, and the History pane's empty state can still turn
/// version history on later.
#[test]
fn history_declined_vault_can_be_enabled_from_the_pane() {
    if !scenario_in_shard("history-ask-decline") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "history-ask-decline",
        &[
            "click    history not now",
            "history  turned version history on",
        ],
        &["declined.png", "history-on.png"],
    );
}

/// REQ-OFF-1 / D186: an offline-policy refusal is visible in the real history pane and is not
/// presented as a successful empty history. The harness seeds a repository with a custom filter.
#[test]
fn req_off_1_history_refusal_is_visible_in_the_real_window() {
    if !scenario_in_shard("history-refused") {
        return;
    }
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
    ensure_batch();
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

/// SET-6: Settings is a popup over the note with one page per section. Its close button and its
/// backdrop both close it, and a second `ctrl-alt-s` keeps it up.
#[test]
fn settings_opens_as_a_popup_over_the_note() {
    if !scenario_in_shard("settings") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings",
        &[
            "settings opened the settings page",
            "section link Help",
            "settings closed",
            "settings closed by the scrim",
        ],
        &[
            "settings-page.png",
            "settings-help.png",
            "settings-closed.png",
            "settings-reopened.png",
        ],
    );
}

/// The Outline right-click menu has twelve working actions (owner item 7, A3). The harness right-clicks a
/// heading and then chooses "Copy note path"; the app must log both the menu opening and the action.
#[test]
fn outline_right_click_opens_a_menu_of_real_actions() {
    if !scenario_in_shard("context-menu") {
        return;
    }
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
    ensure_batch();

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
        "click    context Copy note path",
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
    if !scenario_in_shard("callouts") {
        return;
    }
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
    ensure_batch();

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
        // D259 (ED-4): the editor drew the callout's title line as a callout.
        "editor   callout rendered note",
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
    if !scenario_in_shard("print") {
        return;
    }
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
    // The batched harness clears this destination before it runs the print scenario. Deleting it
    // here would remove the PDF the shared batch has already written (D187).
    ensure_batch();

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
    assert!(
        logs.iter().any(|log| log.contains("menu item menu.print")),
        "the Print menu row did not log its click. Log: {logs:?}"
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

/// MENU-2 item 2 (owner): Print on a PDF tab writes that PDF's own bytes through the same folder
/// flow as a note. The assertion is byte equality with the vault file, which is what "the current
/// bytes" means; highlights live in a sidecar and are not part of it (D14).
#[test]
fn print_on_a_pdf_tab_writes_the_pdf_itself() {
    if !scenario_in_shard("print-pdf") {
        return;
    }
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let _pdfium = std::env::var("REGOLITH_PDFIUM")
        .expect("set REGOLITH_PDFIUM to libpdfium.so for this test");
    let out = out_dir().with_file_name("x11-screenshots-print-pdf");
    let dest = out.join("print-dest");
    ensure_batch();
    for name in ["file-print-pdf.png", "printed-pdf.png"] {
        let path = out.join(name);
        assert!(
            path.is_file(),
            "the print-pdf flow was not captured: {}",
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
        "the app did not log that it wrote the PDF. Log: {logs:?}"
    );
    let written = dest.join("pages.pdf");
    let bytes = std::fs::read(&written).unwrap_or_else(|error| {
        panic!("the PDF was not written to {}: {error}", written.display())
    });
    let source = std::fs::read(root.join("test_vaults/test_vault_primary/attachments/pages.pdf"))
        .expect("read the source PDF");
    assert_eq!(
        bytes, source,
        "print on a PDF tab must write the file's own bytes"
    );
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
    ensure_batch();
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
    if !scenario_in_shard("mermaid-editor") {
        return;
    }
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
    if !scenario_in_shard("excalidraw") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_diagram_capture(
        "excalidraw",
        &["opened the Excalidraw editor", "exported ", "/diagram.svg"],
        "excalidraw-exported.png",
    );
}

#[test]
fn excalidraw_editor_draws_saves_and_exports_a_scene() {
    if !scenario_in_shard("excalidraw-draw") {
        return;
    }
    // D161: the real gpui-excalidraw canvas, driven by its own tool and our save/export controls.
    let _turn = take_turn();
    run_diagram_capture(
        "excalidraw-draw",
        &[
            "opened the Excalidraw editor",
            // The starter drawing has two; the third is the one drawn here.
            "the scene holds 3 shapes",
            "saved ",
            "opened a saved scene from the vault",
            "exported ",
            // Named after the drawing (D360).
            "/scene.png",
        ],
        "exported.png",
    );
}

#[test]
fn native_drawio_view_opens_and_exports() {
    if !scenario_in_shard("drawio") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_diagram_capture(
        "drawio",
        &["opened the draw.io editor", "exported ", "/diagram.png"],
        "drawio-exported.png",
    );
}

/// Native draw.io editing in the real window: add a shape and edge, select, undo, export,
/// save the drawing back to Flow.drawio, close, reopen and add a page.
#[test]
fn drawio_editor_edits_saves_reopens_and_exports() {
    if !scenario_in_shard("drawio-edit") {
        return;
    }
    let _turn = take_turn();
    run_diagram_capture(
        "drawio-edit",
        &[
            "opened the draw.io editor",
            "added shape ",
            "selected ",
            "added edge ",
            "undo applied",
            "exported ",
            "save requested",
            "saved Flow.drawio",
            "added page ",
        ],
        "drawio-edit-final.png",
    );
}

/// The draw.io inspector controls in the real window: geometry editors, label, style toggles,
/// grouping, z-order, waypoints, disconnect, layers, pages, export and zoom all reach their handlers.
#[test]
fn drawio_inspector_controls_are_clickable() {
    if !scenario_in_shard("drawio-inspector") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "drawio-inspector",
        &[
            "opened the draw.io editor",
            "selected 2",
            "opened the geometry editor x",
            "opened the geometry editor y",
            "opened the geometry editor width",
            "opened the geometry editor height",
            "opened the property editor fillColor",
            "opened the property editor strokeColor",
            "opened the property editor strokeWidth",
            "opened the property editor opacity",
            "opened the property editor rotation",
            "opened the property editor fontSize",
            "opened the property editor fontColor",
            "editing label ",
            "set style rounded",
            "grouped ",
            "undo applied",
            "redo applied",
            "selected 8",
            "ungrouped 8",
            "changed z-order",
            "opened the style editor",
            "selected 4",
            "opened the property editor edgeStyle",
            "opened the property editor startArrow",
            "opened the property editor endArrow",
            "opened the property editor exitX",
            "opened the property editor exitY",
            "opened the property editor entryX",
            "opened the property editor entryY",
            "added waypoint",
            "deleted waypoint",
            "cleared waypoints",
            "disconnected source of edge",
            "disconnected target of edge",
            "set style dashed",
            "opened the shape palette",
            "added shape ",
            "deleted 1 cell",
            "selected layer 1",
            "opened the layer name editor",
            "hid layer",
            "showed layer",
            "added layer ",
            "moved cells to another layer",
            "deleted layer ",
            "exported ",
            "opened the page name editor",
            "renamed page",
            "page selected 0",
            "page delete requested",
            "zoom ",
            "fit ",
            "duplicated page as ",
        ],
        &[
            "drawio-inspect-selected.png",
            "drawio-inspect-page-renamed.png",
            "drawio-inspect-page-duplicated.png",
        ],
    );
}

#[test]
fn base_view_embed_surface_and_routed_undo_are_clickable() {
    if !scenario_in_shard("base-edit") {
        return;
    }
    let _turn = take_turn();
    run_diagram_capture(
        "base-edit",
        &[
            "base-embed open Base One.md",
            "base-embed open base Board.base",
            "selected cell ",
            "cell edit started",
            "edited note.status on Base One.md",
            "property undo applied",
            "property redo applied",
            "switched view 1",
            "clicked view tab ",
            "clicked card Base One.md",
            "switched view 2",
            "clicked list item Base One.md",
            "switched view 3",
            "clicked kanban card Base Two.md",
        ],
        "base-kanban-card-clicked.png",
    );
}

/// Every Base row-2 toolbar control reaches its action on the seeded Tools.base workspace.
#[test]
fn base_toolbar_controls_reach_their_actions() {
    if !scenario_in_shard("base-toolbar") {
        return;
    }
    let _turn = take_turn();
    // The marker strings below are also the inventory assertions for the Base toolbar.
    let markers = [
        "save requested",
        "mode source",
        "mode rendered",
        "search opened",
        "search closed",
        "config edit: Edited filter",
        "config edit: Edited sort",
        "config edit: Edited group",
        "config edit: Edited view summary",
        "config edit: Edited view type",
        "config edit: Edited add view",
        "config edit: Edited view option",
        "copied table to clipboard",
        "exported ",
        "created note ",
        "edited note.done on Tool One.md",
        "moved Tool One.md to ",
    ];
    assert_eq!(markers.len(), 17);
    run_scenario(
        "base-toolbar",
        &markers,
        &["tools-initial-shot.png", "tools-final-shot.png"],
    );
}

/// File -> New base and File -> Insert new base create the files and embed the new base in the note.
#[test]
fn base_create_and_insert_commands_create_base_files() {
    if !scenario_in_shard("base-create") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "base-create",
        &[
            "menu item base.create",
            "created Untitled.base",
            "create command opened Untitled.base",
            "opened Untitled.base",
            "menu item menu.base_open",
            "overlay  opened Files(\"base\")",
            "menu item menu.base_close",
            "menu item base.insert",
            "created Untitled 2.base",
            "inserted Untitled 2.base at the caret",
            "saved Welcome.md",
        ],
        &["base-create-shot.png", "base-insert-shot.png"],
    );
}

/// The Calendar and Todo views in the real window: menu and shortcut opening, month navigation,
/// appointments/tasks toggles, scope buttons, filters, row opening and task checkbox toggling.
#[test]
fn calendar_and_todo_views_open_and_drive_controls() {
    if !scenario_in_shard("calendar-todo") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "calendar-todo",
        &[
            "menu item menu.calendar",
            "menu item menu.todo",
            "opened a Calendar tab",
            "calendar next month",
            "calendar prev month",
            "calendar today",
            "calendar appointments off",
            "calendar appointments on",
            "calendar tasks off",
            "calendar tasks on",
            "calendar showing Done",
            "calendar showing All",
            "calendar showing Open",
            "calendar opened Calendar.md",
            "calendar open row Calendar.md",
            "calendar toggled task in Calendar.md",
            "opened a Todo tab",
            "todo     showing Done",
            "todo     showing All",
            "todo     showing Open",
            "todo     toggled task in Calendar.md",
            "todo     open row Calendar.md",
            "open     Calendar.md",
            "panel    filter changed",
        ],
        &[
            "calendar-shot.png",
            "calendar-filtered.png",
            "calendar-past-done.png",
            "todo-open-shot.png",
            "todo-finished-filtered.png",
        ],
    );
}

/// Drive one of the newer GUI features with real keys/clicks and check both the screenshot and the
/// app log. Used for the monthly note and the read-only editor mode.
fn run_feature_capture(scenario: &str, marker: &str, png: &str) {
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(app.is_file(), "build the window binary first");
    let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
    ensure_batch();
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
    if !scenario_in_shard("monthly") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    // D241: the pinned capture clock names the note exactly (2026-12-04 is in December 2026).
    run_feature_capture("monthly", "opened Monthly/2026-12.md", "monthly-open.png");
}

#[test]
fn the_editor_reaches_the_read_only_mode_by_key() {
    if !scenario_in_shard("reading-mode") {
        return;
    }
    // One compositor and one X seat: parallel captures click into each other's windows.
    let _turn = take_turn();
    run_feature_capture("reading-mode", "Reading", "reading-shown.png");
}

/// The app log of one scenario in a batch run, joined into one string.
fn scenario_logs(scenario: &str) -> String {
    let out = out_dir().with_file_name(format!("x11-screenshots-{scenario}"));
    std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Run one scenario and require both its app-log markers and non-blank screenshots. The harness
/// clears old PNGs and app logs before every capture, so a marker or picture here came from this run.
fn capture_bytes(scenario: &str, png: &str) -> Vec<u8> {
    let path = out_dir()
        .with_file_name(format!("x11-screenshots-{scenario}"))
        .join(png);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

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
    ensure_batch();
    assert_scenario_finished(&out);
    let logs = scenario_logs(scenario);
    for marker in markers {
        assert!(
            logs.contains(marker),
            "the app did not log {marker:?} in {scenario}: {logs:?}"
        );
    }
    for png in pngs {
        let path = out.join(png);
        let bytes = std::fs::read(&path).expect("read the screenshot");
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
    }
}

/// REQ-QC-4: every clickable control the Python inventory maps to a scenario must leave its log
/// line in that scenario's run. `scripts/inventory_controls.py` owns the mapping and requires each
/// marker below to exist here, so a control whose click stops reaching the handler fails the gate.
#[test]
fn every_inventoried_control_is_reached_in_its_scenario() {
    let _turn = take_turn();
    ensure_batch();
    let groups: &[(&str, &[&str])] = &[
        (
            "appearance-all",
            &[
                "click    appearance button",
                "opened the settings page",
                "reset to the built-in theme",
            ],
        ),
        ("ocr", &["ocr      run attachments/hello.png"]),
        (
            "canvas",
            &[
                "canvas   deleted card ",
                "canvas   double-click on the board",
            ],
        ),
        ("canvas-file", &["canvas   card text updated "]),
        (
            "canvas-toolbar",
            &[
                "canvas   link prompt opened",
                "canvas   group added ",
                "canvas   undo",
                "canvas   redo",
                "node brought to front a",
                "node sent to back a",
                "group background style set g cover",
                "canvas   exported ",
            ],
        ),
        (
            "canvas-edges",
            &[
                "canvas   edge colour set ",
                "canvas   edge end ",
                "canvas   edge label ",
            ],
        ),
        ("context-actions", &["click    context "]),
        (
            "mermaid-controls",
            &[
                "add edge A -> B",
                "delete node A",
                "selected node A",
                "set direction LR",
                "opened the property editor",
            ],
        ),
        (
            "mermaid-editor",
            &[
                "add node n2",
                "opened the source editor",
                "source updated the diagram",
            ],
        ),
        ("mermaid-export-rename", &["rename node A"]),
        (
            "mermaid-socket",
            &[
                "started connecting from A",
                "connect dropped on B",
                "add edge A -> B",
                "add node n2 connected to A",
            ],
        ),
        (
            "graph-views",
            &["click    graph button", "graph    list view"],
        ),
        (
            "graph-local-controls",
            &[
                "graph    less depth",
                "graph    more depth",
                "graph    direction changed",
                "graph    pin toggled",
            ],
        ),
        ("graph-controls", &["graph    map view"]),
        (
            "graph-list-row",
            &["graph    row clicked ", "Graph tab became a note"],
        ),
        ("image-editor", &["saved a copy swatch-edited.png"]),
        (
            "panel-controls",
            &[
                "sidebar  row opens Welcome.md",
                "panel    opened Daily/2026-10-23.md from a row",
                "toggled a task in Daily/",
            ],
        ),
        (
            "pdf-tools",
            &[
                "pdf      find next",
                "pdf      find previous",
                // The zoom markers are values because the default is now fit width (SURF-6), so
                // the numbers depend on the pane; the prefix is what proves the click arrived.
                "fit width to ",
                "pdf      previous page",
                "zoom in to ",
                "zoom out to ",
            ],
        ),
        ("pdf-outline-click", &["pdf      jumped to page"]),
        (
            "properties",
            &[
                "sidebar  editing property title",
                "sidebar  adding a property",
                "property not added: property.exists",
                "property edited status",
            ],
        ),
        (
            "save-button",
            &[
                "click    save button",
                // 2026-12-10: the two square save-toggle icons beside the square Save icon, and
                // the state each left.
                "click    instant save toggle on",
                "click    autosave toggle on",
            ],
        ),
        (
            "formatting",
            &[
                "click    formatting format.undo",
                "click    formatting format.redo",
            ],
        ),
        // D357: the in-note Find bar's buttons, each leaving its own click line.
        (
            "note-find",
            &[
                "click    note find previous",
                "click    note find next",
                "click    note find note-find-case",
                "click    note find note-find-whole-word",
                "click    note find note-find-regex",
                "click    note find note-find-wrap",
                "click    note find close",
                "menu item menu.replace_note",
                "click    note replace one",
                "click    note replace all",
            ],
        ),
        (
            "settings-controls",
            &[
                "settings autosave",
                "settings trash retention",
                "settings section link Vault",
                "history enabled",
                "history repository",
                "history flag set versions",
                "history flag set saves",
                "history sync saves",
                "history interval",
                "history save throttle",
            ],
        ),
        (
            "trash",
            &[
                "selected trashed note 0",
                "trash    restored Welcome.md",
                // D260: Empty trash arms on the first click and empties on the second.
                "trash    empty trash armed",
                "trash    emptied the trash: 1 deleted, 0 failed",
            ],
        ),
        (
            "tree-outline-clicks",
            &["click    chevron ", "click    folder "],
        ),
        (
            "drawio-edit",
            &[
                "added shape ",
                "added edge ",
                "undo applied",
                "save requested",
                "saved Flow.drawio",
                "added page ",
            ],
        ),
        (
            "drawio-inspector",
            &[
                "opened the property editor fillColor",
                "opened the property editor strokeColor",
                "opened the property editor strokeWidth",
                "opened the property editor opacity",
                "opened the property editor rotation",
                "opened the property editor fontSize",
                "opened the property editor fontColor",
                "opened the property editor edgeStyle",
                "opened the property editor startArrow",
                "opened the property editor endArrow",
                "opened the property editor exitX",
                "opened the property editor exitY",
                "opened the property editor entryX",
                "opened the property editor entryY",
                "added waypoint",
                "duplicated page as ",
            ],
        ),
        (
            "base-edit",
            &[
                "base-embed open Base One.md",
                "base-embed open base Board.base",
                "cell edit started",
                "edited note.status on Base One.md",
                "property undo applied",
                "property redo applied",
                "clicked view tab ",
                "clicked card Base One.md",
                "clicked list item Base One.md",
                "clicked kanban card Base Two.md",
            ],
        ),
        (
            "base-toolbar",
            &[
                "save requested",
                "mode source",
                "search opened",
                "config edit: Edited filter",
                "config edit: Edited sort",
                "config edit: Edited group",
                "config edit: Edited view summary",
                "config edit: Edited view type",
                "config edit: Edited add view",
                "config edit: Edited view option",
                "copied table to clipboard",
                "created note ",
                "edited note.done on Tool One.md",
                "moved Tool One.md to ",
            ],
        ),
        (
            "base-create",
            &[
                "created Untitled.base",
                "create command opened Untitled.base",
                "inserted Untitled 2.base at the caret",
                "saved Welcome.md",
            ],
        ),
        (
            "calendar-todo",
            &[
                "calendar next month",
                "calendar prev month",
                "calendar today",
                "calendar toggled task in Calendar.md",
                "calendar open row Calendar.md",
                "todo     showing Done",
                "todo     toggled task in Calendar.md",
                "todo     open row Calendar.md",
            ],
        ),
    ];
    for (scenario, markers) in groups {
        if !scenario_in_shard(scenario) {
            continue;
        }
        if *scenario == "ocr" && ocr_models().is_none() {
            println!(
                "NOT RUN: the ocr control group — install the ocrs models with \
                 `python3 scripts/fetch_ocr_models.py`"
            );
            continue;
        }
        let logs = scenario_logs(scenario);
        for marker in *markers {
            assert!(
                logs.contains(marker),
                "the app did not log {marker:?} in {scenario}; that control's click did not reach it"
            );
        }
    }
}

/// The File, Edit, Note and Settings dropdown rows perform their commands when clicked (GUI audit).
#[test]
fn menus_drive_file_edit_note_and_settings_rows() {
    if !scenario_in_shard("menu-rows") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-rows",
        &[
            "menu File",
            "menu item menu.new_tab",
            "menu item menu.history",
            "menu item menu.pin_version",
            "opened the version history",
            "menu item menu.properties",
            "sidebar  tab properties",
            "menu item menu.settings_editor",
            "settings opened the settings page",
            "menu View",
            "menu item menu.formatting",
            "menu item menu.open_test_vault",
            "opened a copy of the test vault",
            "test vault opens",
            "this window shows another vault",
            "test vault closes",
            "deleted temporary test vault copy",
            "vault picker shown",
        ],
        &[
            "file-new-tab.png",
            "settings-page.png",
            "formatting-toggled.png",
            "file-test-vault.png",
            "file-close-test-vault.png",
        ],
    );
}

/// Search, palette, quick switcher and slash menu are real overlays (GUI audit).
#[test]
fn overlay_screens_open_and_close_by_key() {
    if !scenario_in_shard("overlays") {
        return;
    }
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
    if !scenario_in_shard("overlay-click") {
        return;
    }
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

/// REQ-SRCH: search reads the whole vault, not the open note. "Attendees" is body text only in
/// `notes/Meeting notes.md`; typing it must list that note as the hit and open it.
#[test]
fn whole_library_text_search_finds_a_body_only_word_in_another_note() {
    if !scenario_in_shard("search-vault-text") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "search-vault-text",
        &[
            "clicked Attendees",
            "ok Meeting notes.md",
            // D258: the overlay floats over the layout and its scrim closes it.
            "overlay closed by the scrim",
        ],
        &[
            "search-vault-results.png",
            "search-vault-opened.png",
            "overlay-closed.png",
        ],
    );
}

/// GUI audit: the remaining outline context rows must each fire their own logged action.
#[test]
fn remaining_context_menu_rows_are_clickable() {
    if !scenario_in_shard("context-actions-more") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "context-actions-more",
        &[
            "click    context Jump to this heading",
            "click    context Open note in a split to the right",
            "click    context Open note in a split below",
            "click    context Rename this note",
            "click    context Move this note to the trash",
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

/// D358: the 14th Outline context action (Print) opens the folder portal and writes a note PDF.
#[test]
fn outline_context_print_writes_a_pdf_through_the_portal() {
    if !scenario_in_shard("context-print") {
        return;
    }
    let _turn = take_turn();
    let root = root();
    let app = std::env::var_os("REGOLITH_APP_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target/debug/regolith"));
    assert!(
        app.is_file(),
        "build the window binary first (see the test above)"
    );
    let out = out_dir().with_file_name("x11-screenshots-context-print");
    let dest = out.join("print-dest");
    ensure_batch();
    for name in ["menu-print.png", "context-print.png", "printed-context.png"] {
        let path = out.join(name);
        assert!(path.is_file(), "missing capture: {}", path.display());
    }
    let logs: Vec<_> = std::fs::read_dir(out.join("app-log"))
        .expect("read the app log directory")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .collect();
    for marker in [
        "click    context Print this note",
        "outline action performed: Print",
        "print    wrote ",
    ] {
        assert!(
            logs.iter().any(|log| log.contains(marker)),
            "missing {marker}: {logs:?}"
        );
    }
    let pdfs: Vec<_> = std::fs::read_dir(&dest)
        .expect("read the print destination")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .collect();
    assert!(!pdfs.is_empty(), "no PDF written into {}", dest.display());
    let bytes = std::fs::read(&pdfs[0]).expect("read the written PDF");
    assert!(bytes.starts_with(b"%PDF-"), "the written file is not a PDF");
    assert!(bytes.len() > 2000, "the written PDF is suspiciously small");
}

/// GUI audit: the remaining top-menu rows and the two pane-related keys.
#[test]
fn remaining_menu_rows_and_keys_are_driven() {
    if !scenario_in_shard("menu-rows-final") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-rows-final",
        &[
            "menu item menu.search",
            "menu item menu.graph",
            "menu item menu.split_down",
            "menu item menu.daily_note",
            "menu Vault",
            "menu item menu.close_vault",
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
    if !scenario_in_shard("tabs-dedupe") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "tabs-dedupe",
        &["settings already open", "focused the existing Tasks tab"],
        &[
            "settings-opened.png",
            "settings-still-open.png",
            "tasks-focused.png",
        ],
    );
}

#[test]
fn tab_title_close_other_pane_and_tear_off_are_driven() {
    if !scenario_in_shard("split") {
        return;
    }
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
fn closing_the_last_tab_shows_the_start_surface_and_new_note_opens_one() {
    if !scenario_in_shard("tab-close-last") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "tab-close-last",
        &[
            "no tab open: showing the start surface",
            "no tab to close",
            "new note button",
            "start    open note button",
            "start    search button",
            "start    today's note button",
        ],
        &[
            "start-shown.png",
            "note-from-start.png",
            "start-switch.png",
            "start-search-open.png",
            "start-today-open.png",
        ],
    );
    let out = out_dir().with_file_name("x11-screenshots-tab-close-last");
    let start = std::fs::read(out.join("start-shown.png")).expect("the start surface shot");
    let note = std::fs::read(out.join("note-from-start.png")).expect("the note shot");
    assert_ne!(
        start, note,
        "the start surface's New note button must open a note"
    );
}

#[test]
fn panel_rows_open_and_task_toggle_are_clickable() {
    if !scenario_in_shard("panel-controls") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "panel-controls",
        &[
            "sidebar  row opens Welcome.md",
            "tasks    showing Done",
            "tasks    showing All",
            "tasks    showing Open",
            "panel    filter changed",
            // The list is by urgency; this task has no date, so it stands after the four overdue ones.
            "panel    selected row 4 in Tasks",
            "opened Daily/2026-10-23.md from a row",
            "Tasks tab became a note",
            "tasks    toggled a task in Daily/",
        ],
        &["backlinks-row.png", "tasks-row.png", "task-toggled.png"],
    );
}

#[test]
fn tree_folders_and_outline_rows_are_clickable() {
    if !scenario_in_shard("tree-outline-clicks") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "tree-outline-clicks",
        &["folder ", "outline fold ", "outline jump to "],
        &["tree-folder.png", "outline-chevron.png", "outline-text.png"],
    );
}

/// The Outline pane's H1..H6 maximum-level toggles: each click hides headings deeper than its
/// level, the app logs how many of the six seeded headings remain, and the frame changes.
#[test]
fn outline_levels_filter_the_outline() {
    if !scenario_in_shard("outline-levels") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "outline-levels",
        &[
            "outline max level H1",
            "showing 1 of 6 headings up to H1",
            "outline max level H2",
            "showing 2 of 6 headings up to H2",
            "outline max level H3",
            "showing 3 of 6 headings up to H3",
            "outline max level H4",
            "showing 4 of 6 headings up to H4",
            "outline max level H5",
            "showing 5 of 6 headings up to H5",
            "outline max level H6",
            "showing 6 of 6 headings up to H6",
        ],
        &["outline-h1.png", "outline-h3.png", "outline-h6.png"],
    );
    let out = out_dir().with_file_name("x11-screenshots-outline-levels");
    let read = |name: &str| {
        let bytes = std::fs::read(out.join(name)).expect("read the outline-levels capture");
        assert!(bytes.len() > 2000, "{name} is nearly blank");
        bytes
    };
    assert_ne!(
        read("outline-h1.png"),
        read("outline-h3.png"),
        "H1 and H3 must draw different outline rows"
    );
    assert_ne!(
        read("outline-h3.png"),
        read("outline-h6.png"),
        "H3 and H6 must draw different outline rows"
    );
}

#[test]
fn reopen_split_down_and_local_graph_keys_work() {
    if !scenario_in_shard("keys-more") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "keys-more",
        &[
            "reopened",
            "ShowLocalGraph",
            "local scope around the open note",
        ],
        &["reopened.png", "local-graph.png"],
    );
    // The action marker alone used to be enough while the active tab was the reopened Untitled
    // document: ShowLocalGraph resolved, then refused with "needs an open note", and the capture
    // showed the empty note. Require the command's effect and a changed frame.
    let logs = scenario_logs("keys-more");
    assert!(
        !logs.contains("needs an open note"),
        "the local-graph key ran with no note tab active"
    );
    let dir = out_dir().with_file_name("x11-screenshots-keys-more");
    let read = |name: &str| {
        let bytes = std::fs::read(dir.join(name)).expect("read the keys-more capture");
        assert!(bytes.len() > 2000, "{name} is nearly blank");
        bytes
    };
    assert_ne!(
        read("reopened.png"),
        read("local-graph.png"),
        "the local-graph key logged its action but did not change the screen"
    );
}

#[test]
fn graph_list_rows_are_clickable() {
    if !scenario_in_shard("graph-list-row") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "graph-list-row",
        &["row clicked ", "Graph tab became a note"],
        &["list-shown.png", "graph-row.png"],
    );
    // The eighth gate's XTEST passed on the log markers while its captures were byte-identical to
    // the map: grim had recorded a frame the app had already left. The log proves the action, but
    // the picture is the visual evidence, so require the two state changes to be visible.
    let dir = out_dir().with_file_name("x11-screenshots-graph-list-row");
    let read = |name: &str| {
        let path = dir.join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert!(bytes.len() > 2000, "{} is nearly blank", path.display());
        bytes
    };
    assert_ne!(
        read("graph-canvas.png"),
        read("list-shown.png"),
        "the List click logged its action but the captured frame is still the map"
    );
    assert_ne!(
        read("list-shown.png"),
        read("graph-row.png"),
        "the row click logged its action but the captured frame is still the list"
    );
}

#[test]
fn settings_editor_and_lower_controls_are_reachable() {
    if !scenario_in_shard("settings-controls") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings-controls",
        &[
            "autosave 2000 ms",
            "autosave 15000 ms",
            "trash retention 1 week",
            "trash retention 1 year",
        ],
        &[
            "settings-open.png",
            "settings-scrolled.png",
            "editor-section-shown.png",
            "autosave-set.png",
            "autosave-set-2.png",
            "autosave-set-3.png",
            "retention-set.png",
            "retention-set-2.png",
        ],
    );
}

/// The Insert group: every button puts in what it names, and only the open note changes on disk.
#[test]
fn the_insert_buttons_put_files_and_diagrams_in_the_note() {
    if !scenario_in_shard("insert-files") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "insert-files",
        &[
            "formatting insert.pdf",
            "formatting insert.mermaid",
            "formatting insert.excalidraw",
            "formatting insert.drawio",
            "formatting insert.canvas",
            "formatting insert.file",
            "insert   link to attachments/pages.pdf",
            "insert   link to attachments/hello.png",
            "insert   link to Board.canvas",
        ],
        &["diagrams-drawn.png", "pdf-picker.png", "canvas-linked.png"],
    );
}

/// The Settings menu has a row for each page, and each opens its own page.
#[test]
fn the_settings_menu_opens_each_page() {
    if !scenario_in_shard("history") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings-menu",
        &[
            "menu item menu.settings_appearance",
            "menu item menu.settings_editor",
            "menu item menu.settings_vault",
            "menu item menu.settings_history",
            "menu item menu.settings_help",
        ],
        &["settings-menu-rows.png"],
    );
    let pages: Vec<Vec<u8>> = ["appearance", "editor", "vault", "history", "help"]
        .iter()
        .map(|page| capture_bytes("settings-menu", &format!("page-{page}.png")))
        .collect();
    for (k, page) in pages.iter().enumerate() {
        assert!(
            !pages[..k].contains(page),
            "two rows of the menu opened the same page"
        );
    }
}

/// The text thickness: 400 draws less ink than 500, and 500 less than 700, over the same note.
#[test]
fn the_text_weight_setting_changes_how_thick_text_is() {
    if !scenario_in_shard("text-weight") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "text-weight",
        &["text weight 400", "text weight 700", "text weight 500"],
        &["weight-page.png"],
    );
    let ink = |name: &str| {
        let bytes = capture_bytes("text-weight", name);
        let image = image::load_from_memory(&bytes).expect("a PNG").to_rgb8();
        let mut sum = 0u64;
        // The note's text column, below its properties card.
        for y in 340..680 {
            for x in 290..980 {
                sum += u64::from(image.get_pixel(x, y).0[1]);
            }
        }
        sum
    };
    let start = ink("weight-start.png");
    let (thin, medium, bold) = (
        ink("weight-400-note.png"),
        ink("weight-500-note.png"),
        ink("weight-700-note.png"),
    );
    assert!(thin < medium && medium < bold, "{thin} {medium} {bold}");
    assert_eq!(start, medium, "500 is what a new install starts with");
}

/// The vault switcher at the foot of the Files panel lists the vaults and opens the chosen one.
#[test]
fn the_vault_switcher_lists_vaults_and_opens_one() {
    if !scenario_in_shard("vault-switcher") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "vault-switcher",
        &[
            "click    vault switcher",
            "vault list closed",
            "click    vault-menu-manage",
            "opened the settings page",
            "click    vault switcher row 1",
            "this window shows another vault",
        ],
        &["switcher-list.png", "switcher-other-vault.png"],
    );
    assert_ne!(
        capture_bytes("vault-switcher", "switcher-list.png"),
        capture_bytes("vault-switcher", "switcher-closed-again.png"),
        "a press outside closes the list"
    );
}

/// REQ-VLT-17: looking at a vault in the real window changes no byte of it, and typing in one note
/// changes that note alone. The harness compares the whole vault (`changed:`) and fails the scenario.
#[test]
fn req_vlt_17_the_window_never_changes_a_vault_it_only_looks_at() {
    if !scenario_in_shard("vault-safety") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "vault-safety",
        &[
            "open     ok Bom.md",
            // Chosen with the Excalidraw page open: the letters reached the switcher, not the drawing.
            "open     ok Welcome.md",
            "open     ok Windows.md",
            "saved Windows.md",
        ],
        &[
            "safety-board-open.png",
            "safety-drawio-open.png",
            "safety-excalidraw-open.png",
            "safety-pdf-open.png",
            "safety-graph-open.png",
            "safety-board-again-open.png",
        ],
    );
    let logs = std::fs::read_dir(
        out_dir()
            .with_file_name("x11-screenshots-vault-safety")
            .join("app-log"),
    )
    .expect("the app log folder")
    .flatten()
    .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
    .collect::<String>();
    assert!(
        !logs.contains("ok Board.canvas"),
        "a board must not open as text in the note editor"
    );
    assert_eq!(
        logs.matches("overlay  clicked Board.canvas").count(),
        1,
        "the switcher offered the board once, when it was asked for"
    );
}

/// SET-5: each scale row writes its key and redraws the interface. The two are separate scenarios
/// because a scale change re-lays out the page and would move the other click's target.
#[test]
fn settings_scale_rows_apply_their_factor() {
    if !scenario_in_shard("settings-scale-text") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "settings-scale-text",
        &["text scale 125 %"],
        &["settings-scale-page.png", "text-scale-125-done.png"],
    );
    run_scenario(
        "settings-scale-ui",
        &["ui scale 110 %"],
        &["settings-scale-page.png", "ui-scale-110-done.png"],
    );
}

#[test]
fn mermaid_exports_and_rename_are_clickable() {
    if !scenario_in_shard("mermaid-export-rename") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "mermaid-export-rename",
        &["opened the Mermaid editor", "exported ", "rename node "],
        &["export-svg.png", "export-png.png", "diagram-rename.png"],
    );
}

#[test]
fn pdf_outline_items_jump_to_their_page() {
    if !scenario_in_shard("pdf-outline-click") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "pdf-outline-click",
        &[
            "jumped to page 2",
            "menu item menu.find_pdf",
            "find toggled",
        ],
        &[
            "outline-panel.png",
            "outline-jumped.png",
            "find-toggled.png",
        ],
    );
    // The old click landed on a bookmark for the page already on screen, so "jumped to page 1"
    // proved only that the handler ran. The fixture's descendant now points at page 2; require the
    // frame to show it.
    let dir = out_dir().with_file_name("x11-screenshots-pdf-outline-click");
    let read = |name: &str| std::fs::read(dir.join(name)).expect("read the PDF capture");
    assert_ne!(
        read("outline-panel.png"),
        read("outline-jumped.png"),
        "the outline click logged a jump but the page did not change"
    );
}

#[test]
fn graph_filter_boxes_and_split_divider_are_driven() {
    if !scenario_in_shard("graph-filter-typing") {
        return;
    }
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
    if !scenario_in_shard("divider-drag") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "divider-drag",
        &["started a divider drag", "divider moved to "],
        &["two-panes.png", "divider-moved.png"],
    );
    // D278: the divider must actually move, not only register the press. The default 0.50 share was dragged 100 px
    // into a 760 px column, so the committed share is near 0.63.
    let logs = scenario_logs("divider-drag");
    assert!(
        !logs.contains("divider moved to 0.50"),
        "the divider's share changed: {logs}"
    );
}

/// Tab buttons, the unfocused pane and Close split are reachable by mouse (GUI audit).
#[test]
fn tab_and_pane_controls_are_clickable() {
    if !scenario_in_shard("tabs-panes") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "tabs-panes",
        &[
            "clicked the other pane",
            "clicked the other pane tab",
            "clicked the new tab button",
            "clicked close split",
            "split closed",
        ],
        &["two-panes.png", "new-tab.png", "split-closed.png"],
    );
}

/// D262 (QA-4): the six reference surfaces look as committed in `fixtures/visual-reference/x11/`: no more than 0.5 %
/// of the pixels differ by more than 3 % (`scripts/compare_references.py`, which writes a diff image beside a capture
/// that differs). The picker shows two past-dated recent vaults and the pinned clock's "Today 12:00".
#[test]
fn reference_captures_match_the_committed_images() {
    if !scenario_in_shard("reference-main") {
        return;
    }
    let _turn = take_turn();
    ensure_batch();
    for (scenario, png) in [
        ("reference-main", "main.png"),
        ("reference-toolbar", "table-caret.png"),
        ("reference-settings", "settings-top.png"),
        ("reference-picker", "picker-recents.png"),
        ("reference-search", "search-meet.png"),
        ("reference-sidebar", "backlinks.png"),
    ] {
        let shot = out_dir()
            .with_file_name(format!("x11-screenshots-{scenario}"))
            .join(png);
        assert!(
            shot.is_file(),
            "{scenario} did not capture {}",
            shot.display()
        );
    }
    let captures = out_dir()
        .parent()
        .expect("the captures sit in a run folder")
        .to_path_buf();
    let done = std::process::Command::new("python3")
        .arg(root().join("scripts/compare_references.py"))
        .arg("--captures")
        .arg(&captures)
        .output()
        .expect("run compare_references.py");
    let report = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "the reference images differ:\n{report}"
    );
}

/// D260: the right sidebar's five tabs follow the active note, and say so on a tab that shows none.
#[test]
fn sidebar_tabs_follow_the_active_note() {
    if !scenario_in_shard("sidebar") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "sidebar",
        &[
            "sidebar  follows Welcome.md",
            "sidebar  tab backlinks",
            "sidebar  tab tags",
            "sidebar  tab properties",
            "sidebar  tab history",
            "sidebar  tab outline",
            "sidebar  follows Spaces in a name.md",
        ],
        &[
            "tab-backlinks.png",
            "tab-properties.png",
            "other-backlinks-shown.png",
            "note-kept.png",
        ],
    );
    // SET-6: the Settings popup does not change the active note, so the sidebar never loses it.
    let logs = scenario_logs("sidebar");
    assert!(
        !logs.contains("sidebar  no note"),
        "the popup left the note's sidebar alone: {logs}"
    );
    assert!(
        logs.contains("settings closed"),
        "the popup was closed again: {logs}"
    );
}

/// D259 (ED-1, ED-3): a note opens with its frontmatter as a closed properties card; the chevron opens it and a
/// click on the card reveals the YAML for editing. A link to a missing note is drawn as such and hovered.
#[test]
fn properties_card_opens_and_reveals_the_frontmatter() {
    if !scenario_in_shard("properties-card") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "properties-card",
        &["open     ok Welcome.md", "editor   properties revealed"],
        &[
            "card-closed.png",
            "card-open.png",
            "properties-raw.png",
            "broken-tooltip.png",
        ],
    );
}

/// More File/View/Note menu rows perform their commands when clicked (GUI audit).
#[test]
fn more_menu_rows_perform_their_commands() {
    if !scenario_in_shard("menu-rows-more") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-rows-more",
        &[
            "menu item menu.frontmatter_index",
            "menu item menu.templates",
            "menu item menu.monthly_note",
            "menu item menu.save",
            "menu item menu.close_tab",
            "closed",
        ],
        &[
            "frontmatter-index-open.png",
            "monthly-open.png",
            "tab-closed.png",
        ],
    );
    // D241: the capture clock is pinned, so the month row must open that fixed note.
    let logs = scenario_logs("menu-rows-more");
    let opened = logs
        .lines()
        .find_map(|line| line.split("opened Monthly/").nth(1))
        .map(str::trim)
        .expect("the month row logged the note it opened");
    assert_eq!(opened, "2026-12.md", "the month row opened {opened:?}");
    assert!(
        logs.contains("saved 2026-12.md"),
        "Save did not write the monthly note the row opened: {logs:?}"
    );
}

/// GUI audit: the Edit rows that act on a note. Rename opens the rename bar; Insert block opens the
/// slash menu. Both are real rows, not only key bindings.
#[test]
fn edit_menu_rest_rows_open_the_rename_bar_and_slash_menu() {
    if !scenario_in_shard("menu-edit-rest") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-edit-rest",
        &[
            "menu item menu.rename",
            "started the rename bar",
            "menu item menu.insert_block",
            "opened Slash",
        ],
        &["rename-box.png", "slash-menu.png"],
    );
}

/// MENU-3: the Insert menu's submenus are real menus, and a leaf in each one runs its
/// command. Rows whose command id is a toolbar button are clicked by the toolbar scenarios; the
/// unique new leaves (dates, image, new PDF, existing Mermaid/draw.io/Excalidraw, new canvas)
/// are clicked here and their effects asserted.
#[test]
fn insert_menu_groups_open_and_run_the_toolbar_commands() {
    if !scenario_in_shard("insert-menu") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "insert-menu",
        &[
            "menu item menu.insert_headings",
            "menu item format.paragraph",
            "menu item menu.insert_lists",
            "menu item format.bullet",
            "menu item menu.insert_blocks",
            "menu item format.fence",
            "menu item menu.insert_dates",
            "menu item insert.date_day",
            "menu item insert.date_month",
            "menu item insert.date_year",
            "insert   date ",
            "menu item menu.insert_image",
            "menu item insert.image",
            "overlay  opened InsertImage",
            "menu item menu.insert_pdf",
            "menu item insert.new_pdf",
            "file     created blocks/Untitled.pdf (PDF)",
            "insert   inserted new PDF blocks/Untitled.pdf at the caret",
            "menu item menu.insert_mermaid",
            "menu item insert.mermaid",
            "menu item insert.existing_mermaid",
            "overlay  opened InsertFile(\"mermaid,mmd\")",
            "menu item menu.insert_drawio",
            "menu item insert.existing_drawio",
            "overlay  opened InsertFile(\"drawio\")",
            "menu item menu.insert_excalidraw",
            "menu item insert.existing_excalidraw",
            "overlay  opened InsertFile(\"excalidraw\")",
            "menu item menu.insert_canvas",
            "menu item insert.new_canvas",
            "canvas   created blocks/Untitled.canvas",
            "insert   inserted new canvas blocks/Untitled.canvas at the caret",
            "menu item menu.insert_table",
            "menu item format.table_row_above",
        ],
        &[
            "insert-open.png",
            "insert-headings-open.png",
            "insert-table-open.png",
        ],
    );
    // The submenu is a second column, so the menu-open frame and the submenu-open frame differ.
    let out = out_dir().with_file_name("x11-screenshots-insert-menu");
    let menu = std::fs::read(out.join("insert-open.png")).expect("the Insert menu shot");
    let submenu =
        std::fs::read(out.join("insert-headings-open.png")).expect("the Headings submenu shot");
    assert_ne!(
        menu, submenu,
        "opening a submenu must draw a second column beside the parent row"
    );
}

/// MENU-2: the top-level PDF, Graph and Canvas menus open, and the PDF, Graph and Canvas rows
/// clicked here run their command. The other PDF rows call the same methods the PDF toolbar
/// calls, which the PDF toolbar scenarios already drive.
#[test]
fn view_function_menus_open_every_group_and_run_their_rows() {
    if !scenario_in_shard("view-function-menus") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "view-function-menus",
        &[
            "click    menu Pdf",
            "menu item menu.pdf_new",
            "menu item menu.pdf_open",
            "menu item menu.find_pdf",
            "menu item menu.pdf_page_next",
            "menu item menu.pdf_zoom_in",
            "menu item menu.pdf_close",
            "click    menu Graph",
            "menu item menu.graph_local",
            "menu item menu.graph_filters",
            "click    menu Canvas",
            "menu item menu.canvas_new",
            "menu item menu.canvas_add",
            "menu item menu.canvas_link",
            "menu item menu.canvas_delete",
            // C4: the split add-file row (picker opened, then Esc) and the zoom rows.
            "menu item menu.canvas_add_file",
            "menu item menu.canvas_zoom_in",
            "menu item menu.canvas_zoom_out",
            "menu item menu.canvas_zoom_fit",
        ],
        &[
            "view-fn-start.png",
            "view-fn-pdf-parent-shot.png",
            "fn-canvas-add.png",
        ],
    );
    // Opening the PDF menu draws its dropdown over the start screen.
    let out = out_dir().with_file_name("x11-screenshots-view-function-menus");
    let start = std::fs::read(out.join("view-fn-start.png")).expect("the start shot");
    let pdf = std::fs::read(out.join("view-fn-pdf-parent-shot.png")).expect("the PDF menu shot");
    assert_ne!(start, pdf, "the PDF menu title must draw its dropdown");
    let logs = scenario_logs("view-function-menus");
    assert!(
        logs.contains("canvas   added card 1"),
        "the canvas row must reach the canvas: {logs:?}"
    );
    // MENU-2 item 6: the PDF Close row is greyed on a canvas tab, and its click is refused.
    assert!(
        logs.contains("click ignored disabled"),
        "a row whose surface is not open must grey and ignore its click: {logs:?}"
    );
    // MENU-2 item 1: the filtered in-vault picker opened and chose the PDF.
    assert!(
        logs.contains("opened Files(\"pdf\")"),
        "the PDF picker did not open: {logs:?}"
    );
}

/// GUI audit: every View row that opens a panel or a tab. Each row logs its own click id and its
/// surface's own log line, so a row that opens nothing fails here.
#[test]
fn view_menu_rest_rows_open_every_surface() {
    if !scenario_in_shard("menu-views-rest") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-views-rest",
        &[
            "menu item menu.backlinks",
            "sidebar  tab backlinks",
            "menu item menu.tags",
            "sidebar  tab tags",
            "menu item menu.tasks",
            "opened a Tasks tab",
            "click    menu Canvas",
            "menu item menu.canvas_open",
            "opened Files(\"canvas\")",
            "menu item menu.canvas_new",
            // C4: New canvas asks for a name; the scenario's Enter creates and opens the board.
            "created Canvas.canvas",
            "click    menu Mermaid",
            "menu item menu.mermaid_open",
            "opened Files(\"mermaid,mmd\")",
            "menu item menu.mermaid_new",
            "menu item diagram.menu_mermaid",
            "opened the Mermaid editor",
            "click    menu Excalidraw",
            "menu item menu.excalidraw_open",
            "menu item menu.excalidraw_new",
            "menu item diagram.menu_excalidraw",
            "opened the Excalidraw editor",
            "click    menu Drawio",
            "menu item menu.drawio_open",
            "menu item menu.drawio_new",
            "menu item diagram.menu_drawio",
            "opened the draw.io editor",
        ],
        &[
            "view-backlinks.png",
            "view-tags.png",
            "view-tasks.png",
            "view-canvas.png",
            "view-mermaid.png",
            "view-excalidraw.png",
            "view-drawio.png",
        ],
    );
}

/// GUI audit: the Note rows that change the vault. Moving the open note to the trash must log the
/// trashed path, Trash must open the bin, and the weekly row must open this week's dated note.
#[test]
fn note_menu_rest_rows_trash_and_open_the_week() {
    if !scenario_in_shard("menu-note-rest") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-note-rest",
        &[
            "menu item menu.move_to_trash",
            "trashed blocks/Rich blocks.md",
            "menu item menu.trash",
            "opened the recycle bin",
            "menu item menu.weekly_note",
            "weekly",
        ],
        &["note-trashed.png", "trash-open.png", "weekly-open.png"],
    );
}

/// All the Outline context actions besides "Copy note path" really run (owner item 7, GUI audit).
#[test]
fn outline_context_actions_beyond_copy_path() {
    if !scenario_in_shard("context-actions") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "context-actions",
        &[
            "click    context Copy link to this heading",
            "click    context Reveal in the file tree",
            "click    context Insert a link at the caret",
            "click    context Copy heading text",
            "click    context Open note in a new tab",
            "click    context Fold or unfold this heading",
            "click    context Version history of this note",
            "outline action performed",
        ],
        &["link-inserted.png", "tab-opened.png", "history-open.png"],
    );
}

/// Every graph header control emits an app-log line and changes the view (GUI audit).
#[test]
fn graph_controls_are_clickable_and_logged() {
    if !scenario_in_shard("graph-controls") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "graph-controls",
        &[
            "menu item menu.graph",
            "orphans filter",
            "attachments filter",
            "unresolved filter",
            "folder filter",
            "filters toggled",
            "map view",
            "graph    zoom 1.25",
            "graph    zoom 0.8",
            "graph    fit",
            "node pressed",
        ],
        &["graph-canvas.png", "filter-row.png", "node-press.png"],
    );
}

/// List, Local and Close each use their own launch: switching views reflows the graph header,
/// and one sway seat cannot be restarted twice inside a single capture process.
#[test]
fn graph_list_view_is_clickable() {
    if !scenario_in_shard("graph-views") {
        return;
    }
    let _turn = take_turn();
    run_scenario("graph-views", &["list view"], &["list-shown.png"]);
}

#[test]
fn graph_local_scope_is_clickable() {
    if !scenario_in_shard("graph-local") {
        return;
    }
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
    if !scenario_in_shard("graph-local-controls") {
        return;
    }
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
    if !scenario_in_shard("graph-close") {
        return;
    }
    let _turn = take_turn();
    run_scenario("graph-close", &["closed the graph"], &["graph-closed.png"]);
}

/// MENU-2 items 4 and 7 (D287): the Graph menu is its own heading, its "Whole vault" row turns a
/// local graph back into the whole vault, and "Filter by name…"/"Filter by tag…" open the filter
/// row's own two boxes. Each row logs its click id, so a row that reaches nothing fails here.
#[test]
fn graph_menu_rows_switch_the_scope_and_open_the_filter_boxes() {
    if !scenario_in_shard("graph-menu") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "graph-menu",
        &[
            "click    menu Graph",
            "menu item menu.graph",
            "local scope around the open note",
            "menu item menu.graph_whole_vault",
            "whole-vault scope",
            "menu item menu.graph_filter_name",
            "name filter opened",
            "menu item menu.graph_filter_tag",
            "tag filter opened",
        ],
        &[
            "graph-canvas.png",
            "local-shown.png",
            "whole-vault.png",
            "name-filter-row.png",
            "tag-filter-row.png",
        ],
    );
}

/// The appearance summary, its Settings shortcut and the theme reset are real clicks (GUI audit).
#[test]
fn appearance_and_settings_theme_controls_are_clickable() {
    if !scenario_in_shard("appearance-all") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "appearance-all",
        &["opened the settings page", "reset to the built-in theme"],
        &[
            "appearance-open.png",
            "settings-open.png",
            "settings-reset-done.png",
        ],
    );
}

/// The merge-conflict bar's three choices are real buttons (REQ-VLT-5).
#[test]
fn conflict_bar_choices_resolve_the_note() {
    if !scenario_in_shard("conflict") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "conflict",
        &[
            // The log pads a short category name with nothing, so `conflict` is followed by one space.
            "conflict showing the differences",
            "conflict resolved with Overwrite",
            "conflict resolved with Reload",
            "conflict resolved with SaveCopy",
        ],
        &[
            "conflict-bar.png",
            "mine-kept.png",
            "theirs-taken.png",
            "copy-saved.png",
        ],
    );
}

/// The attachment pane's Edit image button opens the image editor on that attachment (item 18). The
/// OCR scenario uses the button beneath it; this one proves the editor entry point itself.
#[test]
fn attachment_edit_button_opens_the_image_editor() {
    if !scenario_in_shard("attachment-edit") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "attachment-edit",
        &["editor opened attachments/hello.png"],
        &["attachment-image.png", "image-editor.png"],
    );
}

/// Load theme file... drives the real system file chooser and applies a valid token file (D150).
#[test]
fn load_theme_file_button_opens_the_portal_and_loads_a_theme() {
    if !scenario_in_shard("theme-portal") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "theme-portal",
        &["theme    loaded ", "paper.toml"],
        &["theme-dialog.png", "theme-loaded.png"],
    );
}

/// The Mermaid node socket: drag to an existing node adds the real edge; click spawns a connected
/// node selected for editing.
#[test]
fn mermaid_socket_connects_and_spawns_a_connected_node() {
    if !scenario_in_shard("mermaid-socket") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "mermaid-socket",
        &[
            "started connecting from A",
            "connect dropped on B",
            "add edge A -> B",
            "add node n2 connected to A",
        ],
        &["socket-node-spawned.png"],
    );
}

/// A standalone `.mermaid` file opened from the vault must open as the file itself, titled by
/// its own file name with its vault path above the canvas, not as a generic editor.
#[test]
fn mermaid_file_opens_with_its_own_title_and_path() {
    if !scenario_in_shard("mermaid-file") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "mermaid-file",
        &[
            "overlay  opened Files(\"mermaid,mmd\")",
            "opened the Mermaid editor for notes/Sample.mermaid",
        ],
        &["mermaid-file-opened.png"],
    );
}

/// Mermaid add-edge, delete-node, direction and properties were never clicked (GUI audit).
#[test]
fn mermaid_editor_remaining_controls_are_clickable() {
    if !scenario_in_shard("mermaid-controls") {
        return;
    }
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

/// The top row's square Save icon button writes the note through the same path as Ctrl+S (GUI
/// audit), and the two square save-toggle icons beside it (2026-12-10) take their exclusive states.
#[test]
fn save_button_writes_the_open_note() {
    if !scenario_in_shard("save-button") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "save-button",
        &[
            "save button",
            "saved Rich blocks.md",
            "click    instant save toggle off",
            "click    instant save toggle on",
            "click    autosave toggle on",
        ],
        &["saved.png"],
    );
}

/// D357: the Find menu right of Edit opens the in-note Find bar; typing searches, keys and
/// menu rows step, the option rows toggle, Escape closes and ctrl-f reopens, and the bar's
/// own buttons do the same work.
#[test]
fn note_find_searches_the_open_note() {
    if !scenario_in_shard("note-find") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "note-find",
        &[
            "click    menu item menu.find_note",
            "find     opened",
            "find     2 matches for \"Welcome\"",
            "find     match 2 of 2",
            "find     match 1 of 2",
            "click    menu item menu.find_next",
            "click    menu item menu.find_previous",
            "click    menu item menu.find_case",
            "click    menu item menu.find_whole_word",
            "click    menu item menu.find_regex",
            "click    menu item menu.find_wrap",
            "find     closed",
            "click    note find previous",
            "click    note find next",
            "click    note find note-find-case",
            "click    note find note-find-whole-word",
            "click    note find note-find-regex",
            "click    note find note-find-wrap",
            "click    note find close",
        ],
        &["find-matches.png", "find-closed-final.png"],
    );
}

/// D357: mouseover menus — a submenu opened under Insert closes two seconds after the pointer
/// leaves it, and the menu itself closes two seconds after the pointer leaves everything.
#[test]
fn menus_close_after_the_pointer_leaves_them() {
    if !scenario_in_shard("menu-hover") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-hover",
        &[
            "menu     submenu closed after the pointer left it",
            "menu     closed after the pointer left it",
            "menu     closed by Escape",
        ],
        &[
            "submenu-shown.png",
            "submenu-gone.png",
            "menu-gone.png",
            "menu-escaped.png",
        ],
    );
}

/// D266: the harness hands the application the repository's own `test_vaults/test_vault_primary`, and the application
/// must open a copy of it. The save shown here has to land in that copy: this compares the committed
/// tree with the digest taken before the batch started, so a write into the fixture fails the gate.
#[test]
fn req_vault_11_the_real_window_opens_the_fixture_vault_as_a_copy() {
    if !scenario_in_shard("fixture-vault") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "fixture-vault",
        &[
            "opened a copy of the fixture vault",
            "saved Welcome.md",
            "deleted temporary test vault copy",
        ],
        &["saved.png"],
    );
    let before = FIXTURE_BEFORE
        .get()
        .expect("the batch digests the repository's test vault before it runs");
    let vault = root().join("test_vaults").join("test_vault_primary");
    assert_eq!(
        tree_digest(&vault).expect("digest the repository's test vault"),
        *before,
        "the real window wrote into the repository's test vault"
    );
    let welcome = std::fs::read_to_string(vault.join("Welcome.md")).expect("the fixture note");
    assert!(
        !welcome.contains("edited-in-the-copy"),
        "the typed line reached the committed note instead of the copy"
    );
}

/// Canvas delete was an untested single click (the scenario promised it but never clicked it).
#[test]
fn canvas_delete_is_clickable() {
    if !scenario_in_shard("canvas") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "canvas",
        &[
            "deleted card",
            "canvas   undo",
            "canvas   redo",
            "canvas   undo",
        ],
        &["card-deleted.png", "card-restored.png", "card-redone.png"],
    );
}

/// Shared Canvas toolbar (the wrapped two-row formatting bar's Canvas mode groups): every new
/// control runs the real board action and logs its marker, and the universal Undo/Redo buttons
/// route to the board's own history. Screenshots prove the bar draws on the `.canvas` tab.
#[test]
fn canvas_toolbar_controls_reach_their_actions() {
    if !scenario_in_shard("canvas-toolbar") {
        return;
    }
    let _turn = take_turn();
    let markers = [
        "canvas   opened the board Board.canvas",
        "canvas   link prompt opened",
        "canvas   link creation cancelled",
        "canvas   group added ",
        "click    formatting format.undo",
        "canvas   undo",
        "click    formatting format.redo",
        "canvas   redo",
        "canvas   node colour editing a",
        "canvas   node colour popover cancelled a",
        "node brought to front a",
        "node sent to back a",
        "opened GroupBackground",
        "overlay  closed",
        "group background style set g cover",
        "group background style set g ratio",
        "group background style set g repeat",
        "group background cleared g",
        "canvas   exported ",
    ];
    run_scenario(
        "canvas-toolbar",
        &markers,
        &["toolbar-board-open.png", "toolbar-exported.png"],
    );
}

/// Canvas C1 (D288) and C2 slices 3-4: a `.canvas` file in the vault opens as a board and draws
/// its cards and edge, and its text card's floating editor rewrites the card. The layout opens it
/// through the same `open_attachment` route the tree takes for a non-note, so the app log names
/// the board and the picture is the evidence that the nodes were drawn. The scenario then
/// double-clicks card `a`, rewrites its text in the editor, select-alls and applies Bold from the
/// panel's own formatting row (through its `»` overflow menu at panel width), types `!` after End
/// to prove the editor kept focus across the bar clicks, closes it with Done and saves: the
/// harness copies the written `Board.canvas` out of its (deleted) scratch vault (the D292 disk
/// proof), and node `a`'s text here must be exactly `**Rewritten card**!` — editor to node to
/// session save to disk in one chain.
#[test]
fn canvas_file_opens_as_a_drawn_board() {
    if !scenario_in_shard("canvas-file") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-file");
    run_scenario(
        "canvas-file",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   focused the existing canvas board",
            "formatting format.bold",
            "canvas   card text updated a",
            "canvas   saved Board.canvas",
        ],
        &[
            "canvas-board-open.png",
            "canvas-tree-focused.png",
            "card-editor-open.png",
            "card-overflow-menu.png",
            "card-bold.png",
        ],
    );
    // D292: the edit reached disk. No JSON parser is a dependency of this crate, so node `a`'s
    // text is read out of the pretty-printed document directly: fields are written id first and
    // text last for a text node, and the rewritten text holds no quote or escape to trip on. The
    // `**` proves the panel's Bold reached the card editor; the trailing `!` proves the editor
    // kept focus across the overflow-menu clicks.
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D292)");
    let node_a = saved
        .find("\"id\": \"a\"")
        .expect("node a must be in the saved Board.canvas");
    let after_id = &saved[node_a..];
    let text_at = after_id
        .find("\"text\": \"")
        .expect("node a must carry a text field")
        + "\"text\": \"".len();
    let written = after_id[text_at..]
        .split('"')
        .next()
        .expect("node a's text value");
    assert_eq!(
        written, "**Rewritten card**!",
        "the card edit must reach the saved board's node a: {saved:?}"
    );
    assert!(
        !saved.contains("\"First card\""),
        "the seeded card text must not survive the rewrite: {saved:?}"
    );
}

/// Canvas C6 groups 1a (D334): the Canvas submenu's Add group creates a centred group, a
/// double-click edits its label (committed by clicking empty board), and Connect draws an
/// edge from card a onto the group. Log markers prove each act; the saved board copy proves
/// the label and the edge endpoint reached disk (string-scan, the canvas-file pattern).
#[test]
fn canvas_group_creation_label_and_connect() {
    if !scenario_in_shard("canvas-groups") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-groups");
    run_scenario(
        "canvas-groups",
        &[
            "menu item menu.canvas_add_group",
            "canvas   group added ",
            "canvas   group label updated ",
            "canvas   link started",
            "canvas   arrow added",
            "canvas   saved Board.canvas",
        ],
        &[
            "grp-board-open.png",
            "grp-add-menu-open.png",
            "grp-group-created.png",
            "grp-label-editor.png",
            "grp-label-committed.png",
            "grp-edge-to-group.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D334)");
    assert!(
        saved.contains("\"label\": \"Research area\""),
        "the group label must reach disk: {saved:?}"
    );
    // The group node's id (written id-first, the canvas-file scan pattern), then an edge
    // endpoint naming it.
    let group_at = saved
        .find("\"type\": \"group\"")
        .expect("the saved board must carry the created group");
    let id_at = saved[..group_at]
        .rfind("\"id\": \"")
        .expect("the group node carries an id")
        + "\"id\": \"".len();
    let group_id = saved[id_at..].split('"').next().expect("group id value");
    assert!(
        saved.contains(&format!("\"fromNode\": \"{group_id}\""))
            || saved.contains(&format!("\"toNode\": \"{group_id}\"")),
        "an edge endpoint must name the group {group_id}: {saved:?}"
    );
}

/// Canvas C6 groups 1b (D335): the seeded board's three groups draw their backgrounds
/// (cover / ratio / repeat), the cover group is selected and its background cleared from the
/// Canvas menu, then set again through the image picker. Log markers prove set/clear/picture
/// decode; the saved copy proves the final state on disk (g1 re-set at cover, g2's ratio
/// untouched). D344 adds the style rows at the end: cover again (unchanged, no step), ratio,
/// repeat, then cover once more so the saved asserts stand; every style log line is asserted.
#[test]
fn canvas_group_backgrounds_draw_and_can_be_set_and_cleared() {
    if !scenario_in_shard("canvas-group-bg") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-group-bg");
    run_scenario(
        "canvas-group-bg",
        &[
            "menu item menu.canvas_group_background_clear",
            "canvas   group background cleared g1",
            "menu item menu.canvas_group_background",
            "canvas   group background set g1 bg-photo.png",
            "menu item menu.canvas_group_background_cover",
            "canvas   group background style unchanged g1 cover",
            "menu item menu.canvas_group_background_ratio",
            "canvas   group background style set g1 ratio",
            "menu item menu.canvas_group_background_repeat",
            "canvas   group background style set g1 repeat",
            "canvas   group background style set g1 cover",
            "group-background ready bg-photo.png",
            "canvas   saved Board.canvas",
        ],
        &[
            "bg-board-open.png",
            "bg-add-menu-open.png",
            "bg-cleared.png",
            "bg-picker-open.png",
            "bg-set-done.png",
            "bg-style-ratio-shown.png",
            "bg-style-repeat-shown.png",
            "bg-style-cover-again-shown.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D335)");
    assert!(
        saved.contains("\"label\": \"Cover group\"")
            && saved.contains("\"background\": \"bg-photo.png\"")
            && saved.contains("\"backgroundStyle\": \"cover\"")
            && saved.contains("\"backgroundStyle\": \"ratio\""),
        "g1 re-set at cover with g2's ratio untouched: {saved:?}"
    );
}

/// Canvas C6 link cards (D337): View > Canvas > Add link card... opens the address prompt;
/// a valid https address creates a centred link card, a `javascript:` address is refused
/// with the prompt staying open (Esc cancels), and a double-click on the created card
/// opens its address through the shared policy (host-only log; the harness guard suppresses
/// the spawn). The saved board carries the link node verbatim — and no refused address.
#[test]
fn canvas_link_card_creation_and_open() {
    if !scenario_in_shard("canvas-link") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-link");
    run_scenario(
        "canvas-link",
        &[
            "menu item menu.canvas_link_card",
            "canvas   link card added card-",
            "canvas   link creation refused javascript:alert(1): invalid address",
            "link     opened externally example.com",
            "canvas   saved Board.canvas",
        ],
        &[
            "link-board-open.png",
            "link-prompt-open.png",
            "link-card-drawn.png",
            "link-prompt-2-open.png",
            "link-refused-shot.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D337)");
    assert!(
        saved.contains("\"type\": \"link\"") && saved.contains("\"url\": \"https://example.com\""),
        "the created link card reached disk verbatim: {saved:?}"
    );
    assert!(
        !saved.contains("javascript"),
        "the refused address was never stored: {saved:?}"
    );
}

/// Canvas C6 colours + z-order (D338): card a takes preset colour 2 from its popover
/// swatches, card c takes the hex `#12ab34` from its popover's hex box, then c is sent to
/// the back and a brought to the front. The saved copy carries both specs and the new id
/// order (c, b, a) — string-scan segments, the canvas-file pattern.
#[test]
fn canvas_node_colours_and_order_reach_disk() {
    if !scenario_in_shard("canvas-colours") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-colours");
    run_scenario(
        "canvas-colours",
        &[
            "menu item menu.canvas_node_colour",
            "canvas   node colour editing a",
            "canvas   node colour set a 2",
            "canvas   node colour popover closed a",
            "canvas   node colour set c #12ab34",
            "menu item menu.canvas_send_to_back",
            "canvas   node sent to back c",
            "menu item menu.canvas_bring_to_front",
            "canvas   node brought to front a",
            "canvas   saved Board.canvas",
        ],
        &[
            "colours-popover-a.png",
            "colours-preset-applied.png",
            "colours-popover-c.png",
            "colours-hex-set.png",
            "colours-a-at-front.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D338)");
    let id_at = |id: &str| -> usize {
        // The app's pretty writer spells `"id": "a"`; tolerate the compact seed spelling.
        saved
            .find(&format!("\"id\": \"{id}\""))
            .or_else(|| saved.find(&format!("\"id\":\"{id}\"")))
            .unwrap_or_else(|| panic!("node {id} is in the saved board: {saved:?}"))
    };
    let (pos_a, pos_b, pos_c) = (id_at("a"), id_at("b"), id_at("c"));
    assert!(
        pos_c < pos_b && pos_b < pos_a,
        "send-to-back then bring-to-front left the array c, b, a: {saved:?}"
    );
    assert!(
        saved[pos_a..].contains("\"color\": \"2\""),
        "card a's preset colour reached disk: {saved:?}"
    );
    assert!(
        saved.contains("\"color\": \"#12ab34\""),
        "card c's hex colour reached disk: {saved:?}"
    );
}

/// Canvas C6 export (D339): Export PNG writes the visible board beside the board file as a
/// real PNG (magic + IHDR > 1 KB), and the board itself stays the untouched seed — compact
/// spelling preserved, export is not a document change. Pixel exactness lives in the
/// `req_canvas_13_*` unit tests against the rasteriser, not here.
#[test]
fn canvas_export_png_writes_a_real_png() {
    if !scenario_in_shard("canvas-export") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-export");
    run_scenario(
        "canvas-export",
        &["menu item menu.canvas_export_png", "canvas   exported "],
        &["export-done.png"],
    );
    let png = std::fs::read(out.join("saved-Board.png"))
        .expect("the harness must copy out the exported Board.png (D339)");
    assert!(
        png.len() > 1024,
        "the exported PNG is a real image, not a stub: {} bytes",
        png.len()
    );
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "PNG magic");
    let ihdr_w = u32::from_be_bytes(png[16..20].try_into().expect("IHDR width bytes"));
    let ihdr_h = u32::from_be_bytes(png[20..24].try_into().expect("IHDR height bytes"));
    assert_eq!(
        (ihdr_w, ihdr_h),
        (1396, 874),
        "the PNG is the measured board surface (1396x874 under the shared toolbar)"
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D339)");
    assert!(
        saved.contains("\"id\":\"a\"") && saved.contains("\"x\":80"),
        "the board file is the untouched compact seed (export did not dirty it): {saved:?}"
    );
}

/// Canvas C6 broken cards (D340): card b points at Gone.md (not in the vault), so its
/// double-click opens the Locate picker instead of opening anything; choosing Welcome.md
/// rewrites the card with its subpath preserved (the externally-renamed case). The saved
/// copy carries both facts.
#[test]
fn canvas_broken_card_locates_its_file() {
    if !scenario_in_shard("canvas-locate") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-locate");
    run_scenario(
        "canvas-locate",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   card located b Gone.md -> Welcome.md",
            "canvas   saved Board.canvas",
        ],
        &["locate-picker.png", "locate-done.png"],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas (D340)");
    assert!(
        saved.contains("\"file\": \"Welcome.md\""),
        "the located path reached disk: {saved:?}"
    );
    assert!(
        saved.contains("\"subpath\": \"#Head\""),
        "the subpath survived the locate: {saved:?}"
    );
    assert!(
        !saved.contains("Gone.md"),
        "the broken path is gone from disk: {saved:?}"
    );
}

/// Canvas C5a (D332) + C5b (D333): the seeded Embed.md embeds Board.canvas at |480 — the note
/// draws the fitted miniature, the caret on the embed line restores the raw text, and the
/// missing-board line below it shows its placeholder (there is no app-log marker for an embed
/// build, so those three captures are the evidence, D138). The gestures then prove the C5b
/// half by their log lines: a double-click on the miniature's file card opens Welcome.md in
/// its own tab (`click_file`, the tree dispatch), ctrl+wheel zooms inside the rectangle, and
/// a drag pans — none of it edits or scrolls the note underneath.
#[test]
fn canvas_embed_draws_a_miniature_in_the_note() {
    if !scenario_in_shard("canvas-embed") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "canvas-embed",
        &[
            "group-background ready attachments/bg-photo.png",
            "canvas-embed double-click opens Welcome.md",
            "click    file Welcome.md",
            "canvas-embed double-click opens link example.com",
            "link     opened externally example.com",
            "canvas-embed zoom",
            "canvas-embed panned",
        ],
        &[
            "embed-open.png",
            "embed-raw-on-caret.png",
            "embed-miniature-again.png",
            "embed-welcome-opened.png",
            "embed-link-opened.png",
            "embed-zoom-shown.png",
            "embed-pan-shown.png",
        ],
    );
}

/// Sub-1.0 fitted rendering measurement (D345): the seeded ~4000x2000 board opens fitted far
/// below 100 % in the full tab (20 % in the measured capture — every text card's face builds,
/// logged per card) and draws again as a |480 miniature in Embed.md, reached by tree click.
/// Existence/log class only: the captures are the integrator's eyeball evidence (dots absent
/// below the 0.25 spacing cutoff, floored edges solid on both surfaces, face text present but
/// illegible at fit), recorded in D345 — no pixel or disk assert.
#[test]
fn canvas_fitted_board_opens_below_full_zoom_in_tab_and_embed() {
    if !scenario_in_shard("canvas-fitted") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "canvas-fitted",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   card face updated t0",
            "canvas   card face updated t29",
            "click    file Embed.md",
        ],
        &[
            "fitted-board-open.png",
            "fitted-tab-shown.png",
            "fitted-embed-shown.png",
        ],
    );
}

/// Pan/zoom slice 2: pan and zoom gestures move the camera only. The scenario wheels over
/// faced card `a` and over the open editor panel (neither may zoom), space-drags and
/// middle-drags the board (one `canvas   panned` each), ctrl-wheels over the faceless file
/// card `b` and presses ctrl+equal (each `canvas   zoom ...%`), then plain-wheels to pan.
/// The board is clean throughout, so both ctrl+s steps log nothing-to-save and the copy the
/// harness keeps is the seeded file — acceptable for the disk assert below, which is the point:
/// node rects on disk are the seeds, so no gesture wrote the document (P2). Anchors are
/// fixed D247 anchors in `scripts/x11_capture.py`; the run asserts the app log marker and
/// screenshot frames, so a miss is a harness change, not an unmeasured estimate.
#[test]
fn canvas_pan_and_zoom_leave_the_document_unchanged() {
    if !scenario_in_shard("canvas-wheel") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-wheel");
    run_scenario(
        "canvas-wheel",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   zoom ",
            "canvas   panned",
        ],
        &[
            "face-wheel.png",
            "card-editor-open.png",
            "panel-wheel.png",
            "wheel-zoom.png",
            "keyboard-zoom.png",
            "middle-pan.png",
            "wheel-pan.png",
        ],
    );
    let logs = scenario_logs("canvas-wheel");
    // The wheel-over-face and wheel-over-panel steps run before the first ctrl+s (the
    // nothing-to-save split): no zoom may be logged before it. After it, the ctrl+wheel
    // zoom and the ctrl+equal zoom both log, and both drags log their one pan line.
    let (before_save, after_save) = logs
        .split_once("nothing to save")
        .expect("the clean ctrl+s step must log nothing to save");
    assert!(
        !before_save.contains("canvas   zoom"),
        "a wheel over the faced card or the open panel zoomed the board: {before_save:?}"
    );
    assert!(
        after_save.matches("canvas   zoom ").count() >= 2,
        "ctrl+wheel and ctrl+equal must each log a zoom: {after_save:?}"
    );
    assert!(
        logs.matches("canvas   panned").count() >= 2,
        "space-drag and middle-drag must each log one pan: {logs:?}"
    );
    // Disk: the saved copy's node rects are the seeds (string-scan, the canvas-file
    // pattern above: each node's segment runs to the next `"id":` or the document end).
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas");
    let field = |id: &str, key: &str| -> i64 {
        // The copy may be the compact seed (board never went dirty, so nothing was
        // rewritten) or the app's pretty writer — tolerate both spacings.
        let at = saved
            .find(&format!("\"id\":\"{id}\""))
            .or_else(|| saved.find(&format!("\"id\": \"{id}\"")))
            .unwrap_or_else(|| panic!("node {id} must be in the saved Board.canvas"));
        let segment = &saved[at..];
        let segment = &segment[..segment[1..]
            .find("\"id\":")
            .map_or(segment.len(), |e| e + 1)];
        let needle = format!("\"{key}\":");
        let at = segment
            .find(&needle)
            .unwrap_or_else(|| panic!("node {id} must carry a {key} field"));
        let rest = segment[at + needle.len()..].trim_start();
        let negative = rest.starts_with('-');
        let digits: String = rest
            .trim_start_matches('-')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let magnitude: i64 = digits.parse().expect("a numeric field value");
        if negative { -magnitude } else { magnitude }
    };
    for (id, x, y, w, h) in [
        ("a", 80, 80, 200, 90),
        ("b", 360, 80, 200, 120),
        ("c", 220, 240, 220, 90),
    ] {
        assert_eq!(
            (
                field(id, "x"),
                field(id, "y"),
                field(id, "width"),
                field(id, "height")
            ),
            (x, y, w, h),
            "pan/zoom must not write node {id}'s rect: {saved:?}"
        );
    }
    assert!(
        saved.contains("\"First card\"") && saved.contains("\"Second card\""),
        "pan/zoom must not rewrite card texts: {saved:?}"
    );
}

/// Pan/zoom slice 3: at 125 % zoom (one ctrl+equal, `canvas   zoom 125%`), the selected
/// text card's SE handle resizes it and a centre drag moves it, the file card moves and
/// resizes the same way (D6 generalisation), and a group drag carries card `a` — whose centre
/// is inside the group — while `b` and `c` (centres outside) stay. Every gesture's screen
/// distance divides by 1.25 into board pixels, read back from the saved copy: `a` x340 y220
/// (its +200/+125 screen drag, then the group carry's +100/+40) w280 h130 (the +100/+50
/// handle drag), `b` x380 (its +25 screen
/// drag) w240 h140 (its +50/+25 handle drag), `c` untouched, `g` moved by its (+125,+50)
/// screen drag. The resize runs before the card drag in the scenario: dragged first, `a`'s SE
/// corner would sit under `c`. Anchors are fixed D247 constants in the harness; the run
/// asserts the log markers and `card-selected.png` for a miss.
#[test]
fn canvas_zoomed_drag_and_resize_write_board_pixels() {
    if !scenario_in_shard("canvas-viewport") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-viewport");
    run_scenario(
        "canvas-viewport",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   zoom 125%",
            "canvas   card moved",
            "canvas   card resized a",
            "canvas   card resized b",
            "canvas   saved Board.canvas",
        ],
        &[
            "viewport-board-open.png",
            "viewport-zoomed.png",
            "card-selected.png",
            "card-resized.png",
            "card-dragged.png",
            "file-dragged.png",
            "file-resized.png",
            "group-dragged.png",
        ],
    );
    // Disk: the spacing-tolerant string scan the canvas-wheel test uses (the copy is the
    // app's pretty writer here — the board went dirty and ctrl+s wrote it — but the scan
    // tolerates the compact seed spacing either way).
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas");
    let field = |id: &str, key: &str| -> i64 {
        let at = saved
            .find(&format!("\"id\":\"{id}\""))
            .or_else(|| saved.find(&format!("\"id\": \"{id}\"")))
            .unwrap_or_else(|| panic!("node {id} must be in the saved Board.canvas"));
        let segment = &saved[at..];
        let segment = &segment[..segment[1..]
            .find("\"id\":")
            .map_or(segment.len(), |e| e + 1)];
        let needle = format!("\"{key}\":");
        let at = segment
            .find(&needle)
            .unwrap_or_else(|| panic!("node {id} must carry a {key} field"));
        let rest = segment[at + needle.len()..].trim_start();
        let negative = rest.starts_with('-');
        let digits: String = rest
            .trim_start_matches('-')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let magnitude: i64 = digits.parse().expect("a numeric field value");
        if negative { -magnitude } else { magnitude }
    };
    for (id, x, y, w, h) in [
        ("a", 340, 220, 280, 130),
        ("b", 380, 80, 240, 140),
        ("c", 220, 240, 220, 90),
        ("g", 190, 130, 320, 190),
    ] {
        assert_eq!(
            (
                field(id, "x"),
                field(id, "y"),
                field(id, "width"),
                field(id, "height")
            ),
            (x, y, w, h),
            "the zoomed drag/resize must write node {id}'s rect in board pixels: {saved:?}"
        );
    }
}

/// Interactive rendered faces: the markdown card's task checkbox flips through the face
/// (one board undo step, no editor opens), its [[Welcome]] link follows vault-wide to the
/// note, typing after a face press goes nowhere (no caret), the tall card scrolls inside
/// its border, and the rg-chart card draws. The harness copies the saved FaceProof.canvas
/// out (D292 pattern): the `face` node must show `- [x] task one` and no `zzz`, and the
/// `tall`/`block` node texts must be byte-identical to the seed — a face writes nothing
/// but the one flipped checkbox character (P2). Anchors are fixed D247 anchor estimates in
/// `scripts/x11_capture.py`; fix them from this run's screenshots before trusting a miss.
#[test]
fn canvas_face_is_interactive() {
    if !scenario_in_shard("canvas-face") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-face");
    run_scenario(
        "canvas-face",
        &[
            "canvas   card face updated face",
            "canvas   card face checkbox toggled face",
            "link     opened externally example.com",
            "canvas   card face followed wiki-link Welcome",
            "canvas   saved FaceProof.canvas",
        ],
        &[
            "face-board-open.png",
            "face-pressed.png",
            "face-typed.png",
            "face-tall-scrolled.png",
            "face-checkbox.png",
            "face-web.png",
            "face-web-opened.png",
            "face-wiki.png",
            "face-wiki-opened.png",
            "face-board-reopened.png",
            "face-board-back.png",
            "face-saved.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-FaceProof.canvas"))
        .expect("the harness must copy out the saved FaceProof.canvas (D292)");
    // The one write a face may make: the checkbox flip, as one board undo step.
    assert!(
        saved.contains("- [x] task one"),
        "the face checkbox toggle must reach disk flipped: {saved:?}"
    );
    assert!(
        !saved.contains("- [ ] task one"),
        "the untoggled checkbox must not survive: {saved:?}"
    );
    // A face press takes no caret: the typed probe went nowhere.
    assert!(
        !saved.contains("zzz"),
        "typed text after a face press must not be inserted anywhere: {saved:?}"
    );
    // Everything else round-trips byte-identical: the tall card's 30 lines and the
    // rg-chart fence are exactly as seeded (JSON escapes included).
    assert!(
        saved.contains("tall line 01") && saved.contains("tall line 30"),
        "the tall card text must be unchanged by scrolling: {saved:?}"
    );
    assert!(
        saved.contains("```rg-chart\\ntype: bar"),
        "the block card's fence must be unchanged (no parse-and-reserialize): {saved:?}"
    );
    assert!(
        saved.contains("[[Welcome]]") && saved.contains("https://example.com"),
        "following/blocking links must not rewrite the card text: {saved:?}"
    );
}

/// Canvas C3 edges: connect two cards (the created edge carries the geometrically derived
/// sides), click the new edge at its midpoint to select it, double-click it open, type a
/// label, set preset colour 2 then a hex colour, toggle both ends, Done commits the label;
/// then select the seeded e1 and delete it with the Delete key. The harness copies the
/// saved Board.canvas out: the surviving edge must carry label, hex colour, both sides and
/// both ends on disk, e1 must be gone, and the unknown node with its edge must round-trip.
/// Anchors are fixed D247 constants in `scripts/x11_capture.py`; the run asserts the log
/// markers and screenshots (popover-open for the controls).
#[test]
fn canvas_edge_label_colour_sides_and_delete() {
    if !scenario_in_shard("canvas-edges") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-edges");
    run_scenario(
        "canvas-edges",
        &[
            "canvas   opened the board Board.canvas",
            "canvas   link started",
            "canvas   arrow added",
            "canvas   edge selected edge-3",
            "canvas   edge editing edge-3",
            "canvas   edge colour set edge-3 2",
            "canvas   edge colour set edge-3 #12ab34",
            "canvas   edge end to none edge-3",
            "canvas   edge end from arrow edge-3",
            "canvas   edge label updated edge-3",
            "canvas   edge selected e1",
            "canvas   edge deleted e1",
            "canvas   saved Board.canvas",
        ],
        &[
            "edges-board-open.png",
            "edge-created.png",
            "edge-selected.png",
            "edge-popover-open.png",
            "label-typed.png",
            "colour-preset.png",
            "hex-applied.png",
            "to-end-toggled.png",
            "from-end-toggled.png",
            "edge-done.png",
            "edge-e1-selected.png",
            "edge-deleted.png",
            "edges-saved-on-disk.png",
        ],
    );
    let saved = std::fs::read_to_string(out.join("saved-Board.canvas"))
        .expect("the harness must copy out the saved Board.canvas");
    // The created edge's segment (string scan, the canvas-wheel pattern): from its id to
    // the next id or the document end, spacing-tolerant for pretty or compact writers.
    let segment = |id: &str| -> String {
        let at = saved
            .find(&format!("\"id\":\"{id}\""))
            .or_else(|| saved.find(&format!("\"id\": \"{id}\"")))
            .unwrap_or_else(|| panic!("edge {id} must be in the saved Board.canvas"));
        let rest = &saved[at..];
        let end = rest[1..].find("\"id\":").map_or(rest.len(), |e| e + 1);
        rest[..end].to_string()
    };
    let created = segment("edge-3");
    for needle in [
        "\"fromNode\": \"a\"",
        "\"toNode\": \"b\"",
        "\"fromSide\": \"right\"",
        "\"toSide\": \"left\"",
        "\"fromEnd\": \"arrow\"",
        "\"toEnd\": \"none\"",
        "\"color\": \"#12ab34\"",
        "\"label\": \"Via edge\"",
    ] {
        assert!(
            created.contains(needle),
            "the created edge must carry {needle} on disk: {created:?}"
        );
    }
    assert!(
        !saved.contains("\"id\": \"e1\"") && !saved.contains("\"id\":\"e1\""),
        "the Delete key took e1 out of the saved board: {saved:?}"
    );
    // The unknown node and the edge into it round-trip untouched.
    let unknown = segment("u");
    assert!(
        unknown.contains("future-thing") && unknown.contains("kept raw"),
        "the unknown node must survive the save raw: {unknown:?}"
    );
    assert!(
        saved.contains("\"id\": \"e3\"") && saved.contains("\"toNode\": \"u\""),
        "the edge to the unknown node must survive: {saved:?}"
    );
}

/// Canvas C4 (creation and the picker): the Canvas command asks for a name and creates the
/// board atomically at the vault root; a colliding name is refused inline (prompt stays) and a
/// corrected name creates; the toolbar zoom group runs; Add file card places Welcome.md at the
/// visible centre, a tree-row drag drops a second Welcome.md at the pointer (overlap allowed),
/// and double-clicking the dragged file card opens Welcome.md through `click_file`. The harness
/// copies both created boards out (D292 pattern): Canvas.canvas must be the empty board the
/// create wrote, and Created board.canvas must carry both file cards at the derived board
/// rects. Anchors are fixed D247 constants in `scripts/x11_capture.py`; the run asserts the
/// log markers and screenshots (create-prompt, created-board-open, file-card-added).
#[test]
fn canvas_creation_prompt_picker_drag_and_file_open() {
    if !scenario_in_shard("canvas-create") {
        return;
    }
    let _turn = take_turn();
    let out = out_dir().with_file_name("x11-screenshots-canvas-create");
    run_scenario(
        "canvas-create",
        &[
            "canvas   created Canvas.canvas",
            "canvas   opened the board Canvas.canvas",
            "canvas   creation refused Canvas.canvas: already exists",
            "canvas   created Created board.canvas",
            "canvas   opened the board Created board.canvas",
            "canvas   zoom 125%",
            "canvas   zoom 100%",
            "canvas   fit zoom 100%",
            "canvas   card added card-1 Welcome.md",
            "canvas   card added card-2 Welcome.md",
            "canvas   saved Created board.canvas",
            "click    file Welcome.md",
        ],
        &[
            "create-prompt.png",
            "create-collision-shown.png",
            "created-board-open.png",
            "file-card-added.png",
            "welcome-opened.png",
        ],
    );
    // The first create wrote exactly the empty board, and the refusal never touched it.
    let first = std::fs::read_to_string(out.join("saved-Canvas.canvas"))
        .expect("the harness must copy out the created Canvas.canvas (C4)");
    assert!(
        first.contains("\"nodes\": []") && first.contains("\"edges\": []"),
        "the atomic create wrote the empty board and the collision refusal left it: {first:?}"
    );
    // Disk: the spacing-tolerant field scan the canvas-viewport test uses, over both file
    // cards. card-1 is the picker's (visible centre of a 1396x874 surface at the identity
    // view, less half the 150x70 default frame -> (623, 402)); card-2 is the tree drop at
    // board-local (338, 265) — the pointer (600, 443) less the surface origin (262, 177.375),
    // rounded down by the board's integer placement.
    let saved = std::fs::read_to_string(out.join("saved-Created board.canvas"))
        .expect("the harness must copy out the saved Created board.canvas (C4)");
    let field = |id: &str, key: &str| -> i64 {
        let at = saved
            .find(&format!("\"id\":\"{id}\""))
            .or_else(|| saved.find(&format!("\"id\": \"{id}\"")))
            .unwrap_or_else(|| panic!("node {id} must be in the saved Created board.canvas"));
        let segment = &saved[at..];
        let segment = &segment[..segment[1..]
            .find("\"id\":")
            .map_or(segment.len(), |e| e + 1)];
        let needle = format!("\"{key}\":");
        let at = segment
            .find(&needle)
            .unwrap_or_else(|| panic!("node {id} must carry a {key} field"));
        let rest = segment[at + needle.len()..].trim_start();
        let negative = rest.starts_with('-');
        let digits: String = rest
            .trim_start_matches('-')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let magnitude: i64 = digits.parse().expect("a numeric field value");
        if negative { -magnitude } else { magnitude }
    };
    for (id, x, y) in [("card-1", 623, 402), ("card-2", 338, 265)] {
        assert_eq!(
            (field(id, "x"), field(id, "y")),
            (x, y),
            "file card {id} must land at its derived board point: {saved:?}"
        );
        assert_eq!(
            (field(id, "width"), field(id, "height")),
            (150, 70),
            "file card {id} takes the default frame: {saved:?}"
        );
    }
    assert_eq!(
        saved.matches("\"file\": \"Welcome.md\"").count()
            + saved.matches("\"file\":\"Welcome.md\"").count(),
        2,
        "both cards point at Welcome.md (duplicates allowed): {saved:?}"
    );
}

#[test]
fn template_new_note_is_clickable() {
    if !scenario_in_shard("templates") {
        return;
    }
    let _turn = take_turn();
    run_scenario("templates", &["created a note from"], &["note-created.png"]);
}

#[test]
fn trash_purge_is_clickable() {
    if !scenario_in_shard("trash") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "trash",
        &["delete forever armed", "permanently deleted a note"],
        &["delete-asked.png", "purged.png"],
    );
}

/// PDF highlight removal and the tab's Close button are reachable by mouse (GUI audit).
#[test]
fn pdf_highlight_removal_and_close_are_clickable() {
    if !scenario_in_shard("pdf-tools") {
        return;
    }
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

/// Folder right-click -> New: every standalone filetype is created inside the clicked folder
/// through the real flyout, not beside the active note, and opens in its own viewer or editor.
#[test]
fn folder_new_submenu_creates_every_filetype_in_the_clicked_folder() {
    if !scenario_in_shard("folder-new-menu") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "folder-new-menu",
        &[
            "tree folder menu notes",
            "click    file menu tree.menu.new",
            "click    file menu tree.menu.new_base",
            "base     created notes/Untitled.base",
            "base     opened notes/Untitled.base",
            "click    file menu menu.new_mermaid",
            "file     created notes/Untitled.mermaid (Mermaid diagram)",
            "opened the Mermaid editor",
            "click    file menu menu.new_drawio",
            "file     created notes/Untitled.drawio (draw.io drawing)",
            "opened the draw.io editor",
            "click    file menu menu.new_excalidraw",
            "file     created notes/Untitled.excalidraw (Excalidraw drawing)",
            "opened the Excalidraw editor",
            "click    file menu menu.new_pdf",
            "file     created notes/Untitled.pdf (PDF)",
            "click    file menu menu.new_json",
            "file     created notes/Untitled.json (JSON file)",
            "notes/Untitled.json",
            "click    file menu menu.new_txt",
            "file     created notes/Untitled.txt (text file)",
            "notes/Untitled.txt",
            "click    file menu menu.canvas_new",
            "canvas   created notes/Canvas.canvas",
            "canvas   opened the board notes/Canvas.canvas",
        ],
        &[
            "folder-parent-base-open.png",
            "folder-new-base-done.png",
            "folder-new-txt-opened.png",
            "folder-new-canvas-opened.png",
        ],
    );
}

/// File -> New standalone files: every type creates a valid starter file and opens it in its own
/// viewer or editor.
#[test]
fn file_new_standalone_rows_create_and_open_their_files() {
    if !scenario_in_shard("new-files") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "new-files",
        &[
            "menu item menu.new_mermaid",
            "Untitled.mermaid (Mermaid diagram)",
            "opened the Mermaid editor",
            "menu item menu.new_drawio",
            "Untitled.drawio (draw.io drawing)",
            "opened the draw.io editor",
            "menu item menu.new_excalidraw",
            "Untitled.excalidraw (Excalidraw drawing)",
            "opened the Excalidraw editor",
            "menu item menu.new_pdf",
            "Untitled.pdf (PDF)",
            "menu item menu.new_json",
            "Untitled.json (JSON file)",
            "menu item menu.new_txt",
            "Untitled.txt (text file)",
        ],
        &[
            "new-pdf-opened.png",
            "new-json-opened.png",
            "new-txt-opened.png",
        ],
    );
}

/// File -> Save as: the inline bar cancels untouched, then saves a copy and follows it.
#[test]
fn file_save_as_bar_cancels_and_writes_a_copy() {
    if !scenario_in_shard("save-as") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "save-as",
        &[
            "menu item menu.save_as",
            "save     save as bar opened",
            "save     save as cancelled",
            "save     save as blocks/Rich blocks.md -> blocks/Copy.md",
        ],
        &["save-as-bar.png", "save-as-bar-2.png", "save-as-go.png"],
    );
}

/// D360: every File and Edit row the other scenarios leave out, through the real menus.
#[test]
fn file_and_edit_menu_rows_run_their_commands() {
    if !scenario_in_shard("menu-file-edit") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "menu-file-edit",
        &[
            "menu item menu.new_note",
            "menu item menu.undo",
            "menu item menu.redo",
            "menu item menu.select_all",
            "menu item menu.copy",
            "menu item menu.cut",
            "menu item menu.paste",
            "menu item menu.command_palette",
            "menu item menu.quick_open",
            "menu item menu.back",
            "trail    Back to ",
            "menu item menu.forward",
            "trail    Forward to ",
            "menu item menu.reopen_tab",
            "menu item menu.new_folder",
            "folder   cancelled",
            "folder   created Drafts",
            "menu item menu.quit",
            "command  quit",
        ],
        &["pasted.png", "went-back.png", "folder-bar.png"],
    );
    let out = out_dir().with_file_name("x11-screenshots-menu-file-edit");
    let read = |name: &str| std::fs::read(out.join(name)).expect("a capture");
    assert_ne!(read("typed-saved.png"), read("undone.png"), "undo");
    assert_ne!(read("undone.png"), read("redone.png"), "redo");
    assert_ne!(read("cut-done.png"), read("pasted.png"), "paste");
}

/// D360: the right-click menus of the tree and the tabs, the rename and folder bars, the trash
/// question and the two buttons over the tree.
#[test]
fn tree_and_tab_menus_open_and_run_their_rows() {
    if !scenario_in_shard("tree-menu") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "tree-menu",
        &[
            "tree file menu README.md",
            "click    file menu ",
            "rename   cancelled",
            "rename   README.md -> Read first.md",
            "tree folder menu notes",
            "empty space menu",
            "tree     all folders closed, 1 were open",
            "prompt   chose ",
            "click    files sort",
            "tree     files ordered by name-down",
            "tree     files ordered by newest",
            "click    files new folder",
            "click    files new note",
            "tab menu",
        ],
        &[
            "file-menu-open.png",
            "folder-asked.png",
            "sort-menu-open.png",
            "tab-menu-open.png",
        ],
    );
}

/// D360: links, headings and tags are offered while they are typed, and the choice is written.
#[test]
fn links_headings_and_tags_are_completed_while_typed() {
    if !scenario_in_shard("autocomplete") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "autocomplete",
        &[
            "complete Note: Tables",
            "complete Heading(\"Tables\"): Alignment",
            "complete closed",
            "click    completion row",
            "saved Welcome.md",
        ],
        &["link-offered.png", "heading-offered.png", "tag-offered.png"],
    );
}

/// D360: a click on a link to nothing makes the note, and a click below its text writes there. That click
/// used to take the keyboard from the note, so the words typed next were lost.
#[test]
fn a_link_makes_its_note_and_a_click_below_the_text_writes() {
    if !scenario_in_shard("note-clicks") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "note-clicks",
        &[
            "note     created Brand new.md from a link",
            "click    beside the text",
            "saved Brand new.md",
        ],
        &["note-made.png", "text-on-disk.png"],
    );
}

/// D360: a formula in a note is drawn, a click opens it in the formula editor, what is typed there is written as
/// LaTeX, and Cancel writes nothing.
#[test]
fn formulas_are_drawn_edited_and_made_in_the_formula_editor() {
    if !scenario_in_shard("formula") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "formula",
        &[
            "math     drawn 1 formulas",
            "formula  opened existing inline visual",
            "formula  written inline E = mc^2 + 1",
            "formula  opened new",
            "formula  kind inline",
            "formula  kind block",
            "formula  written block",
            "formula  cancelled",
        ],
        &[
            "drawn-shot.png",
            "opened-shot.png",
            "new-shot.png",
            "end-shot.png",
        ],
    );
}

/// D360: the caret is scrolled to in a long note, by Ctrl+End and by undo.
#[test]
fn the_end_of_a_note_and_an_undone_change_are_scrolled_into_view() {
    if !scenario_in_shard("caret-follow") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "caret-follow",
        &[
            "scroll   to the caret, line 121",
            "scroll   to the caret, line 1\n",
        ],
        &["end-shot.png", "undo-shot.png"],
    );
}

/// D360: fold all, unfold all, and the row Tab adds after the last cell of a table.
#[test]
fn headings_and_lists_fold_and_tab_adds_a_table_row() {
    if !scenario_in_shard("folding") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "folding",
        &[
            "menu item menu.fold_all",
            "fold     all: 3 folded",
            "menu item menu.unfold_all",
            "fold     all: 0 folded",
        ],
        &["folded-shot.png", "unfolded-shot.png", "row-shot.png"],
    );
}

/// D360: the folders of a vault, and stepping between daily notes.
#[test]
fn vault_folders_are_checked_saved_and_used_at_once() {
    if !scenario_in_shard("folders") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "folders",
        &[
            "settings folders not saved",
            "settings key ignored ctrl-p",
            "click    settings folders apply",
            "settings folders saved: daily \"Daily\"",
            "added files \"media/new\"",
            "menu item menu.previous_daily",
            "daily    opened Daily/2026-10-23.md",
            "menu item menu.next_daily",
            "daily    no note Next",
            "daily    opened Daily/2026-12",
            "paste    added media/new/Pasted picture",
        ],
        &["refused-shot.png", "saved-shot.png", "picture-shot.png"],
    );
}

/// E23: the underline, the replacement, "Add to dictionary", the menu below the text and the setting.
#[test]
fn spelling_is_underlined_replaced_learnt_and_turned_off() {
    if !scenario_in_shard("spelling") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "spelling",
        &[
            "spelling dictionary en_US",
            "spelling 1 unknown words",
            "spelling added a word to the dictionary",
            "click    menu beside the text",
            "settings spelling off",
            "spelling no dictionary in use",
        ],
        &["word-menu.png", "editor-page-shot.png"],
    );
}

/// D360: a command that opens nothing, run from the palette on a tab without a note, left no element with
/// the keyboard, and every shortcut was dead until the next click.
#[test]
fn keys_work_after_a_palette_command_that_opens_nothing() {
    if !scenario_in_shard("keys-after-palette") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "keys-after-palette",
        &[
            "focus    nothing had the keyboard; the tab took it back",
            "overlay  opened Switch",
        ],
        &["switcher-open.png"],
    );
}

/// D360: a picture and a file on the system clipboard are copied into the vault and linked.
#[test]
fn a_pasted_picture_and_file_go_into_the_vault() {
    if !scenario_in_shard("paste-files") {
        return;
    }
    let _turn = take_turn();
    run_scenario(
        "paste-files",
        &[
            "paste    added attachments/Pasted picture ",
            "paste    added attachments/README.md",
            "saved Welcome.md",
        ],
        &["picture-shown.png", "paste-saved.png"],
    );
}
