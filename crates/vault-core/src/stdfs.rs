//! The standard-library implementation of [`FileSystem`] (the real disk).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::contract::{DirEntryInfo, FileMeta, FileSystem};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The pauses between the tries of a rename that Windows refused because another program has the target open, in
/// milliseconds: about 0.6 s in all. `[A]`: not measured.
const RENAME_RETRY_MS: [u64; 6] = [10, 20, 40, 80, 160, 320];

/// Whether a failed rename failed only because another program has the file open at this moment, so that trying again a
/// little later can succeed. On Windows a rename over a file that an indexer, a virus scanner or another editor holds
/// open without sharing deletion is refused with access denied (5), a sharing violation (32) or a lock violation (33); a
/// reader that has it open for a moment is common, and a save that fails on it loses the user's work for nothing.
/// Everywhere else a refused rename is a real failure, and is not retried.
fn is_busy_rename_error(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// Run `rename`, and again after each pause of [`RENAME_RETRY_MS`] while `busy` says the failure can pass. The error
/// of the last try is returned when the pauses run out. `pause` is `std::thread::sleep`, or a recorder in a test.
fn rename_with_retry(
    mut rename: impl FnMut() -> io::Result<()>,
    busy: impl Fn(&io::Error) -> bool,
    mut pause: impl FnMut(std::time::Duration),
) -> io::Result<()> {
    let mut pauses = RENAME_RETRY_MS.iter();
    loop {
        match rename() {
            Err(e) if busy(&e) => match pauses.next() {
                Some(ms) => pause(std::time::Duration::from_millis(*ms)),
                None => return Err(e),
            },
            other => return other,
        }
    }
}

/// The real disk.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StdFileSystem;

fn nanos(time: io::Result<std::time::SystemTime>) -> i128 {
    match time {
        Ok(t) => match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        },
        Err(_) => 0,
    }
}

impl FileSystem for StdFileSystem {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn created_ns(&self, path: &Path) -> io::Result<Option<i128>> {
        // `Metadata::created` is available on Linux, Windows and macOS; some file systems and
        // older kernels return an error for birth time, which is reported as `None`.
        let m = std::fs::metadata(path)?;
        Ok(m.created().ok().map(|t| nanos(Ok(t))))
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMeta> {
        let m = std::fs::symlink_metadata(path)?;
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            Some(m.permissions().mode())
        };
        #[cfg(not(unix))]
        let mode = None;
        Ok(FileMeta {
            size: m.len(),
            mtime_ns: nanos(m.modified()),
            is_dir: m.is_dir(),
            is_symlink: m.file_type().is_symlink(),
            mode,
        })
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntryInfo>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            out.push(DirEntryInfo {
                name: entry.file_name().to_string_lossy().into_owned(),
                is_dir: entry.file_type()?.is_dir(),
            });
        }
        Ok(out)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        crate::canonical::canonical_path(path)
    }

    fn create_temp_file(&self, dir: &Path, stem: &str) -> io::Result<PathBuf> {
        // The suffix must fit: a note may use the whole 255 bytes a name can have (D12).
        let stem = &stem[..stem.floor_char_boundary(150)];
        loop {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!(".{stem}.regolith-tmp-{}-{n}", std::process::id()));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_) => return Ok(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn inherit(&self, from: &Path, temp: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
            if let (Ok(old), Ok(new)) = (std::fs::metadata(from), std::fs::metadata(temp)) {
                if old.gid() != new.gid() {
                    let _ = chown(temp, None, Some(old.gid()));
                }
                // Only the superuser may give a file away.
                if old.uid() != new.uid() {
                    let _ = chown(temp, Some(old.uid()), None);
                }
            }
            #[cfg(target_os = "linux")]
            crate::attributes::copy(from, temp);
            let _ = std::fs::set_permissions(temp, std::fs::Permissions::from_mode(0o600));
        }
        #[cfg(not(unix))]
        let _ = (from, temp);
    }

    fn write_all(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .sync_all()
    }

    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        }
        #[cfg(not(unix))]
        {
            let _ = (path, mode);
            Ok(())
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename_with_retry(
            || std::fs::rename(from, to),
            is_busy_rename_error,
            std::thread::sleep,
        )
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        // A second name for the file refuses a taken one in a single step, which a check followed by
        // a rename does not. Where the file system has no hard links (FAT), or for a folder, the
        // check is all there is.
        match std::fs::hard_link(from, to) {
            Ok(()) => std::fs::remove_file(from).inspect_err(|_| {
                let _ = std::fs::remove_file(to);
            }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            Err(_) if std::fs::symlink_metadata(to).is_ok() => {
                Err(io::ErrorKind::AlreadyExists.into())
            }
            // Windows' `rename` replaces an existing destination, so the fallback for a file system
            // without hard links (exFAT/FAT) must claim the name exclusively first. The placeholder
            // is our own file; a rename failure removes it again instead of leaving an empty note.
            #[cfg(windows)]
            Err(_) => {
                let placeholder = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(to)?;
                drop(placeholder);
                if let Err(error) = self.rename(from, to) {
                    let _ = std::fs::remove_file(to);
                    return Err(error);
                }
                Ok(())
            }
            Err(_) => self.rename(from, to),
        }
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            std::fs::File::open(dir)?.sync_all()
        }
        #[cfg(not(unix))]
        {
            let _ = dir;
            Ok(())
        }
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;
    use std::time::Duration;

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_being_saved_can_only_be_read_by_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_root().join(format!("regolith-inherit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let note = dir.join("n.md");
        std::fs::write(&note, "private").expect("note");
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let temp = StdFileSystem.create_temp_file(&dir, "n.md").expect("temp");
        StdFileSystem.inherit(&note, &temp);
        let mode = std::fs::metadata(&temp).expect("temp").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn busy() -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, "held open")
    }

    #[test]
    fn a_rename_that_is_busy_is_tried_again_after_a_pause_and_then_succeeds() {
        let mut calls = 0;
        let mut pauses = Vec::new();
        let result = rename_with_retry(
            || {
                calls += 1;
                if calls < 3 { Err(busy()) } else { Ok(()) }
            },
            |_| true,
            |d| pauses.push(d),
        );
        assert!(result.is_ok());
        assert_eq!(calls, 3);
        assert_eq!(
            pauses,
            vec![Duration::from_millis(10), Duration::from_millis(20)]
        );
    }

    #[test]
    fn a_rename_that_stays_busy_gives_up_with_its_error_after_every_pause() {
        let mut pauses = Vec::new();
        let result = rename_with_retry(|| Err(busy()), |_| true, |d| pauses.push(d));
        assert_eq!(
            result.expect_err("still busy").kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(pauses.len(), RENAME_RETRY_MS.len());
    }

    #[test]
    fn a_rename_that_is_not_busy_fails_at_once() {
        let mut calls = 0;
        let mut pauses = Vec::new();
        let result = rename_with_retry(
            || {
                calls += 1;
                Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
            },
            |_| false,
            |d| pauses.push(d),
        );
        assert!(result.is_err());
        assert_eq!((calls, pauses.len()), (1, 0));
    }

    #[test]
    fn only_windows_treats_access_denied_as_a_file_held_open() {
        let denied = io::Error::from_raw_os_error(5);
        assert_eq!(is_busy_rename_error(&denied), cfg!(windows));
        let not_found = io::Error::from_raw_os_error(2);
        assert!(!is_busy_rename_error(&not_found));
    }

    #[test]
    fn the_real_rename_replaces_an_existing_file() {
        let dir = scratch_root().join(format!("regolith-stdfs-rename-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let (from, to) = (dir.join("new"), dir.join("old"));
        std::fs::write(&from, b"new").expect("write");
        std::fs::write(&to, b"old").expect("write");
        StdFileSystem
            .rename(&from, &to)
            .expect("rename over an existing file");
        assert_eq!(std::fs::read(&to).expect("read"), b"new");
        assert!(!from.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_new_refuses_an_existing_target_and_moves_to_a_free_name() {
        let dir = scratch_root().join(format!("regolith-stdfs-rename-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let (from, taken, free) = (dir.join("new"), dir.join("taken"), dir.join("free"));
        std::fs::write(&from, b"new").expect("write");
        std::fs::write(&taken, b"old").expect("write");
        let refused = StdFileSystem
            .rename_new(&from, &taken)
            .expect_err("a taken name must be refused");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&taken).expect("read"), b"old");
        assert!(from.is_file(), "the refused source stays where it was");
        StdFileSystem
            .rename_new(&from, &free)
            .expect("a free name accepts the file");
        assert_eq!(std::fs::read(&free).expect("read"), b"new");
        assert!(!from.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
