//! Writing files outside the session's own save path (D360): boards of pictures, exports, printed
//! PDFs, loose files and the trash. A file is always whole or not there, is on the disk when the call
//! returns, and is replaced only when the caller says so.

use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Write and sync a temporary file beside `target`. Its name is short and fixed, so a target near the
/// file system's name limit still has room for it.
fn write_temp(dir: &Path, bytes: &[u8]) -> Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = dir.join(format!(
        ".regolith-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
    match written {
        Ok(()) => Ok(temp),
        Err(e) => {
            let _ = fs::remove_file(&temp);
            Err(e)
        }
    }
}

fn folder_of(target: &Path) -> &Path {
    match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Make a rename or a new name in `dir` survive a power cut. Windows has no such call.
fn sync_folder(dir: &Path) -> Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// On Windows `rename` replaces an existing destination. To create a name without ever replacing
/// someone else's file when a file system has no hard links (FAT/exFAT), claim the name first with
/// an exclusive create, then rename over our own empty placeholder. Any rename failure removes the
/// placeholder again.
#[cfg(windows)]
pub(crate) fn rename_new_windows(from: &Path, to: &Path) -> Result<()> {
    let placeholder = OpenOptions::new().write(true).create_new(true).open(to)?;
    drop(placeholder);
    if let Err(error) = fs::rename(from, to) {
        let _ = fs::remove_file(to);
        return Err(error);
    }
    Ok(())
}

/// Create `target`. `AlreadyExists` when something has that name; it is never replaced.
pub fn write_new(target: &Path, bytes: &[u8]) -> Result<()> {
    let dir = folder_of(target);
    let temp = write_temp(dir, bytes)?;
    // A hard link refuses an existing target in one step. A file system without links (FAT) gets a
    // check and a rename.
    let placed = match fs::hard_link(&temp, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        Err(_) if fs::symlink_metadata(target).is_ok() => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => {
            #[cfg(windows)]
            {
                rename_new_windows(&temp, target)
            }
            #[cfg(not(windows))]
            {
                fs::rename(&temp, target)
            }
        }
    };
    let _ = fs::remove_file(&temp);
    placed?;
    sync_folder(dir)
}

/// Replace `target`, or create it. A link stays a link, and the file keeps its permissions.
pub fn replace(target: &Path, bytes: &[u8]) -> Result<()> {
    let target = match fs::canonicalize(target) {
        Ok(real) => real,
        Err(e) if e.kind() == ErrorKind::NotFound => target.to_path_buf(),
        Err(e) => return Err(e),
    };
    let dir = folder_of(&target);
    let temp = write_temp(dir, bytes)?;
    let placed = match fs::metadata(&target) {
        Ok(meta) => fs::set_permissions(&temp, meta.permissions()),
        Err(_) => Ok(()),
    }
    .and_then(|()| fs::rename(&temp, &target));
    if let Err(e) = placed {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    sync_folder(dir)
}

/// Create `<stem>.<extension>` in `dir`, or `<stem>-2.<extension>` and so on when that is taken.
/// Returns the path written.
pub fn write_beside(dir: &Path, stem: &str, extension: &str, bytes: &[u8]) -> Result<PathBuf> {
    for n in 1..10_000 {
        let name = match n {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem}-{n}.{extension}"),
        };
        let path = dir.join(name);
        match write_new(&path, bytes) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(Error::new(ErrorKind::AlreadyExists, "no free name"))
}

/// As [`write_beside`], for a whole file name such as `photo-edited.png`.
pub fn write_beside_named(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "bin"));
    write_beside(dir, stem, extension, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    fn names(dir: &TempDir) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir.path())
            .expect("list")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_new_file_never_replaces_one() {
        let dir = TempDir::new("durable_new").expect("temp dir");
        let path = dir.path().join("a.pdf");
        write_new(&path, b"one").expect("create");
        let refused = write_new(&path, b"two").expect_err("taken");
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists);
        assert_eq!(
            write_beside(dir.path(), "a", "pdf", b"two").expect("beside"),
            dir.path().join("a-2.pdf")
        );
        assert_eq!(dir.read("a.pdf").expect("read"), b"one");
        assert_eq!(names(&dir), ["a-2.pdf", "a.pdf"], "no temporary file stays");
    }

    #[cfg(unix)]
    #[test]
    fn replacing_keeps_the_link_and_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("durable_replace").expect("temp dir");
        dir.write("real.md", b"old").expect("write");
        let (real, link) = (dir.path().join("real.md"), dir.path().join("link.md"));
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("mode");
        std::os::unix::fs::symlink("real.md", &link).expect("link");
        replace(&link, b"new").expect("replace");
        assert_eq!(fs::read(&real).expect("read"), b"new");
        assert!(fs::symlink_metadata(&link).expect("link").is_symlink());
        assert_eq!(
            fs::metadata(&real).expect("meta").permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(names(&dir), ["link.md", "real.md"]);
    }

    #[test]
    fn a_name_at_the_limit_can_be_written() {
        let dir = TempDir::new("durable_long").expect("temp dir");
        let path = dir.path().join(format!("{}.md", "n".repeat(252)));
        write_new(&path, b"x").expect("create");
        replace(&path, b"y").expect("replace");
        assert_eq!(fs::read(&path).expect("read"), b"y");
    }
}
