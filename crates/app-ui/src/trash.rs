//! The note recycle bin (owner item 8). Deleting a note moves its bytes and metadata into
//! `.regolith/trash/` instead of unlinking it, so it can be listed, restored or permanently deleted.
//! A configurable retention period purges expired entries. This is ordinary vault state: a note is only
//! trashed after an explicit user action, so INV-NOWRITE is preserved.
//!
//! The on-disk format is deliberately simple and dependency-free: one `<id>.toml` file per entry with the
//! original path and the deletion time, and one `<id>.content` file holding the exact bytes. A malformed
//! entry is reported as an error rather than silently dropping a note.

use std::path::{Path, PathBuf};

/// Where trashed notes live, relative to the vault root.
pub const TRASH_DIR: &str = ".regolith/trash";

/// One trashed note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    /// Opaque id, also the stem of the stored files.
    pub id: String,
    /// The path the note had before it was trashed.
    pub original: String,
    /// Seconds since the Unix epoch when it was trashed.
    pub deleted_at: i64,
    /// The exact bytes of the note.
    pub bytes: Vec<u8>,
}

/// Why a trash operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrashError {
    /// A filesystem error, with a readable reason.
    Io(String),
    /// The metadata file could not be understood.
    BadEntry(String),
    /// No such entry.
    NotFound,
}

impl std::fmt::Display for TrashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrashError::Io(reason) => write!(f, "filesystem error: {reason}"),
            TrashError::BadEntry(reason) => write!(f, "bad trash entry: {reason}"),
            TrashError::NotFound => write!(f, "the note is not in the trash"),
        }
    }
}

fn io(e: std::io::Error) -> TrashError {
    TrashError::Io(e.to_string())
}

fn trash_dir(root: &Path) -> PathBuf {
    root.join(TRASH_DIR)
}

fn meta_path(root: &Path, id: &str) -> PathBuf {
    trash_dir(root).join(format!("{id}.toml"))
}

fn content_path(root: &Path, id: &str) -> PathBuf {
    trash_dir(root).join(format!("{id}.content"))
}

/// Escapes a path so it can live in a one-line TOML string.
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Reads one metadata file.
fn read_meta(root: &Path, id: &str) -> Result<(String, i64), TrashError> {
    let text = std::fs::read_to_string(meta_path(root, id)).map_err(io)?;
    let mut original = None;
    let mut deleted_at = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("original = \"") {
            original = Some(unescape(value.trim_end_matches('"')));
        } else if let Some(value) = line.strip_prefix("deleted_at = ") {
            deleted_at = value.trim().parse::<i64>().ok();
        }
    }
    let original = original.ok_or_else(|| TrashError::BadEntry(id.to_string()))?;
    let deleted_at = deleted_at.ok_or_else(|| TrashError::BadEntry(id.to_string()))?;
    Ok((original, deleted_at))
}

/// Moves a note's bytes into the trash, leaving the original file untouched on failure.
///
/// D358: ids include the byte length and a numeric suffix, and the metadata file is created with
/// `create_new`, so two notes trashed in the same second (even with equal byte length) never
/// overwrite each other.
pub fn trash_file(
    root: &Path,
    path: &str,
    bytes: &[u8],
    now: i64,
) -> Result<TrashEntry, TrashError> {
    let dir = trash_dir(root);
    std::fs::create_dir_all(&dir).map_err(io)?;
    let base = format!("{}-{:x}", now, bytes.len());
    let meta = format!("original = \"{}\"\ndeleted_at = {}\n", escape(path), now);
    let mut suffix = 0usize;
    let id = loop {
        let id = if suffix == 0 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        let meta_file = meta_path(root, &id);
        let content_file = content_path(root, &id);
        if meta_file.exists() || content_file.exists() {
            suffix += 1;
            continue;
        }
        let mut claimed = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&meta_file)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
                continue;
            }
            Err(e) => return Err(io(e)),
        };
        use std::io::Write;
        std::fs::write(&content_file, bytes).map_err(io)?;
        if let Err(e) = claimed.write_all(meta.as_bytes()) {
            let _ = std::fs::remove_file(&content_file);
            let _ = std::fs::remove_file(&meta_file);
            return Err(io(e));
        }
        break id;
    };
    Ok(TrashEntry {
        id,
        original: path.to_string(),
        deleted_at: now,
        bytes: bytes.to_vec(),
    })
}

/// Lists every trashed note, newest first. A malformed metadata file or a missing/unreadable
/// content file is an error, never an empty note (D358).
pub fn list(root: &Path) -> Result<Vec<TrashEntry>, TrashError> {
    let dir = trash_dir(root);
    let mut entries = Vec::new();
    let read = match std::fs::read_dir(&dir) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(e) => return Err(io(e)),
    };
    for item in read {
        let item = item.map_err(io)?;
        let name = item.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".toml") else {
            continue;
        };
        let (original, deleted_at) = read_meta(root, id)?;
        let bytes = std::fs::read(content_path(root, id))
            .map_err(|e| TrashError::BadEntry(format!("{id}: content is unreadable: {e}")))?;
        entries.push(TrashEntry {
            id: id.to_string(),
            original,
            deleted_at,
            bytes,
        });
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.deleted_at));
    Ok(entries)
}

/// Refuses a path that escapes the vault through `..`, an absolute path, or an existing symlink
/// component (D358). A backslash is a legal filename character on Linux, so it is kept literal;
/// `..` after either separator is still refused for Windows safety.
fn validated_target(
    root: &Path,
    original: &str,
) -> Result<(String, std::path::PathBuf), TrashError> {
    let bad = original.is_empty()
        || original.starts_with('/')
        || original.starts_with('\\')
        || original.contains('\0')
        || original
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || original.split('\\').any(|part| part == "..");
    if bad {
        return Err(TrashError::BadEntry(format!(
            "unsafe original path {original:?}"
        )));
    }
    let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut prefix = root.to_path_buf();
    for part in original.split('/') {
        prefix.push(part);
        if let Ok(meta) = std::fs::symlink_metadata(&prefix) {
            if meta.file_type().is_symlink() {
                return Err(TrashError::BadEntry(format!(
                    "unsafe original path {original:?}: symlink component"
                )));
            }
            if let Ok(canonical) = std::fs::canonicalize(&prefix)
                && !canonical.starts_with(&canonical_root)
            {
                return Err(TrashError::BadEntry(format!(
                    "unsafe original path {original:?}: leaves the vault"
                )));
            }
        }
    }
    Ok((original.to_string(), root.join(original)))
}

/// Puts a note back at its original path. Refuses to overwrite an existing file or follow a symlink.
pub fn restore(root: &Path, id: &str) -> Result<String, TrashError> {
    let (original, _) = read_meta(root, id)?;
    let (original, target) = validated_target(root, &original)?;
    let bytes = std::fs::read(content_path(root, id)).map_err(io)?;
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(TrashError::Io(format!("{original} already exists")));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    use std::io::Write;
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(TrashError::Io(format!("{original} already exists")));
        }
        Err(e) => return Err(io(e)),
    };
    file.write_all(&bytes).map_err(io)?;
    forget(root, id)?;
    Ok(original)
}

/// Deletes a trashed note permanently.
pub fn purge(root: &Path, id: &str) -> Result<(), TrashError> {
    if read_meta(root, id).is_err() {
        return Err(TrashError::NotFound);
    }
    forget(root, id)
}

fn forget(root: &Path, id: &str) -> Result<(), TrashError> {
    let _ = std::fs::remove_file(content_path(root, id));
    std::fs::remove_file(meta_path(root, id)).map_err(io)
}

/// How often the window checks the recycle bin for expired entries (item 8).
pub const PURGE_INTERVAL_SECS: i64 = 3600;

/// Whether a purge is due: at startup (`last == 0`) at once, otherwise after one full interval.
pub fn purge_due(now: i64, last: i64, interval_secs: i64) -> bool {
    last == 0 || now.saturating_sub(last) >= interval_secs
}

/// Purges entries older than `retention_secs`. Returns the paths that were removed for good.
pub fn purge_expired(
    root: &Path,
    now: i64,
    retention_secs: i64,
) -> Result<Vec<String>, TrashError> {
    let mut removed = Vec::new();
    for entry in list(root)? {
        if now - entry.deleted_at >= retention_secs && forget(root, &entry.id).is_ok() {
            removed.push(entry.original);
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    fn root(name: &str) -> PathBuf {
        let dir = scratch_root().join(format!("regolith-trash-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn trash_lists_restores_and_purges_a_note() {
        let dir = root("round-trip");
        let entry = trash_file(&dir, "notes/a.md", b"# A\n", 1000).unwrap();
        let listed = list(&dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].original, "notes/a.md");
        assert_eq!(listed[0].bytes, b"# A\n");
        assert_eq!(restore(&dir, &entry.id).unwrap(), "notes/a.md");
        assert_eq!(std::fs::read(dir.join("notes/a.md")).unwrap(), b"# A\n");
        assert!(list(&dir).unwrap().is_empty());
    }

    #[test]
    fn the_retention_timer_purges_only_expired_notes() {
        let dir = root("timer");
        let old = trash_file(&dir, "old.md", b"old", 100).unwrap();
        let fresh = trash_file(&dir, "fresh.md", b"fresh", 900).unwrap();
        let removed = purge_expired(&dir, 1000, 300).unwrap();
        assert_eq!(removed, vec!["old.md"]);
        let left = list(&dir).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, fresh.id);
        assert!(
            purge(&dir, &old.id).is_err(),
            "an already purged entry must not be found"
        );
    }

    #[test]
    fn the_timer_runs_once_an_hour_not_on_every_tick() {
        assert!(!purge_due(1000, 1000, 3600), "no time has passed");
        assert!(!purge_due(4599, 1000, 3600), "ten seconds short");
        assert!(purge_due(4600, 1000, 3600), "one hour has passed");
        assert!(purge_due(10_000, 1000, 3600), "a long sleep still purges");
        assert_eq!(PURGE_INTERVAL_SECS, 3600);
    }

    #[test]
    fn a_path_with_quotes_and_backslashes_round_trips() {
        let dir = root("escape");
        let path = "notes/a\"b\\c.md";
        let entry = trash_file(&dir, path, b"x", 5).unwrap();
        assert_eq!(list(&dir).unwrap()[0].original, path);
        assert_eq!(restore(&dir, &entry.id).unwrap(), path);
        assert!(dir.join(path).is_file());
    }

    #[test]
    fn two_notes_trashed_in_the_same_second_do_not_overwrite_each_other() {
        let dir = root("collision");
        let a = trash_file(&dir, "a.md", b"aaa", 1000).unwrap();
        let b = trash_file(&dir, "b.md", b"bbb", 1000).unwrap();
        assert_ne!(a.id, b.id, "same-second ids must differ");
        let listed = list(&dir).unwrap();
        assert_eq!(listed.len(), 2, "both notes stay in the trash: {listed:?}");
        let mut origins: Vec<_> = listed.into_iter().map(|e| e.original).collect();
        origins.sort();
        assert_eq!(origins, vec!["a.md", "b.md"]);
    }

    #[test]
    fn a_malformed_or_unreadable_entry_is_an_error_not_a_hidden_note() {
        let dir = root("bad-entry");
        let entry = trash_file(&dir, "a.md", b"hello", 1000).unwrap();
        std::fs::remove_file(content_path(&dir, &entry.id)).unwrap();
        assert!(matches!(list(&dir), Err(TrashError::BadEntry(_))));
        std::fs::write(meta_path(&dir, "broken"), "not toml\n").unwrap();
        assert!(matches!(list(&dir), Err(TrashError::BadEntry(_))));
    }

    #[test]
    fn restore_refuses_a_path_outside_the_vault() {
        let dir = root("escape-restore");
        let entry = trash_file(&dir, "a.md", b"hello", 1000).unwrap();
        std::fs::write(
            meta_path(&dir, &entry.id),
            "original = \"../../outside.md\"\ndeleted_at = 1000\n",
        )
        .unwrap();
        assert!(matches!(
            restore(&dir, &entry.id),
            Err(TrashError::BadEntry(_))
        ));
        assert!(!dir.join("../../outside.md").exists());
    }
}
