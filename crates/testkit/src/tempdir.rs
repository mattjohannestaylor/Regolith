//! A temporary directory and a digest of a directory tree, for tests that touch the disk.
//!
//! Written with the standard library only (no `tempfile` crate), in keeping with the testkit's
//! no-dependency rule. `tree_digest` is how the acceptance criteria "hash the vault tree before and
//! after" (AC-VLT-1, AC-DAILY-1, INV-RT-1) are checked: it covers names, kinds, sizes,
//! modification times and content, so any write at all changes it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::hash::fnv1a64;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Where scratch directories go: `$REGOLITH_TMP` when set and non-empty (the harness scripts'
/// `REGOLITH_TMP`, rule 12), otherwise the system temp directory.
fn scratch_root() -> PathBuf {
    match std::env::var_os("REGOLITH_TMP") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::temp_dir(),
    }
}

/// A directory under `scratch_root`, removed when dropped.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Create a fresh directory whose name contains `label`.
    pub fn new(label: &str) -> io::Result<TempDir> {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = scratch_root().join(format!(
            "regolith-{label}-{}-{n}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)?;
        Ok(TempDir { path })
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write a file at a relative path, creating parent directories.
    ///
    /// On Unix the file is written under a temporary name and renamed into
    /// place. Tests run their fixtures through real `fork`/`exec` (git hooks,
    /// filter programs, wrapper scripts), and a child forked while this file
    /// is open for writing inherits the descriptor; `exec` on a file that is
    /// still open for writing fails with ETXTBSY ("text file busy"). Renaming
    /// publishes a fully written inode, so the target is never open for
    /// writing by this process. This cost one gate run
    /// (`req_off_1_a_failed_clone_into_an_existing_empty_directory_leaves_it_empty`).
    pub fn write(&self, relative: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let full = self.path.join(relative);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp = full.with_extension(format!("etxtbsy-{n}"));
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, &full)?;
        }
        #[cfg(not(unix))]
        std::fs::write(&full, bytes)?;
        Ok(full)
    }

    /// Read a file at a relative path.
    pub fn read(&self, relative: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.path.join(relative))
    }

    /// Relative paths of every file and folder, sorted, with `/` separators.
    pub fn list(&self) -> io::Result<Vec<String>> {
        let mut out = Vec::new();
        collect(&self.path, &self.path, &mut out)?;
        out.sort();
        Ok(out)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        out.push(relative);
        if entry.file_type()?.is_dir() {
            collect(root, &path, out)?;
        }
    }
    Ok(())
}

/// A digest of everything observable about a tree: each entry's relative path, kind, size,
/// modification time in nanoseconds and (for files) content. Symbolic links are recorded by their
/// target and not followed.
pub fn tree_digest(root: &Path) -> io::Result<u64> {
    let mut entries: Vec<PathBuf> = Vec::new();
    gather(root, &mut entries)?;
    entries.sort();
    let mut all: Vec<u8> = Vec::new();
    for path in entries {
        let relative = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let meta = std::fs::symlink_metadata(&path)?;
        all.extend_from_slice(relative.as_bytes());
        all.push(0);
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        all.extend_from_slice(&mtime.to_be_bytes());
        if meta.file_type().is_symlink() {
            all.push(b'l');
            let target = std::fs::read_link(&path)?;
            all.extend_from_slice(target.to_string_lossy().as_bytes());
        } else if meta.is_dir() {
            all.push(b'd');
        } else {
            all.push(b'f');
            all.extend_from_slice(&meta.len().to_be_bytes());
            all.extend_from_slice(&std::fs::read(&path)?);
        }
        all.push(0);
    }
    Ok(fnv1a64(&all))
}

fn gather(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        out.push(path.clone());
        if entry.file_type()?.is_dir() {
            gather(&path, out)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temp_dir_exists_while_alive_and_is_removed_on_drop() {
        let path;
        {
            let dir = TempDir::new("selftest").expect("create");
            path = dir.path().to_path_buf();
            dir.write("a/b/c.md", b"hello").expect("write");
            assert_eq!(dir.read("a/b/c.md").expect("read"), b"hello");
            assert_eq!(
                dir.list().expect("list"),
                vec!["a".to_string(), "a/b".to_string(), "a/b/c.md".to_string()]
            );
            assert!(path.exists());
        }
        assert!(!path.exists());
    }

    #[test]
    fn two_temp_dirs_never_share_a_path() {
        let a = TempDir::new("same").expect("create");
        let b = TempDir::new("same").expect("create");
        assert_ne!(a.path(), b.path());
    }

    #[test]
    fn tree_digest_is_stable_and_sees_content_changes_and_new_files() {
        let dir = TempDir::new("digest").expect("create");
        dir.write("one.md", b"one").expect("write");
        dir.write("sub/two.md", b"two").expect("write");
        let before = tree_digest(dir.path()).expect("digest");
        assert_eq!(before, tree_digest(dir.path()).expect("digest"));
        dir.write("sub/two.md", b"TWO").expect("write");
        let changed = tree_digest(dir.path()).expect("digest");
        assert_ne!(before, changed);
        dir.write("three.md", b"").expect("write");
        assert_ne!(changed, tree_digest(dir.path()).expect("digest"));
    }
}
