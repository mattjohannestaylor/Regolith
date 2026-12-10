//! Heading folds and callout states per note, kept in `.regolith/state.toml` (REQ-ED-13, D92). The fold state never lives in the note, so a
//! fold never edits a note the user did not edit (INV-NOWRITE).
//!
//! Older route: before the window used the workspace `Session` (D101) it read and wrote the layout file itself, with
//! the workspace's TOML functions. The window now stores folds through the session's layout; this module stays for
//! its own tests. Two rules kept other data safe:
//! - A file that exists but does not read is never overwritten. It may hold another version's data, so the save
//!   reports the error and writes nothing.
//! - Unchanged folds write nothing, so the file does not churn.
//!
//! A write goes to a temporary file that is then renamed over `state.toml`, so a crash leaves the old file whole.
//! Keys and tables that this version does not know are dropped on rewrite. That is the cost of a rewrite, and the
//! file is written only by this application.
//!
//! Canvas board viewports (pan/zoom slice 1, D1) live beside the folds in the same
//! `.regolith/` directory but in their own file, `canvas-viewports.toml`: the layout in
//! `state.toml` is the session's (`VaultLayout` in the workspace crate, rewritten whole
//! on every layout save), so a section this file added there would be dropped by the
//! next layout write. A dedicated file has exactly one writer — this module — and a
//! viewport is app state like a fold: it never enters the `.canvas` document it
//! describes, so looking at a board never dirties it.

use std::path::Path;

use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_workspace::{CalloutFold, VaultLayout, layout_from_toml, layout_to_toml};

const STATE_DIR: &str = ".regolith";
const STATE_FILE: &str = "state.toml";
const CANVAS_VIEW_FILE: &str = "canvas-viewports.toml";

/// The fold state of one note: the folded headings and the callout states the user set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteFoldState {
    /// The folded headings, by their trimmed line text.
    pub headings: Vec<String>,
    /// The callout states, by callout key (D92).
    pub callouts: Vec<CalloutFold>,
}

fn read_layout(root: &Path) -> Result<VaultLayout, String> {
    match std::fs::read_to_string(root.join(STATE_DIR).join(STATE_FILE)) {
        Ok(text) => layout_from_toml(&text).map_err(|e| format!("{e:?}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(VaultLayout::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn state_of(layout: &VaultLayout, note: &VaultPath) -> NoteFoldState {
    NoteFoldState {
        headings: layout.folded_headings(note).to_vec(),
        callouts: layout.callout_folds(note).to_vec(),
    }
}

/// The fold state of `note`, or none when the file is absent or cannot be read. A reader that fails must not stop
/// the note from opening, so the error is not returned here.
pub fn load_folds(root: &Path, note: &VaultPath) -> NoteFoldState {
    read_layout(root)
        .map(|layout| state_of(&layout, note))
        .unwrap_or_default()
}

/// Store `state` as the fold state of `note`. Returns the reason when nothing could be written, so the caller can
/// tell the user. A file that cannot be read is left as it is.
pub fn save_folds(root: &Path, note: &VaultPath, state: NoteFoldState) -> Result<(), String> {
    let mut layout = read_layout(root)?;
    let before = state_of(&layout, note);
    layout.set_folded_headings(note, state.headings);
    layout.set_callout_folds(note, state.callouts);
    if state_of(&layout, note) == before {
        return Ok(());
    }
    let dir = root.join(STATE_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{STATE_FILE}.tmp"));
    std::fs::write(&tmp, layout_to_toml(&layout)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(STATE_FILE)).map_err(|e| e.to_string())
}

/// One board's remembered camera (D1): the same numbers the window's viewport holds,
/// kept here as plain data because this module compiles without the window. The window
/// converts to and from its own viewport type and sanitises on the way back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasViewState {
    /// Board-local screen pixels the board is moved right.
    pub pan_x: f32,
    /// Board-local screen pixels the board is moved down.
    pub pan_y: f32,
    /// Board pixels per screen pixel; 1.0 is 100 %.
    pub scale: f32,
}

fn canvas_view_path(root: &Path) -> std::path::PathBuf {
    root.join(STATE_DIR).join(CANVAS_VIEW_FILE)
}

/// Quote a string the way the layout writer does (`crates/workspace/src/layout.rs`):
/// double quotes with `\"`, `\\` and `\n` escapes, so a path survives its own line.
fn quote_value(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn unquote_value(v: &str) -> Result<String, String> {
    let v = v.trim();
    let inner = v
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .ok_or_else(|| format!("a string was expected, found {v}"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(match chars.next() {
                Some('n') => '\n',
                Some('"') => '"',
                Some('\\') => '\\',
                _ => return Err("unknown escape".to_string()),
            });
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// Write the viewport entries as TOML (the flat subset this module reads back). The
/// same entries always give the same text, in the order given.
pub fn canvas_viewports_to_toml(entries: &[(VaultPath, CanvasViewState)]) -> String {
    let mut out = String::from("# Regolith canvas viewports. Written by the application.\n");
    for (path, view) in entries {
        out.push_str("\n[[viewport]]\n");
        out.push_str(&format!("path = {}\n", quote_value(path.as_str())));
        out.push_str(&format!("pan_x = {:?}\n", view.pan_x));
        out.push_str(&format!("pan_y = {:?}\n", view.pan_y));
        out.push_str(&format!("scale = {:?}\n", view.scale));
    }
    out
}

/// Read viewport entries back. Unknown keys and sections are ignored, so a newer file
/// still loads; a recognized key with a bad value, a section with no path, or a
/// non-finite or non-positive scale is an error the caller treats as "no store"
/// (fit-on-open) rather than a partial read.
pub fn canvas_viewports_from_toml(text: &str) -> Result<Vec<(VaultPath, CanvasViewState)>, String> {
    #[derive(Default)]
    struct Raw {
        path: Option<String>,
        pan_x: f32,
        pan_y: f32,
        scale: f32,
    }
    let mut raws: Vec<Raw> = Vec::new();
    let mut in_viewport = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            // A section header is exactly `[[name]]`; anything else bracketed is
            // damaged text, which the caller treats as "no store" on read — and as
            // never-overwrite on write, so a corrupt file is never silently replaced.
            let well_formed = line.starts_with("[[")
                && line.ends_with("]]")
                && !line.starts_with("[[[")
                && line.len() > 4;
            if !well_formed {
                return Err(format!("cannot read the line {line:?}"));
            }
            in_viewport = line == "[[viewport]]";
            if in_viewport {
                raws.push(Raw::default());
            }
            continue;
        }
        if !in_viewport {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("cannot read the line {line:?}"))?;
        let (key, value) = (key.trim(), value.trim());
        let raw = raws.last_mut().expect("a viewport section is open");
        match key {
            "path" => raw.path = Some(unquote_value(value)?),
            "pan_x" => raw.pan_x = value.parse().map_err(|_| "bad pan_x".to_string())?,
            "pan_y" => raw.pan_y = value.parse().map_err(|_| "bad pan_y".to_string())?,
            "scale" => {
                raw.scale = value.parse().map_err(|_| "bad scale".to_string())?;
            }
            _ => {}
        }
    }
    let mut entries = Vec::new();
    for raw in raws {
        let Some(path) = raw.path else {
            return Err("a viewport needs a path".to_string());
        };
        if !raw.pan_x.is_finite()
            || !raw.pan_y.is_finite()
            || !raw.scale.is_finite()
            || raw.scale <= 0.0
        {
            return Err("a viewport value is not usable".to_string());
        }
        // A section that never named a scale keeps the 0.0 default above, which the
        // positivity check rejects: only a written scale reads back.
        entries.push((
            VaultPath::new(&path).map_err(|e| format!("{e:?}"))?,
            CanvasViewState {
                pan_x: raw.pan_x,
                pan_y: raw.pan_y,
                scale: raw.scale,
            },
        ));
    }
    Ok(entries)
}

fn read_canvas_viewports(root: &Path) -> Result<Vec<(VaultPath, CanvasViewState)>, String> {
    match std::fs::read_to_string(canvas_view_path(root)) {
        Ok(text) => canvas_viewports_from_toml(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Write `text` through a unique temporary file in the same folder, flushed to disk
/// before the rename and (where the platform allows it) the folder synced after it —
/// the synced-write discipline of `themepref::write_atomic`, which is private to its
/// module: a crash cannot leave a half-written store at `path`.
fn write_synced_atomic(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("toml.tmp-{}-{n}", std::process::id()));
    let written = (|| -> Result<(), String> {
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return written;
    }
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(dir_file) = std::fs::File::open(dir)
    {
        let _ = dir_file.sync_all();
    }
    written
}

/// Upsert `entries` into `map` by board path: an existing entry keeps its position and
/// takes the new view, a new board joins at the end. Pure, so the window and the tests
/// share one merge rule.
pub fn upsert_canvas_viewports(
    map: &mut Vec<(VaultPath, CanvasViewState)>,
    entries: &[(VaultPath, CanvasViewState)],
) {
    for (path, view) in entries {
        match map.iter_mut().find(|(p, _)| p == path) {
            Some((_, held)) => *held = *view,
            None => map.push((path.clone(), *view)),
        }
    }
}

/// Move the stored view of board `from` to board `to` (a rename inside the app): the
/// entry follows its board, in place. `false` — no change — when `from` has no entry.
/// Pure; the caller persists the result.
pub fn migrate_canvas_viewport_in(
    map: &mut Vec<(VaultPath, CanvasViewState)>,
    from: &VaultPath,
    to: &VaultPath,
) -> bool {
    let Some(index) = map.iter().position(|(p, _)| p == from) else {
        return false;
    };
    let (_, view) = map[index].clone();
    if let Some((_, held)) = map.iter_mut().find(|(p, _)| p == to) {
        *held = view;
        map.retain(|(p, _)| p != from);
    } else {
        map[index] = (to.clone(), view);
    }
    true
}

/// The remembered view of `board`, or `None` when the store is absent, holds no entry
/// for it, or cannot be read: a reader that fails must not stop the board from opening
/// (it fits on open instead), so the error is not returned here.
pub fn load_canvas_viewport(root: &Path, board: &VaultPath) -> Option<CanvasViewState> {
    read_canvas_viewports(root)
        .ok()?
        .into_iter()
        .find(|(p, _)| p == board)
        .map(|(_, view)| view)
}

/// Store `entries` (the boards the window currently shows, say) merged into the
/// per-vault store. Entries for boards whose files no longer exist under `root` are
/// pruned on the way — the lazy half of delete handling, since no board-delete path
/// exists in the app yet. Unchanged stores write nothing, and a file that cannot be
/// read is never overwritten (the folds' rule).
pub fn save_canvas_viewports(
    root: &Path,
    entries: &[(VaultPath, CanvasViewState)],
) -> Result<(), String> {
    let mut map = read_canvas_viewports(root)?;
    let before = map.clone();
    upsert_canvas_viewports(&mut map, entries);
    map.retain(|(path, _)| root.join(path.as_str()).exists());
    if map == before {
        return Ok(());
    }
    write_synced_atomic(&canvas_view_path(root), &canvas_viewports_to_toml(&map))
}

/// Move board `from`'s stored view to `to` on disk (the rename path calling this after
/// the session rename landed). Nothing is written when `from` has no entry.
pub fn rename_canvas_viewport(root: &Path, from: &VaultPath, to: &VaultPath) -> Result<(), String> {
    let mut map = read_canvas_viewports(root)?;
    let before = map.clone();
    if !migrate_canvas_viewport_in(&mut map, from, to) {
        return Ok(());
    }
    if map == before {
        return Ok(());
    }
    write_synced_atomic(&canvas_view_path(root), &canvas_viewports_to_toml(&map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    fn note(p: &str) -> VaultPath {
        VaultPath::new(p).unwrap()
    }

    fn headings(items: &[&str]) -> NoteFoldState {
        NoteFoldState {
            headings: items.iter().map(|s| s.to_string()).collect(),
            callouts: Vec::new(),
        }
    }

    #[test]
    fn folds_are_saved_and_read_back_for_the_right_note() {
        let dir = TempDir::new("foldstore").expect("tempdir");
        let root = dir.path();
        assert_eq!(
            load_folds(root, &note("a.md")),
            NoteFoldState::default(),
            "no file, no folds"
        );
        save_folds(root, &note("a.md"), headings(&["## Intro"])).unwrap();
        save_folds(root, &note("b.md"), headings(&["# Other"])).unwrap();
        assert_eq!(load_folds(root, &note("a.md")), headings(&["## Intro"]));
        assert_eq!(load_folds(root, &note("b.md")), headings(&["# Other"]));
        assert!(
            !root
                .join(STATE_DIR)
                .join(format!("{STATE_FILE}.tmp"))
                .exists(),
            "the temporary file is renamed"
        );
    }

    #[test]
    fn callout_states_are_saved_in_order_and_read_back() {
        let dir = TempDir::new("foldstore_callouts").expect("tempdir");
        let root = dir.path();
        let state = NoteFoldState {
            headings: vec![],
            callouts: vec![
                CalloutFold {
                    key: "> [!NOTE] Tip".to_string(),
                    collapsed: true,
                },
                CalloutFold {
                    key: "> [!WARNING] Careful".to_string(),
                    collapsed: false,
                },
            ],
        };
        save_folds(root, &note("a.md"), state.clone()).unwrap();
        assert_eq!(load_folds(root, &note("a.md")), state);
    }

    #[test]
    fn a_damaged_state_file_is_never_overwritten() {
        let dir = TempDir::new("foldstore_bad").expect("tempdir");
        let root = dir.path();
        std::fs::create_dir_all(root.join(STATE_DIR)).unwrap();
        let bad = "[[[ not the layout format\n";
        std::fs::write(root.join(STATE_DIR).join(STATE_FILE), bad).unwrap();
        assert!(save_folds(root, &note("a.md"), headings(&["## Intro"])).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join(STATE_DIR).join(STATE_FILE)).unwrap(),
            bad
        );
    }

    #[test]
    fn canvas_viewports_round_trip_merge_prune_and_rename() {
        let dir = TempDir::new("foldstore_canvas_view").expect("tempdir");
        let root = dir.path();
        let board = note("boards/Plan.canvas");
        let gone = note("boards/Gone.canvas");
        std::fs::create_dir_all(root.join("boards")).unwrap();
        std::fs::write(root.join("boards/Plan.canvas"), "{}").unwrap();
        let view = CanvasViewState {
            pan_x: 12.5,
            pan_y: -30.0,
            scale: 0.75,
        };
        // Absent store: no entry, never an error.
        assert_eq!(load_canvas_viewport(root, &board), None);
        // A pure round-trip first: the text is the contract between writer and reader.
        let text = canvas_viewports_to_toml(&[(board.clone(), view)]);
        assert_eq!(
            canvas_viewports_from_toml(&text).unwrap(),
            vec![(board.clone(), view)]
        );
        // Saving prunes the entry whose board file does not exist, keeps this one.
        save_canvas_viewports(
            root,
            &[
                (board.clone(), view),
                (
                    gone.clone(),
                    CanvasViewState {
                        pan_x: 1.0,
                        pan_y: 2.0,
                        scale: 2.0,
                    },
                ),
            ],
        )
        .unwrap();
        assert_eq!(load_canvas_viewport(root, &board), Some(view));
        assert_eq!(
            load_canvas_viewport(root, &gone),
            None,
            "pruned: no such board file"
        );
        // A rename moves the entry; renaming an absent board writes nothing.
        let renamed = note("boards/Renamed.canvas");
        rename_canvas_viewport(root, &board, &renamed).unwrap();
        assert_eq!(load_canvas_viewport(root, &board), None);
        assert_eq!(load_canvas_viewport(root, &renamed), Some(view));
        rename_canvas_viewport(root, &gone, &board).unwrap();
        assert_eq!(load_canvas_viewport(root, &renamed), Some(view));
        // A damaged store reads as absent and is never overwritten by a save.
        let file = root.join(STATE_DIR).join(CANVAS_VIEW_FILE);
        let bad = "[[viewport]]\npath = \"boards/Renamed.canvas\"\nscale = nope\n";
        std::fs::write(&file, bad).unwrap();
        assert_eq!(load_canvas_viewport(root, &renamed), None);
        assert!(save_canvas_viewports(root, &[(board.clone(), view)]).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
    }

    #[test]
    fn unchanged_folds_write_nothing() {
        let dir = TempDir::new("foldstore_same").expect("tempdir");
        let root = dir.path();
        save_folds(root, &note("a.md"), headings(&["## Intro"])).unwrap();
        let path = root.join(STATE_DIR).join(STATE_FILE);
        // A comment line is valid input to the reader, so the folds still read back. Any real write would
        // rewrite the file without it, which is how this test sees a write.
        let marked = format!("{}# marker\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, &marked).unwrap();
        save_folds(root, &note("a.md"), headings(&["## Intro"])).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            marked,
            "the same folds were not written again"
        );
    }
}
