//! One-off Markdown files opened outside a vault (D279, REQ-WIN-12).
//!
//! A loose file is a file the person opened with "Open With", or named on the command line, that has
//! no `.regolith/` or `.obsidian/` marker above it. It opens as its own editable tab in the running
//! window: there is no session, no index, no recent entry and no `.regolith` folder beside it. Every
//! rule here is a pure function of paths, so they are tested without a window.
//!
//! Licence: AGPL-3.0-or-later (D102, D369).

use std::path::{Path, PathBuf};

use regolith_markdown_vault_core::path_is_local;

/// How many characters of the full path a loose tab's title shows before its middle is elided.
pub const TITLE_CHARS: usize = 64;

/// Whether `path` is a loose Markdown file: absolute, local, an existing file and named `.md`
/// (REQ-WIN-12). A relative path, a network or device path, a folder or another extension is
/// refused; nothing is read or written here.
pub fn local_markdown_file(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !path_is_local(path) || !path.is_file() {
        return None;
    }
    let markdown = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    markdown.then(|| path.to_path_buf())
}

/// What a loose path does in a window that may already show one or more vaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// The path lies inside the vault rooted at this folder, so it opens as a normal vault note.
    VaultNote(PathBuf),
    /// The path is outside every open vault, so it opens as a loose tab.
    LooseTab,
}

/// Decide where a loose path belongs (REQ-WIN-12). A vault opened by folder may have no marker, so
/// containment in an open root wins; the longest matching root wins when vaults are nested.
pub fn route(path: &Path, open_roots: &[PathBuf]) -> Route {
    let root = open_roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count());
    match root {
        Some(root) => Route::VaultNote(root.clone()),
        None => Route::LooseTab,
    }
}

/// A loose tab's title: the whole path, middle-elided so a long one still names its file (D279).
pub fn title(path: &Path) -> String {
    crate::recents::middle_ellipsis(path, TITLE_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    #[test]
    fn req_win_12_a_loose_path_must_be_a_local_markdown_file() {
        let dir = TempDir::new("oneoff-local").expect("temp dir");
        dir.write("note.md", b"# n\n").expect("note");
        dir.write("upper.MD", b"# n\n").expect("upper note");
        dir.write("image.png", b"png").expect("image");
        let note = dir.path().join("note.md");
        assert_eq!(local_markdown_file(&note), Some(note.clone()));
        assert_eq!(local_markdown_file(&dir.path().join("image.png")), None);
        assert_eq!(local_markdown_file(&dir.path().join("missing.md")), None);
        assert_eq!(
            local_markdown_file(&dir.path().join("upper.MD")),
            Some(dir.path().join("upper.MD")),
            "the extension is matched without regard to case"
        );
        assert_eq!(
            local_markdown_file(Path::new("relative/note.md")),
            None,
            "a loose path is absolute"
        );
        assert_eq!(local_markdown_file(Path::new("/no/such/file.md")), None);
        #[cfg(windows)]
        assert_eq!(local_markdown_file(Path::new(r"\\server\share\n.md")), None);
    }

    #[test]
    fn req_win_12_a_path_inside_an_open_vault_opens_as_a_vault_note() {
        let roots = vec![PathBuf::from("/home/me/vault")];
        assert_eq!(
            route(Path::new("/home/me/vault/notes/x.md"), &roots),
            Route::VaultNote(PathBuf::from("/home/me/vault"))
        );
        assert_eq!(
            route(Path::new("/home/me/elsewhere/x.md"), &roots),
            Route::LooseTab
        );
        assert_eq!(route(Path::new("/home/me/x.md"), &[]), Route::LooseTab);
        // Nested vaults: the longest root that contains the path wins.
        let nested = vec![PathBuf::from("/home/me"), PathBuf::from("/home/me/vault")];
        assert_eq!(
            route(Path::new("/home/me/vault/x.md"), &nested),
            Route::VaultNote(PathBuf::from("/home/me/vault"))
        );
    }

    #[test]
    fn req_win_12_a_loose_tab_title_is_the_full_path() {
        let short = Path::new("/tmp/one-off/note.md");
        assert_eq!(title(short), short.display().to_string());
        let mut long = PathBuf::from(std::path::MAIN_SEPARATOR.to_string());
        long.push("home");
        long.push("me");
        for _ in 0..30 {
            long.push("deep");
        }
        long.push("note.md");
        let shown = title(&long);
        assert!(shown.chars().count() <= TITLE_CHARS, "{shown}");
        assert!(shown.contains('…'), "a long path is elided: {shown}");
        assert!(shown.ends_with("note.md"), "{shown}");
    }
}
