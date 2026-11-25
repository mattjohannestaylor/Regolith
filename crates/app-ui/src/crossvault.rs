//! Links to notes in another vault (D151, D172).
//!
//! There is no vault registry and no `alias:Note` address any more. A note in another vault is reached by an
//! ordinary link to a Markdown file on disk, resolved relative to the note that holds the link:
//!
//! ```markdown
//! [Friend](../family/Friend.md)
//! ```
//!
//! An absolute path or an explicit `file:` URL works too. The target is read straight from disk and shown in a
//! read-only tab, so the current vault's session stays authoritative. Resolution never writes anything.

use std::path::{Path, PathBuf};

/// An ordinary link to a Markdown file on disk (D151, item 12). Neither a registry nor a new link system:
/// `../other/Friend.md`, `../other/Friend`, and an explicit `file:` URL all name a note the person can read.
/// Paths are relative to the note that holds the link. Anchors and display aliases are ignored; a missing file,
/// a non-Markdown file or a web URL resolves to nothing. Nothing is written.
pub fn resolve_file_link(from_note: &Path, target: &str) -> Option<PathBuf> {
    let mut text = target.trim();
    if let Some((_, after)) = text.split_once('|') {
        text = after;
    }
    for separator in ['#', '?'] {
        if let Some((before, _)) = text.split_once(separator) {
            text = before;
        }
    }
    let mut text = text.trim().replace("%20", " ");
    if let Some(rest) = text.strip_prefix("file://") {
        text = rest.to_string();
    } else if let Some(rest) = text.strip_prefix("file:") {
        text = rest.to_string();
    } else if text.contains("://") {
        return None;
    }
    if text.is_empty() || text.starts_with("http:") || text.starts_with("mailto:") {
        return None;
    }
    // D184 / REQ-OFF-1: UNC and device-namespace paths are network filesystem addresses on Windows.
    // Reject both spellings on every platform before `is_file` can contact SMB or another provider.
    if text.starts_with(r"\\") || text.starts_with("//") {
        return None;
    }
    let candidate = PathBuf::from(text);
    let mut path = if candidate.is_absolute() {
        candidate
    } else {
        from_note
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(candidate)
    };
    let is_md = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));
    if !is_md {
        path.set_extension("md");
    }
    let path = normalize(&path);
    path.is_file().then_some(path)
}

/// Remove `.` and `..` without touching the filesystem, so a resolved link is comparable to an absolute path.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root =
            std::env::temp_dir().join(format!("regolith-file-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("current")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        let from = root.join("current/Note.md");
        std::fs::write(&from, "see [Friend](../other/Friend.md)\n").unwrap();
        std::fs::write(root.join("other/Friend.md"), "# Friend\n").unwrap();
        (from, root)
    }

    #[test]
    fn an_ordinary_relative_link_finds_a_note_in_another_vault() {
        let (from, root) = fixture("relative");
        assert_eq!(
            resolve_file_link(&from, "../other/Friend.md"),
            Some(root.join("other/Friend.md"))
        );
        assert_eq!(
            resolve_file_link(&from, "../other/Friend.md#Heading"),
            Some(root.join("other/Friend.md")),
            "a heading is part of the address, not the file"
        );
        assert_eq!(
            resolve_file_link(
                &from,
                &format!("file://{}", root.join("other/Friend.md").display()),
            ),
            Some(root.join("other/Friend.md"))
        );
        // Reading a link changes no file.
        assert_eq!(
            std::fs::read_to_string(&from).unwrap(),
            "see [Friend](../other/Friend.md)\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn aliases_and_web_addresses_are_not_file_links() {
        let (from, root) = fixture("bad");
        // D172: the old `alias:Note` address is no longer a cross-vault address.
        assert_eq!(resolve_file_link(&from, "other:Friend"), None);
        assert_eq!(
            resolve_file_link(&from, "https://example.com/Friend.md"),
            None
        );
        assert_eq!(resolve_file_link(&from, "missing.md"), None);
        assert_eq!(resolve_file_link(&from, ""), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
