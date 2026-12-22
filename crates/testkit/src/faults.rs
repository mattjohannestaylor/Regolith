//! Fault injection for disk operations (section 7.1, AC-VLT-2).
//!
//! The vault performs all its I/O through the `FileSystem` trait of `vault-core`. [`StdFs`] is that
//! trait on the real disk. [`FaultInjectingFs`] wraps any `FileSystem` and, after a chosen number of
//! mutating operations, refuses every further mutation. That models a process killed at that point:
//! operations before it happened, operations after it never do, and so no cleanup code runs either.
//! A test then looks at the disk directly and checks the invariant (a saved file is entirely old or
//! entirely new, and no leftover is mistaken for a note).
//!
//! Reads are never failed: after a crash the test reads the disk itself, and a vault that keeps
//! reading is realistic until the process dies.
//!
//! What this does not cover: the git snapshot (libgit2 does its own I/O) and power loss that loses
//! data the operating system had acknowledged. Both need other tools (7.1 lists them).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use regolith_markdown_vault_core::{DirEntryInfo, FileMeta, FileSystem};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The real disk, through the standard library.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdFs;

fn nanos(time: std::io::Result<std::time::SystemTime>) -> i128 {
    match time {
        Ok(t) => match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        },
        Err(_) => 0,
    }
}

impl FileSystem for StdFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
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
        std::fs::canonicalize(path)
    }

    fn create_temp_file(&self, dir: &Path, stem: &str) -> io::Result<PathBuf> {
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
        std::fs::rename(from, to)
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

/// When to "crash".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultPlan {
    /// Let this many mutating operations happen, then refuse all further ones. `None` never crashes
    /// (use it to count the operations of a successful run).
    pub crash_after: Option<usize>,
}

impl FaultPlan {
    /// Never crash.
    pub const NEVER: FaultPlan = FaultPlan { crash_after: None };

    /// Crash after `n` mutating operations.
    pub fn after(n: usize) -> FaultPlan {
        FaultPlan {
            crash_after: Some(n),
        }
    }
}

/// A `FileSystem` that fails like a dying process. To keep reading its counters while a vault owns
/// it, use [`SharedFaultFs`].
pub struct FaultInjectingFs<F: FileSystem> {
    inner: F,
    plan: FaultPlan,
    operations: AtomicUsize,
    crashed: AtomicBool,
    log: Mutex<Vec<String>>,
}

impl<F: FileSystem> FaultInjectingFs<F> {
    /// Wrap `inner` with `plan`.
    pub fn new(inner: F, plan: FaultPlan) -> Self {
        FaultInjectingFs {
            inner,
            plan,
            operations: AtomicUsize::new(0),
            crashed: AtomicBool::new(false),
            log: Mutex::new(Vec::new()),
        }
    }

    /// Mutating operations attempted so far, including the refused ones.
    pub fn operations(&self) -> usize {
        self.operations.load(Ordering::SeqCst)
    }

    /// Whether the plan has fired.
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::SeqCst)
    }

    /// The names of the mutating operations attempted, in order (`rename`, `sync_dir`, ...).
    pub fn log(&self) -> Vec<String> {
        match self.log.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn gate(&self, operation: &str) -> io::Result<()> {
        let n = self.operations.fetch_add(1, Ordering::SeqCst);
        match self.log.lock() {
            Ok(mut guard) => guard.push(operation.to_string()),
            Err(poisoned) => poisoned.into_inner().push(operation.to_string()),
        }
        if let Some(limit) = self.plan.crash_after
            && n >= limit
        {
            self.crashed.store(true, Ordering::SeqCst);
            return Err(io::Error::other(format!(
                "injected crash before {operation} (mutating operation {n})"
            )));
        }
        Ok(())
    }
}

impl<F: FileSystem> FileSystem for FaultInjectingFs<F> {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn metadata(&self, path: &Path) -> io::Result<FileMeta> {
        self.inner.metadata(path)
    }
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntryInfo>> {
        self.inner.read_dir(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn create_temp_file(&self, dir: &Path, stem: &str) -> io::Result<PathBuf> {
        self.gate("create_temp_file")?;
        self.inner.create_temp_file(dir, stem)
    }
    fn inherit(&self, from: &Path, temp: &Path) {
        self.inner.inherit(from, temp)
    }
    fn write_all(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.gate("write_all")?;
        self.inner.write_all(path, bytes)
    }
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.gate("sync_file")?;
        self.inner.sync_file(path)
    }
    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        self.gate("set_mode")?;
        self.inner.set_mode(path, mode)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.gate("rename")?;
        self.inner.rename(from, to)
    }
    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        self.gate("sync_dir")?;
        self.inner.sync_dir(dir)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.gate("remove_file")?;
        self.inner.remove_file(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.gate("create_dir_all")?;
        self.inner.create_dir_all(path)
    }
}

/// A cloneable handle on a [`FaultInjectingFs`], so a test can give the vault one clone (as a
/// `Box<dyn FileSystem>`) and keep another to read the counters afterwards. (A newtype, because
/// Rust's orphan rule forbids implementing `FileSystem` for `Arc<...>` directly.)
pub struct SharedFaultFs<F: FileSystem>(std::sync::Arc<FaultInjectingFs<F>>);

impl<F: FileSystem> Clone for SharedFaultFs<F> {
    fn clone(&self) -> Self {
        SharedFaultFs(std::sync::Arc::clone(&self.0))
    }
}

impl<F: FileSystem> SharedFaultFs<F> {
    /// Wrap `inner` with `plan` behind a shared handle.
    pub fn new(inner: F, plan: FaultPlan) -> Self {
        SharedFaultFs(std::sync::Arc::new(FaultInjectingFs::new(inner, plan)))
    }

    /// Mutating operations attempted so far.
    pub fn operations(&self) -> usize {
        self.0.operations()
    }

    /// Whether the plan has fired.
    pub fn crashed(&self) -> bool {
        self.0.crashed()
    }

    /// The mutating operations attempted, in order.
    pub fn log(&self) -> Vec<String> {
        self.0.log()
    }
}

impl<F: FileSystem> FileSystem for SharedFaultFs<F> {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }
    fn metadata(&self, path: &Path) -> io::Result<FileMeta> {
        self.0.metadata(path)
    }
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntryInfo>> {
        self.0.read_dir(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.0.canonicalize(path)
    }
    fn create_temp_file(&self, dir: &Path, stem: &str) -> io::Result<PathBuf> {
        self.0.create_temp_file(dir, stem)
    }
    fn inherit(&self, from: &Path, temp: &Path) {
        self.0.inherit(from, temp)
    }
    fn write_all(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(path, bytes)
    }
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.0.sync_file(path)
    }
    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        self.0.set_mode(path, mode)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        self.0.sync_dir(dir)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.0.create_dir_all(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::TempDir;

    /// The vault's save protocol, written out against the trait, to test the injector with.
    fn save(fs: &dyn FileSystem, target: &Path, bytes: &[u8]) -> io::Result<()> {
        let dir = target.parent().expect("a parent directory");
        let stem = target
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned();
        let tmp = fs.create_temp_file(dir, &stem)?;
        fs.write_all(&tmp, bytes)?;
        fs.sync_file(&tmp)?;
        fs.rename(&tmp, target)?;
        fs.sync_dir(dir)
    }

    #[test]
    fn std_fs_saves_reads_and_lists() {
        let dir = TempDir::new("stdfs").expect("temp dir");
        let target = dir.path().join("n.md");
        std::fs::write(&target, b"old").expect("write");
        StdFs
            .create_dir_all(&dir.path().join("sub/deeper"))
            .expect("mkdir");
        save(&StdFs, &target, b"new").expect("save");
        assert_eq!(StdFs.read(&target).expect("read"), b"new");
        let mut names: Vec<(String, bool)> = StdFs
            .read_dir(dir.path())
            .expect("list")
            .into_iter()
            .map(|e| (e.name, e.is_dir))
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![("n.md".to_string(), false), ("sub".to_string(), true)],
            "no temp file is left after a clean save"
        );
        let meta = StdFs.metadata(&target).expect("metadata");
        assert_eq!((meta.size, meta.is_dir, meta.is_symlink), (3, false, false));
        assert!(meta.mtime_ns > 0);
        StdFs.remove_file(&target).expect("remove");
        assert!(StdFs.read(&target).is_err());
    }

    #[test]
    fn temp_files_use_the_agreed_name_and_never_collide() {
        let dir = TempDir::new("tmpnames").expect("temp dir");
        let a = StdFs.create_temp_file(dir.path(), "n.md").expect("temp");
        let b = StdFs.create_temp_file(dir.path(), "n.md").expect("temp");
        assert_ne!(a, b);
        for p in [&a, &b] {
            let name = p.file_name().expect("name").to_string_lossy().into_owned();
            assert!(name.starts_with(".n.md.regolith-tmp-"), "{name}");
        }
    }

    #[test]
    fn a_successful_run_is_counted_and_logged_in_protocol_order() {
        let dir = TempDir::new("count").expect("temp dir");
        let fs = FaultInjectingFs::new(StdFs, FaultPlan::NEVER);
        save(&fs, &dir.path().join("n.md"), b"x").expect("save");
        assert_eq!(fs.operations(), 5);
        assert_eq!(
            fs.log(),
            [
                "create_temp_file",
                "write_all",
                "sync_file",
                "rename",
                "sync_dir"
            ]
        );
        assert!(!fs.crashed());
    }

    #[test]
    fn a_crash_stops_every_later_mutation_and_only_those() {
        let dir = TempDir::new("crash").expect("temp dir");
        let target = dir.path().join("n.md");
        std::fs::write(&target, b"old").expect("write");
        // Crash after two operations: the temp file exists and is written, but never renamed.
        let fs = FaultInjectingFs::new(StdFs, FaultPlan::after(2));
        let err = save(&fs, &target, b"new").expect_err("the plan fires");
        assert!(
            err.to_string().contains("injected crash before sync_file"),
            "{err}"
        );
        assert!(fs.crashed());
        assert_eq!(
            std::fs::read(&target).expect("read"),
            b"old",
            "the target is untouched"
        );
        assert_eq!(fs.read(&target).expect("reads still work"), b"old");
        let leftovers: Vec<String> = dir
            .list()
            .expect("list")
            .into_iter()
            .filter(|p| p.contains("regolith-tmp"))
            .collect();
        assert_eq!(
            leftovers.len(),
            1,
            "a crash leaves the temp file behind: {leftovers:?}"
        );
        assert!(
            fs.remove_file(&dir.path().join(&leftovers[0])).is_err(),
            "no cleanup runs after a crash"
        );
        assert_eq!(fs.operations(), 4, "refused operations are counted too");
    }

    #[test]
    fn crashing_at_every_point_leaves_the_file_old_or_new_with_the_helper_protocol() {
        // The same sweep AC-VLT-2 runs against the real vault, here against the reference protocol.
        let steps = {
            let dir = TempDir::new("sweep-count").expect("temp dir");
            let fs = FaultInjectingFs::new(StdFs, FaultPlan::NEVER);
            save(&fs, &dir.path().join("n.md"), b"new").expect("save");
            fs.operations()
        };
        for crash_after in 0..=steps {
            let dir = TempDir::new("sweep").expect("temp dir");
            let target = dir.path().join("n.md");
            std::fs::write(&target, b"old").expect("write");
            let fs = FaultInjectingFs::new(StdFs, FaultPlan::after(crash_after));
            let _ = save(&fs, &target, b"new");
            let content = std::fs::read(&target).expect("the target always exists");
            assert!(
                content == b"old" || content == b"new",
                "crash after {crash_after} left {content:?}"
            );
            if crash_after >= steps {
                assert_eq!(content, b"new");
            }
        }
    }

    #[test]
    fn a_shared_wrapper_can_be_handed_to_a_vault_and_inspected_afterwards() {
        let dir = TempDir::new("shared").expect("temp dir");
        let shared = SharedFaultFs::new(StdFs, FaultPlan::NEVER);
        let boxed: Box<dyn FileSystem> = Box::new(shared.clone());
        save(boxed.as_ref(), &dir.path().join("n.md"), b"x").expect("save");
        assert_eq!(shared.operations(), 5);
    }
}
