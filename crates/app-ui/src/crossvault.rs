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

use regolith_markdown_vault_core::path_is_local;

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
    if let Some(rest) = text.strip_prefix("file:") {
        text = file_url_path(rest)?;
    } else if text.contains("://") {
        return None;
    }
    if text.is_empty() || text.starts_with("http:") || text.starts_with("mailto:") {
        return None;
    }
    // D184 / D186 / REQ-OFF-1: reject UNC/device paths, mapped network drives and Windows reparse
    // points before `is_file` can contact SMB or another provider.
    if !path_is_local(Path::new(&text)) {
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
    path_is_local(&path)
        .then_some(path)
        .filter(|path| path.is_file())
}

/// Convert the part after `file:` to a local path. A non-local authority is a remote host, not a
/// relative path. `localhost` and the standard empty authority are local; the old `file://C:\...`
/// spelling remains accepted on Windows for compatibility (D186).
fn file_url_path(rest: &str) -> Option<String> {
    let path = if let Some(after) = rest.strip_prefix("//") {
        if let Some(local) = after.strip_prefix("localhost/") {
            format!("/{local}")
        } else if after.starts_with('/') {
            after.to_string()
        } else {
            #[cfg(windows)]
            if windows_drive_path(after) {
                after.to_string()
            } else {
                return None;
            }
            #[cfg(not(windows))]
            return None;
        }
    } else {
        rest.to_string()
    };
    #[cfg(windows)]
    let path = if path.as_bytes().len() >= 3
        && path.starts_with('/')
        && path.as_bytes()[1].is_ascii_alphabetic()
        && path.as_bytes()[2] == b':'
    {
        path[1..].to_string()
    } else {
        path
    };
    Some(path)
}

#[cfg(windows)]
fn windows_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || matches!(bytes[2], b'/' | b'\\'))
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
    use regolith_markdown_testkit::tempdir::scratch_root;

    fn fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root =
            scratch_root().join(format!("regolith-file-links-{name}-{}", std::process::id()));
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
    fn req_off_1_file_urls_use_standard_local_paths_and_reject_remote_authorities() {
        let (from, root) = fixture("file-url");
        let target = root.join("other/Friend.md");
        let text = target.to_string_lossy().replace('\\', "/");
        let local = if cfg!(windows) {
            format!("file:///{text}")
        } else {
            format!("file://{text}")
        };
        assert_eq!(resolve_file_link(&from, &local), Some(target.clone()));

        let localhost = if cfg!(windows) {
            format!("file://localhost/{text}")
        } else {
            format!("file://localhost{text}")
        };
        assert_eq!(resolve_file_link(&from, &localhost), Some(target));

        std::fs::create_dir_all(root.join("current/server/other")).expect("nested fixture");
        std::fs::write(root.join("current/server/other/Friend.md"), "# Wrong\n")
            .expect("remote-looking fixture");
        assert_eq!(
            resolve_file_link(&from, "file://server/other/Friend.md"),
            None,
            "a file URL authority is a remote host unless it is localhost"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(windows))]
    #[test]
    fn req_off_1_a_windows_drive_authority_is_not_a_relative_unix_path() {
        let (from, root) = fixture("drive-authority");
        let misleading = root.join("current/C:/other/Friend.md");
        std::fs::create_dir_all(misleading.parent().expect("parent")).expect("fixture parent");
        std::fs::write(&misleading, "# Wrong platform\n").expect("fixture note");
        assert_eq!(
            resolve_file_link(&from, "file://C:/other/Friend.md"),
            None,
            "the Windows compatibility spelling must not turn a file-URL authority into a Unix path"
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
        assert_eq!(resolve_file_link(&from, r"\\server\share\Friend.md"), None);
        assert_eq!(
            resolve_file_link(&from, r"\??\UNC\server\share\Friend.md"),
            None
        );
        assert_eq!(resolve_file_link(&from, "missing.md"), None);
        assert_eq!(resolve_file_link(&from, ""), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
