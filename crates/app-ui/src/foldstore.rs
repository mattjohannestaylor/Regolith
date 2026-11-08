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

use std::path::Path;

use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_workspace::{CalloutFold, VaultLayout, layout_from_toml, layout_to_toml};

const STATE_DIR: &str = ".regolith";
const STATE_FILE: &str = "state.toml";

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
