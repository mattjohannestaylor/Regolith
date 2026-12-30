//! The note recycle bin (owner item 8). Deleting a note moves its bytes and metadata into
//! `.regolith/trash/` instead of unlinking it, so it can be listed, restored or permanently deleted.
//! A configurable retention period purges expired entries. This is ordinary vault state: a note is only
//! trashed after an explicit user action, so INV-NOWRITE is preserved.
//!
//! The on-disk format is deliberately simple and dependency-free: one `<id>.toml` file per entry with the
//! original path and the deletion time, and one `<id>.content` file holding the exact bytes. A malformed
//! entry is reported as an error rather than silently dropping a note.

use std::path::{Path, PathBuf};

use crate::durable::write_new;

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
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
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
            original = Some(unescape(value.strip_suffix('"').unwrap_or(value)));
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
/// D358: ids include the byte length and a numeric suffix, so two notes trashed in the same second
/// (even with equal byte length) never overwrite each other. D360: the content is on the disk
/// before the metadata names it, and both are before this returns, so the caller may then remove
/// the note.
pub fn trash_file(
    root: &Path,
    path: &str,
    bytes: &[u8],
    now: i64,
) -> Result<TrashEntry, TrashError> {
    std::fs::create_dir_all(trash_dir(root)).map_err(io)?;
    let base = format!("{}-{:x}", now, bytes.len());
    let meta = format!("original = \"{}\"\ndeleted_at = {}\n", escape(path), now);
    let mut suffix = 0usize;
    let id = loop {
        let id = if suffix == 0 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        suffix += 1;
        if meta_path(root, &id).exists() {
            continue;
        }
        match write_new(&content_path(root, &id), bytes) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io(e)),
        }
        if let Err(e) = write_new(&meta_path(root, &id), meta.as_bytes()) {
            let _ = std::fs::remove_file(content_path(root, &id));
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
    let (entries, mut problems) = list_readable(root)?;
    match problems.is_empty() {
        true => Ok(entries),
        false => Err(problems.remove(0)),
    }
}

/// Lists the trashed notes that can be read, newest first, and what is wrong with the others (D360):
/// one damaged entry must not hide the rest or stop them from being restored.
pub fn list_readable(root: &Path) -> Result<(Vec<TrashEntry>, Vec<TrashError>), TrashError> {
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    let read = match std::fs::read_dir(trash_dir(root)) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((entries, problems)),
        Err(e) => return Err(io(e)),
    };
    for item in read {
        let item = item.map_err(io)?;
        let name = item.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".toml") else {
            continue;
        };
        let entry = read_meta(root, id).and_then(|(original, deleted_at)| {
            let bytes = std::fs::read(content_path(root, id))
                .map_err(|e| TrashError::BadEntry(format!("{id}: content is unreadable: {e}")))?;
            Ok(TrashEntry {
                id: id.to_string(),
                original,
                deleted_at,
                bytes,
            })
        });
        match entry {
            Ok(entry) => entries.push(entry),
            Err(problem) => problems.push(problem),
        }
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.deleted_at));
    Ok((entries, problems))
}

/// How many readable entries are older than `retention_secs`.
pub fn expired_count(root: &Path, now: i64, retention_secs: i64) -> usize {
    if retention_secs == i64::MAX {
        return 0;
    }
    list_readable(root).map_or(0, |(entries, _)| {
        entries
            .iter()
            .filter(|e| now.saturating_sub(e.deleted_at) >= retention_secs)
            .count()
    })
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
    // Whole or not at all (D360): a half-written note here would block every later try.
    write_new(&target, &bytes).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => TrashError::Io(format!("{original} already exists")),
        _ => io(e),
    })?;
    // The note is back. A trash entry that cannot be removed is a copy too many, not a failed restore.
    let _ = forget(root, id);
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
    // `TRASH_KEEP_ALWAYS`: nothing in the trash ever expires (D367).
    if retention_secs == i64::MAX {
        return Ok(removed);
    }
    for entry in list_readable(root)?.0 {
        if now.saturating_sub(entry.deleted_at) >= retention_secs && forget(root, &entry.id).is_ok()
        {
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

    /// D367: the default keeps every deleted note, however old; the control has a time limit.
    #[test]
    fn the_default_keeps_a_deleted_note_for_good() {
        let dir = root("kept");
        trash_file(&dir, "a.md", b"kept", 0).unwrap();
        let later = 100 * 365 * 24 * 3600;
        let keep = crate::themepref::DEFAULT_TRASH_TTL_SECS;
        assert_eq!(expired_count(&dir, later, keep), 0);
        assert!(purge_expired(&dir, later, keep).unwrap().is_empty());
        assert_eq!(list(&dir).unwrap()[0].bytes, b"kept");
        assert_eq!(expired_count(&dir, later, 30 * 24 * 3600), 1);
        assert_eq!(
            purge_expired(&dir, later, 30 * 24 * 3600).unwrap(),
            ["a.md"]
        );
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
    fn a_note_that_cannot_be_trashed_is_refused_and_leaves_nothing_half_done() {
        let dir = root("no-trash");
        // A file where the trash folder should be.
        let trash = trash_dir(&dir);
        std::fs::create_dir_all(trash.parent().unwrap()).unwrap();
        std::fs::write(&trash, "in the way").unwrap();
        assert!(matches!(
            trash_file(&dir, "a.md", b"# A\n", 1000),
            Err(TrashError::Io(_))
        ));
        assert_eq!(std::fs::read(&trash).unwrap(), b"in the way");
    }

    #[cfg(unix)]
    #[test]
    fn a_restored_note_is_restored_even_when_the_trash_cannot_be_tidied() {
        use std::os::unix::fs::PermissionsExt;
        let dir = root("read-only-trash");
        let entry = trash_file(&dir, "a.md", b"# A\n", 1000).unwrap();
        let mode = |bits| {
            std::fs::set_permissions(trash_dir(&dir), std::fs::Permissions::from_mode(bits))
                .unwrap()
        };
        mode(0o555);
        let restored = restore(&dir, &entry.id);
        let refused = trash_file(&dir, "b.md", b"# B\n", 1001);
        mode(0o755);
        assert_eq!(restored.unwrap(), "a.md");
        assert_eq!(std::fs::read(dir.join("a.md")).unwrap(), b"# A\n");
        assert!(refused.is_err(), "a trash that cannot be written refuses");
        assert_eq!(list(&dir).unwrap().len(), 1, "only the first note is in it");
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
        let path = "notes/a\"b\\c.md";
        assert_eq!(unescape(&escape(path)), path);
        let dir = root("escape");
        let entry = trash_file(&dir, path, b"x", 5).unwrap();
        assert_eq!(list(&dir).unwrap()[0].original, path);
        if cfg!(windows) {
            // Windows file names cannot contain these characters. The metadata round trip above
            // still covers them, and restore is exercised with a valid path on both platforms.
            let valid = "notes/a b.md";
            let entry = trash_file(&dir, valid, b"x", 6).unwrap();
            assert_eq!(restore(&dir, &entry.id).unwrap(), valid);
            assert!(dir.join(valid).is_file());
        } else {
            assert_eq!(restore(&dir, &entry.id).unwrap(), path);
            assert!(dir.join(path).is_file());
        }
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

    #[test]
    fn a_damaged_entry_does_not_hide_or_keep_the_others() {
        let dir = root("one-bad");
        trash_file(&dir, "good.md", b"good", 100).unwrap();
        std::fs::write(meta_path(&dir, "broken"), "").unwrap();
        let (entries, problems) = list_readable(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].original, "good.md");
        assert_eq!(problems.len(), 1);
        assert_eq!(expired_count(&dir, 1000, 300), 1);
        assert_eq!(purge_expired(&dir, 1000, 300).unwrap(), vec!["good.md"]);
        assert!(meta_path(&dir, "broken").exists(), "never deleted unread");
    }

    #[test]
    fn a_name_with_a_newline_round_trips() {
        let path = "odd\nname\\n\".md";
        assert_eq!(unescape(&escape(path)), path);
        let dir = root("newline");
        let entry = trash_file(&dir, path, b"x", 5).unwrap();
        assert_eq!(list(&dir).unwrap()[0].original, path);
        if cfg!(windows) {
            // Windows file names cannot contain a newline or quote; the metadata round trip above
            // still covers them, and restore is exercised with a valid path on both platforms.
            let valid = "odd name.md";
            let entry = trash_file(&dir, valid, b"x", 6).unwrap();
            assert_eq!(restore(&dir, &entry.id).unwrap(), valid);
            assert!(dir.join(valid).is_file());
        } else {
            assert_eq!(restore(&dir, &entry.id).unwrap(), path);
        }
    }

    #[test]
    fn a_failed_restore_leaves_nothing_behind_and_keeps_the_entry() {
        let dir = root("restore-fails");
        let entry = trash_file(&dir, "a.md", b"hello", 1000).unwrap();
        std::fs::write(dir.join("a.md"), b"newer").unwrap();
        assert!(restore(&dir, &entry.id).is_err());
        assert_eq!(std::fs::read(dir.join("a.md")).unwrap(), b"newer");
        assert_eq!(list(&dir).unwrap().len(), 1, "still in the trash");
        std::fs::remove_file(dir.join("a.md")).unwrap();
        assert_eq!(restore(&dir, &entry.id).unwrap(), "a.md");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            left.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")),
            "{left:?}"
        );
    }
}
