//! The canonical form of a path, as the rest of the program should hold it.
//!
//! `std::fs::canonicalize` on Windows returns a *verbatim* path, `\\?\C:\Users\a\vault`, or `\\?\UNC\server\share\v`
//! for a network share. A verbatim path is the same place, but it does not compare equal to the ordinary spelling
//! (`C:\Users\a\vault`) that the user typed, that git prints and that a program started from a shortcut is given, so a
//! `strip_prefix` or an `==` between the two fails, and some tools cannot take a verbatim path at all. [`canonical_path`]
//! is `canonicalize` followed by the removal of that prefix wherever the ordinary spelling names the same place.
//! On Linux and macOS it is `canonicalize` and nothing else.

use std::io;
use std::path::{Path, PathBuf};

/// The longest ordinary Windows path, in characters: `MAX_PATH` is 260 and counts the terminating NUL. A longer path
/// can only be written in the verbatim form, so its prefix stays.
const MAX_PLAIN_PATH: usize = 259;

/// `std::fs::canonicalize`, with the verbatim prefix of Windows removed where the ordinary spelling is the same place.
pub fn canonical_path(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|canonical| simplify_verbatim(&canonical))
}

/// Validate and anchor a real-disk vault root before any vault, index, Git or window I/O (REQ-OFF-1 / D186).
///
/// The original spelling is checked first so a Windows device-relative path cannot be hidden by anchoring.
/// Relative paths are joined to the current directory without canonicalization or creating descendants; the
/// anchored path is checked again in case the current directory itself is a network or reparse location.
pub fn validate_vault_root(root: &Path) -> io::Result<PathBuf> {
    let refuse = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "vault roots must be local paths without network drives, devices or reparse points",
        )
    };
    if !crate::path_is_local(root) {
        return Err(refuse());
    }
    let anchored = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("the current directory is unreadable: {error}"),
                )
            })?
            .join(root)
    };
    if !crate::path_is_local(&anchored) {
        return Err(refuse());
    }
    Ok(anchored)
}

/// `path` without its verbatim prefix when that is safe, else unchanged.
pub(crate) fn simplify_verbatim(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(strip_verbatim)
        .map_or_else(|| path.to_path_buf(), PathBuf::from)
}

/// `\\?\C:\dir` as `C:\dir`, and `\\?\UNC\server\share\dir` as `\\server\share\dir`. `None` when the path is not
/// verbatim, is a verbatim form that has no ordinary spelling (`\\?\Volume{...}\`, `\\?\GLOBALROOT\...`), or is too
/// long to be written without the prefix.
pub(crate) fn strip_verbatim(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    let plain = if let Some(unc) = rest.strip_prefix(r"UNC\") {
        format!(r"\\{unc}")
    } else {
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
            rest.to_string()
        } else {
            return None;
        }
    };
    (plain.chars().count() <= MAX_PLAIN_PATH).then_some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn a_drive_path_loses_its_verbatim_prefix() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Users\a\vault").as_deref(),
            Some(r"C:\Users\a\vault")
        );
        assert_eq!(strip_verbatim(r"\\?\D:\").as_deref(), Some(r"D:\"));
    }

    #[test]
    fn a_network_share_is_spelled_the_ordinary_way() {
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\notes").as_deref(),
            Some(r"\\server\share\notes")
        );
    }

    #[test]
    fn forms_with_no_ordinary_spelling_and_paths_that_are_not_verbatim_are_left_alone() {
        assert_eq!(strip_verbatim(r"\\?\Volume{0123}\x"), None);
        assert_eq!(strip_verbatim(r"\\?\GLOBALROOT\Device\x"), None);
        assert_eq!(strip_verbatim(r"C:\plain"), None);
        assert_eq!(strip_verbatim("/home/a/vault"), None);
        assert_eq!(strip_verbatim(""), None);
    }

    #[test]
    fn a_path_too_long_for_the_ordinary_spelling_keeps_its_prefix() {
        let fits = format!(r"\\?\C:\{}", "a".repeat(MAX_PLAIN_PATH - 3));
        assert_eq!(
            strip_verbatim(&fits).map(|p| p.chars().count()),
            Some(MAX_PLAIN_PATH)
        );
        let too_long = format!(r"\\?\C:\{}", "a".repeat(MAX_PLAIN_PATH - 2));
        assert_eq!(strip_verbatim(&too_long), None);
    }

    #[test]
    fn simplify_changes_only_what_strip_changes() {
        assert_eq!(
            simplify_verbatim(Path::new(r"\\?\C:\x")),
            PathBuf::from(r"C:\x")
        );
        assert_eq!(
            simplify_verbatim(Path::new("/home/a")),
            PathBuf::from("/home/a")
        );
    }

    #[test]
    fn on_this_system_a_canonical_path_is_absolute_and_has_no_verbatim_prefix() {
        let dir = scratch_root();
        std::fs::create_dir_all(&dir).expect("create the temporary directory");
        let canonical = canonical_path(&dir).expect("the temporary directory exists");
        assert!(canonical.is_absolute());
        assert!(!canonical.to_string_lossy().starts_with(r"\\?\"));
    }
}
