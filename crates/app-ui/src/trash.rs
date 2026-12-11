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
pub fn trash_file(
    root: &Path,
    path: &str,
    bytes: &[u8],
    now: i64,
) -> Result<TrashEntry, TrashError> {
    let dir = trash_dir(root);
    std::fs::create_dir_all(&dir).map_err(io)?;
    let id = format!("{}-{:x}", now, bytes.len());
    let meta = format!("original = \"{}\"\ndeleted_at = {}\n", escape(path), now);
    std::fs::write(content_path(root, &id), bytes).map_err(io)?;
    match std::fs::write(meta_path(root, &id), meta) {
        Ok(()) => {}
        Err(e) => {
            let _ = std::fs::remove_file(content_path(root, &id));
            return Err(io(e));
        }
    }
    Ok(TrashEntry {
        id,
        original: path.to_string(),
        deleted_at: now,
        bytes: bytes.to_vec(),
    })
}

/// Lists every trashed note, newest first.
pub fn list(root: &Path) -> Result<Vec<TrashEntry>, TrashError> {
    let dir = trash_dir(root);
    let mut entries = Vec::new();
    let Ok(read) = std::fs::read_dir(&dir) else {
        return Ok(entries);
    };
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".toml") else {
            continue;
        };
        if let Ok((original, deleted_at)) = read_meta(root, id) {
            let bytes = std::fs::read(content_path(root, id)).unwrap_or_default();
            entries.push(TrashEntry {
                id: id.to_string(),
                original,
                deleted_at,
                bytes,
            });
        }
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.deleted_at));
    Ok(entries)
}

/// Puts a note back at its original path. Refuses to overwrite an existing file.
pub fn restore(root: &Path, id: &str) -> Result<String, TrashError> {
    let (original, _) = read_meta(root, id)?;
    let bytes = std::fs::read(content_path(root, id)).map_err(io)?;
    let target = root.join(&original);
    if target.exists() {
        return Err(TrashError::Io(format!("{original} already exists")));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    std::fs::write(&target, &bytes).map_err(io)?;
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
}
