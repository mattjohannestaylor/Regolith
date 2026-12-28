//! The test vault is shipped inside the binary and opened as a temporary copy, deleted when the
//! vault is closed (D266; owner, 2026-12-24, bug fix 2026-12-24).
//!
//! `test_vaults/test_vault_primary/` is a committed fixture: the tests read it, and a manual launch
//! (`cargo run --bin regolith -- test_vaults/test_vault_primary`) used to open it in place. The editor autosaves, so a
//! note typed into that window landed in a tracked file and `git status` did not warn, because the
//! only other thing the app wrote there (`.regolith/`) is ignored.
//!
//! A shipped install has no source checkout and no fixture folder beside the executable, so
//! `crates/app-ui/build.rs` embeds the pristine fixture (everything except `.regolith/` and `.git/`)
//! in the binary. [`open_builtin_path`] and [`open_builtin_in_state_copy`] write that embedded
//! fixture into a fresh temporary copy; [`open_path`] and [`open_path_in_state_copy`] do the same for
//! the repository's own `test_vaults/test_vault_primary` folder when tests hand it over explicitly. Every open is a
//! fresh copy under `<Data>/Cache/test-vaults`, never the repository and never permanently: closing
//! the vault releases the session and deletes the copy, and stale copies left by an interrupted run
//! are swept at start-up. While a copy is open in the running application, another request for the
//! same fixture reuses it so windows share one session.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_fixture.rs"));
}

/// The first line of the fixture vault's `README.md`: how the folder names itself.
pub const MARKER: &str = "# Regolith test vault";

/// The folder under `<Data>/Cache` holding temporary test-vault copies.
const COPIES_DIR: &str = "test-vaults";

/// A fixture copy made by this process and still open, keyed by the canonical repository source
/// (`Some`) or the embedded built-in fixture (`None`).
static ACTIVE: Mutex<Vec<(Option<PathBuf>, PathBuf)>> = Mutex::new(Vec::new());

static NEXT_COPY: AtomicU64 = AtomicU64::new(0);

fn active() -> std::sync::MutexGuard<'static, Vec<(Option<PathBuf>, PathBuf)>> {
    ACTIVE.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// True when `root` is a Regolith source checkout: a `Cargo.toml` and a `crates` folder at its
/// root. The checkout itself is a developer vault (owner, 2026-12-23): a no-argument launch
/// reopened the repository after a dev session, so it is skipped like the fixture beside it and
/// opened only on an explicit ask.
pub fn is_regolith_checkout(root: &Path) -> bool {
    root.join("Cargo.toml").is_file() && root.join("crates").is_dir()
}

/// True when `root` is the repository's fixture vault.
///
/// Four things together: the folder is named `test_vault_primary`, it sits in `test_vaults/`
/// directly under a Regolith source tree ([`is_regolith_checkout`]), and its `README.md` carries
/// [`MARKER`]. The source-tree test keeps a user's own folder with that name, and this module's
/// copies, out of it.
pub fn is_repository_fixture(root: &Path) -> bool {
    if root.file_name().and_then(|name| name.to_str()) != Some("test_vault_primary") {
        return false;
    }
    let Some(folder) = root.parent() else {
        return false;
    };
    if folder.file_name().and_then(|name| name.to_str()) != Some("test_vaults") {
        return false;
    }
    let Some(parent) = folder.parent() else {
        return false;
    };
    if !is_regolith_checkout(parent) {
        return false;
    }
    fs::read_to_string(root.join("README.md"))
        .is_ok_and(|text| text.lines().next().map(str::trim_end) == Some(MARKER))
}

fn copy_name_suffix(name: &str) -> Option<&str> {
    name.strip_prefix("test-vault-")
}

fn is_hex16(suffix: &str) -> bool {
    suffix.len() == 16 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Only the exact `test-vault-<16 hex>` shape [`fresh_copy_path`] writes; a user folder that
/// merely shares the prefix (or a test directory named `test-vault-notes`) is not a fixture copy.
fn is_copy_name(name: &str) -> bool {
    copy_name_suffix(name).is_some_and(is_hex16)
}

fn is_staging_name(name: &str) -> bool {
    copy_name_suffix(name)
        .and_then(|suffix| suffix.strip_suffix(".partial"))
        .is_some_and(is_hex16)
}

/// True when `root` is a copy made under `base` with the `test-vault-<16 hex>` shape. The parent
/// comparison canonicalizes both sides, so a symlinked data folder does not hide a copy.
pub fn is_fixture_copy_at(root: &Path, base: &Path) -> bool {
    let Some(name) = root.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !is_copy_name(name) {
        return false;
    }
    let Some(parent) = root.parent() else {
        return false;
    };
    canonical(parent) == canonical(base)
}

/// The folder holding temporary fixture copies: `<Data>/Cache/test-vaults` (owner, 2026-12-24).
/// `None` when the application has no data folder.
pub fn copies_base() -> Option<PathBuf> {
    crate::applog::cache_dir().map(|cache| cache.join(COPIES_DIR))
}

/// Every folder a fixture copy can sit under: only the cache folder's `test-vaults`. There is no
/// permanent copy and no temp-folder fallback: nothing lives outside the application's data folder.
pub fn fixture_copy_bases() -> Vec<PathBuf> {
    copies_base().into_iter().collect()
}

/// True when `root` is a fixture copy under any of [`fixture_copy_bases`].
pub fn is_fixture_copy(root: &Path) -> bool {
    fixture_copy_bases()
        .iter()
        .any(|base| is_fixture_copy_at(root, base))
}

/// True when `root` is the repository's fixture vault or a copy of the test vault under one of
/// `bases` (D357). The test vault is a developer tool: a no-argument launch must never reopen it
/// by default (it would otherwise stay the newest recent forever after one dev session). Only an
/// explicit ask opens it — a positional argument, the hidden `--test-vault` flag, File → Open
/// test vault, or choosing it in the picker. `bases` is a parameter so tests can name the copies
/// folder they made instead of depending on the process's real data folder.
pub fn is_fixture_vault_with_bases(root: &Path, bases: &[PathBuf]) -> bool {
    is_repository_fixture(root) || bases.iter().any(|base| is_fixture_copy_at(root, base))
}

/// [`is_fixture_vault_with_bases`] at the real [`fixture_copy_bases`].
pub fn is_fixture_vault(root: &Path) -> bool {
    is_fixture_vault_with_bases(root, &fixture_copy_bases())
}

/// A fresh unique path for a temporary copy under `base`. The `test-vault-<16 hex>` shape is what
/// [`is_fixture_copy_at`] recognises; the value is unique for every open, so no permanent copy is
/// ever reused.
fn fresh_copy_path(base: &Path) -> PathBuf {
    loop {
        let n = NEXT_COPY.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seed = format!("{}-{n}-{nanos}", std::process::id());
        let path = base.join(format!("test-vault-{:016x}", fnv1a64(seed.as_bytes())));
        if !path.exists() && !staging_path(&path).exists() {
            return path;
        }
    }
}

fn staging_path(copy: &Path) -> PathBuf {
    copy.with_extension("partial")
}

/// The folder to open for `root`: a fresh temporary copy of the repository's fixture vault, or
/// `root` itself for every other vault. The copy is unique to this call; the caller deletes it when
/// the vault is closed ([`remove_copy`]).
pub fn open_path(root: &Path, base: &Path) -> io::Result<PathBuf> {
    if !is_repository_fixture(root) {
        return Ok(root.to_path_buf());
    }
    fs::create_dir_all(base)?;
    let copy = fresh_copy_path(base);
    copy_vault(root, &copy)?;
    Ok(copy)
}

/// Write the embedded test vault into a fresh `test-vault-<16 hex>` copy under `base`. Unlike
/// [`open_path`], this needs no source folder: it is how the shipped binary's File → Open test
/// vault and `--test-vault` work anywhere.
pub fn open_builtin_path(base: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(base)?;
    let copy = fresh_copy_path(base);
    write_embedded_vault(&copy)?;
    Ok(copy)
}

/// The path of an opened fixture request, and whether this call created the temporary copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedCopy {
    /// The vault folder to open (the copy, or `root` itself for an ordinary vault).
    pub path: PathBuf,
    /// True when this call made a new temporary copy that the caller owns on failure.
    pub fresh: bool,
}

/// [`open_path`] into `<Data>/Cache/test-vaults`, reusing an already-open copy for the same
/// fixture in this process (so a second launch joins the session instead of making a second copy).
pub fn open_path_in_state_copy(root: &Path) -> io::Result<OpenedCopy> {
    if !is_repository_fixture(root) {
        return Ok(OpenedCopy {
            path: root.to_path_buf(),
            fresh: false,
        });
    }
    let key = canonical(root);
    open_in_state_copy(Some(key), |copy| copy_vault(root, copy))
}

/// Open the embedded test vault as a temporary copy under `<Data>/Cache/test-vaults`, reusing the
/// active built-in copy in this process. No source tree or folder beside the executable is needed.
pub fn open_builtin_in_state_copy() -> io::Result<OpenedCopy> {
    open_in_state_copy(None, write_embedded_vault)
}

fn open_in_state_copy(
    key: Option<PathBuf>,
    create: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<OpenedCopy> {
    if let Some(path) = active()
        .iter()
        .find(|(source, copy)| *source == key && copy.is_dir())
        .map(|(_, copy)| copy.clone())
    {
        return Ok(OpenedCopy { path, fresh: false });
    }
    let base = copies_base().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "the application has no data folder for the test vault copy",
        )
    })?;
    fs::create_dir_all(&base)?;
    let copy = fresh_copy_path(&base);
    create(&copy)?;
    let mut active = active();
    active.retain(|(source, _)| *source != key);
    active.push((key, copy.clone()));
    Ok(OpenedCopy {
        path: copy,
        fresh: true,
    })
}

/// [`open_path_in_state_copy`] without the fresh flag.
pub fn open_path_in_state(root: &Path) -> io::Result<PathBuf> {
    Ok(open_path_in_state_copy(root)?.path)
}

fn remove_active_copy(copy: &Path) {
    active().retain(|(_, held)| held != copy);
}

/// Delete a temporary fixture copy under `base`. A path that is not a fixture copy is left alone
/// (`Ok(false)`).
pub fn remove_copy_at(root: &Path, base: &Path) -> io::Result<bool> {
    if !is_fixture_copy_at(root, base) || fs::symlink_metadata(root).is_err() {
        return Ok(false);
    }
    let metadata = fs::symlink_metadata(root)?;
    if metadata.is_dir() {
        fs::remove_dir_all(root)?;
    } else {
        fs::remove_file(root)?;
    }
    remove_active_copy(root);
    Ok(true)
}

/// Delete a temporary fixture copy under any of [`fixture_copy_bases`]. A vault or arbitrary folder
/// is never deleted (`Ok(false)`).
pub fn remove_copy(root: &Path) -> io::Result<bool> {
    for base in fixture_copy_bases() {
        if is_fixture_copy_at(root, &base) {
            return remove_copy_at(root, &base);
        }
    }
    Ok(false)
}

/// Delete stale test-vault copies and half-made staging folders under `base`; returns how many
/// entries were removed. Unrelated folders are never touched.
pub fn cleanup_stale_test_vaults_at(base: &Path) -> io::Result<usize> {
    let entries = match fs::read_dir(base) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_copy_name(&name) && !is_staging_name(&name) {
            continue;
        }
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
        remove_active_copy(&path);
        removed += 1;
    }
    Ok(removed)
}

/// Sweep stale test-vault copies from `<Data>/Cache/test-vaults` at application start-up. Returns
/// how many entries were removed; `0` when there is no data folder or no copies folder yet.
pub fn cleanup_stale_test_vaults() -> io::Result<usize> {
    match copies_base() {
        Some(base) => cleanup_stale_test_vaults_at(&base),
        None => Ok(0),
    }
}

/// The note to focus, moved onto the copy when the vault was copied; unchanged otherwise. A note
/// outside the copied vault is returned as it was, so the caller's own check still reports it.
pub fn map_note(note: Option<&Path>, from: &Path, to: &Path) -> Option<PathBuf> {
    let note = note?;
    if from == to {
        return Some(note.to_path_buf());
    }
    Some(
        note.strip_prefix(from)
            .map_or_else(|_| note.to_path_buf(), |rest| to.join(rest)),
    )
}

/// Write the embedded fixture files and folders into a new copy at `to`, built in its staging
/// folder and renamed into place like [`copy_vault`].
fn write_embedded_vault(to: &Path) -> io::Result<()> {
    let staging = staging_path(to);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let result = (|| -> io::Result<()> {
        for dir in embedded::DIRS {
            fs::create_dir_all(staging.join(dir))?;
        }
        for (rel, bytes) in embedded::FILES {
            let path = staging.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
        }
        fs::rename(&staging, to)
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(())
}

/// Copy a vault: every file, symlink and folder under `from`, without `.regolith/` (a saved layout
/// must not decide the copied session) or `.git/` (a fixture vault has no history to carry).
///
/// The copy is built beside its destination and renamed into place, so a failure part-way leaves
/// nothing that the next open would mistake for a complete copy.
fn copy_vault(from: &Path, to: &Path) -> io::Result<()> {
    let staging = staging_path(to);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let result = copy_tree(from, &staging).and_then(|()| fs::rename(&staging, to));
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".regolith" || name == ".git" {
            continue;
        }
        let source = entry.path();
        let target = to.join(&name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&source, &target)?;
        } else if kind.is_symlink() {
            copy_symlink(&source, &target)?;
        } else {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_symlink(source: &Path, target: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(source)?, target)
}

/// Windows needs a privilege for symbolic links; a fixture vault has none, so the link's contents
/// are copied instead of failing the whole copy.
#[cfg(not(unix))]
fn copy_symlink(source: &Path, target: &Path) -> io::Result<()> {
    fs::copy(source, target).map(|_| ())
}

/// FNV-1a, 64 bit: a stable name helper (std's hasher is not promised to stay the same between
/// releases).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::{
        MARKER, cleanup_stale_test_vaults_at, fnv1a64, is_fixture_copy_at, map_note, open_path,
        remove_copy_at,
    };
    use std::collections::BTreeMap;
    use std::path::Path;

    #[test]
    fn the_marker_is_the_readme_heading() {
        assert_eq!(MARKER, "# Regolith test vault");
    }

    #[test]
    fn the_key_is_stable_and_depends_on_the_bytes() {
        assert_eq!(fnv1a64(b"test-vault"), fnv1a64(b"test-vault"));
        assert_ne!(fnv1a64(b"test-vault"), fnv1a64(b"test-vault "));
    }

    fn repository_fixture_files(root: &Path) -> (Vec<String>, BTreeMap<String, Vec<u8>>) {
        fn walk(
            root: &Path,
            dir: &Path,
            dirs: &mut Vec<String>,
            files: &mut BTreeMap<String, Vec<u8>>,
        ) {
            for entry in std::fs::read_dir(dir).expect("read fixture folder") {
                let entry = entry.expect("fixture entry");
                let name = entry.file_name();
                if name == ".regolith" || name == ".git" {
                    continue;
                }
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .expect("under fixture root")
                    .to_string_lossy()
                    .replace('\\', "/");
                let kind = entry.file_type().expect("fixture file type");
                if kind.is_dir() {
                    dirs.push(rel);
                    walk(root, &path, dirs, files);
                } else {
                    files.insert(rel, std::fs::read(&path).expect("read fixture file"));
                }
            }
        }
        let mut dirs = Vec::new();
        let mut files = BTreeMap::new();
        walk(root, root, &mut dirs, &mut files);
        dirs.sort();
        (dirs, files)
    }

    #[test]
    fn the_embedded_fixture_is_the_repository_test_vault() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("test_vaults")
            .join("test_vault_primary");
        let (dirs, files) = repository_fixture_files(&root);
        let embedded_dirs: Vec<String> = super::embedded::DIRS
            .iter()
            .map(|dir| (*dir).to_string())
            .collect();
        assert_eq!(
            embedded_dirs, dirs,
            "the embedded test vault folder list drifted from test_vaults/test_vault_primary/; rebuild so build.rs embeds the current fixture"
        );
        let embedded_files: BTreeMap<String, Vec<u8>> = super::embedded::FILES
            .iter()
            .map(|(path, bytes)| ((*path).to_string(), bytes.to_vec()))
            .collect();
        assert_eq!(
            embedded_files.keys().collect::<Vec<_>>(),
            files.keys().collect::<Vec<_>>(),
            "the embedded test vault file list drifted from test_vaults/test_vault_primary/"
        );
        for (path, bytes) in &files {
            assert_eq!(
                embedded_files.get(path),
                Some(bytes),
                "the embedded copy of {path} differs from test_vaults/test_vault_primary/; rebuild so build.rs embeds the current fixture"
            );
        }
        assert_eq!(
            files.get("README.md").map(|bytes| {
                String::from_utf8_lossy(bytes)
                    .lines()
                    .next()
                    .map(str::trim_end)
                    .map(str::to_string)
            }),
            Some(Some(MARKER.to_string())),
            "the embedded fixture carries the test-vault marker"
        );
    }

    #[test]
    fn a_note_inside_the_vault_follows_the_copy() {
        let from = Path::new("/repo/test_vaults/test_vault_primary");
        let to = Path::new("/data/Cache/test-vaults/test-vault-0123456789abcdef");
        assert_eq!(
            map_note(Some(&from.join("notes/a.md")), from, to),
            Some(to.join("notes/a.md"))
        );
        assert_eq!(
            map_note(Some(Path::new("/elsewhere/a.md")), from, to),
            Some(Path::new("/elsewhere/a.md").to_path_buf())
        );
        assert_eq!(map_note(None, from, to), None);
        assert_eq!(
            map_note(Some(&from.join("a.md")), from, from),
            Some(from.join("a.md"))
        );
    }

    #[test]
    fn opening_a_fixture_twice_makes_two_independent_copies_that_can_be_removed() {
        use regolith_markdown_testkit::tempdir::TempDir;

        let repo = TempDir::new("fixture-fresh").expect("repo");
        repo.write("Cargo.toml", b"[workspace]\n")
            .expect("manifest");
        repo.write("crates/app/x", b"").expect("crates");
        repo.write(
            "test_vaults/test_vault_primary/README.md",
            b"# Regolith test vault\n",
        )
        .expect("marker");
        repo.write("test_vaults/test_vault_primary/One.md", b"# One\n")
            .expect("note");
        let root = repo.path().join("test_vaults").join("test_vault_primary");
        let base = TempDir::new("fixture-fresh-base").expect("base");

        let first = open_path(&root, base.path()).expect("first copy");
        let second = open_path(&root, base.path()).expect("second copy");
        assert_ne!(first, second, "every open gets its own temporary copy");
        assert!(is_fixture_copy_at(&first, base.path()));
        assert!(is_fixture_copy_at(&second, base.path()));

        std::fs::write(first.join("One.md"), b"# Edited\n").expect("edit copy");
        assert_eq!(
            std::fs::read(second.join("One.md")).expect("second note"),
            b"# One\n",
            "the other copy starts from the committed bytes"
        );
        assert_eq!(
            std::fs::read(root.join("One.md")).expect("source note"),
            b"# One\n"
        );

        assert!(remove_copy_at(&first, base.path()).expect("remove first"));
        assert!(!first.exists());
        assert!(second.is_dir(), "removing one copy leaves the other");
        assert!(remove_copy_at(&second, base.path()).expect("remove second"));
        assert!(!second.exists());
        assert!(
            !remove_copy_at(&root, base.path()).expect("not a copy"),
            "the repository vault is never removed"
        );
        assert!(root.is_dir());
    }

    #[test]
    fn stale_copies_and_partial_folders_are_swept_but_unrelated_folders_stay() {
        use regolith_markdown_testkit::tempdir::TempDir;

        let base = TempDir::new("fixture-sweep-base").expect("base");
        for name in [
            "test-vault-0123456789abcdef",
            "test-vault-fedcba9876543210.partial",
        ] {
            std::fs::create_dir_all(base.path().join(name).join("inner")).expect("stale dir");
        }
        let keep = base.path().join("test-vault-notes");
        std::fs::create_dir_all(&keep).expect("unrelated folder");
        let loose = base.path().join("notes.md");
        std::fs::write(&loose, b"keep").expect("unrelated file");
        assert_eq!(cleanup_stale_test_vaults_at(base.path()).expect("sweep"), 2);
        assert!(!base.path().join("test-vault-0123456789abcdef").exists());
        assert!(
            !base
                .path()
                .join("test-vault-fedcba9876543210.partial")
                .exists()
        );
        assert!(keep.is_dir(), "a folder merely sharing the prefix stays");
        assert!(loose.is_file(), "unrelated files stay");
        assert_eq!(
            cleanup_stale_test_vaults_at(&base.path().join("missing")).expect("absent base"),
            0
        );
    }
}
