//! The repository's fixture vault is opened as a copy (D266).
//!
//! `test-vault/` is a committed fixture: the tests read it, and a manual launch
//! (`cargo run --bin regolith -- test-vault`) used to open it in place. The editor autosaves, so a
//! note typed into that window landed in a tracked file and `git status` did not warn, because the
//! only other thing the app wrote there (`.regolith/`) is ignored.
//!
//! Every path that opens a vault now calls [`open_path`]: it returns a copy of the repository's
//! fixture vault, and the vault itself for anything else. The copy is made once and reused, so notes
//! edited in a manual session survive a restart; deleting the copy starts again from the committed
//! files. The copy lives in the application's state folder, not in the repository.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The first line of the fixture vault's `README.md`: how the folder names itself.
pub const MARKER: &str = "# Regolith test vault";

/// True when `root` is the repository's fixture vault.
///
/// Three things together: the folder is named `test-vault`, it sits directly beside a Regolith
/// source tree (`Cargo.toml` and `crates/`), and its `README.md` carries [`MARKER`]. The source-tree
/// test keeps a user's own `test-vault` folder, and this module's copies (whose parent is the state
/// folder), out of it.
pub fn is_repository_fixture(root: &Path) -> bool {
    if root.file_name().and_then(|name| name.to_str()) != Some("test-vault") {
        return false;
    }
    let Some(parent) = root.parent() else {
        return false;
    };
    if !parent.join("Cargo.toml").is_file() || !parent.join("crates").is_dir() {
        return false;
    }
    fs::read_to_string(root.join("README.md"))
        .is_ok_and(|text| text.lines().next().map(str::trim_end) == Some(MARKER))
}

/// Where the copy of `root` lives under `base`: stable for a source folder, so a second launch opens
/// the same copy.
pub fn copy_path(root: &Path, base: &Path) -> PathBuf {
    let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    base.join(format!(
        "test-vault-{:016x}",
        fnv1a64(canonical.to_string_lossy().as_bytes())
    ))
}

/// The folder to open for `root`: a scratch copy of the repository's fixture vault, made on first
/// use, or `root` itself for every other vault.
pub fn open_path(root: &Path, base: &Path) -> io::Result<PathBuf> {
    if !is_repository_fixture(root) {
        return Ok(root.to_path_buf());
    }
    let copy = copy_path(root, base);
    if !copy.is_dir() {
        copy_vault(root, &copy)?;
    }
    Ok(copy)
}

/// [`open_path`] with the application's state folder as the base (`<state>/vault-copies`), or the
/// platform's temp folder when there is no state folder.
pub fn open_path_in_state(root: &Path) -> io::Result<PathBuf> {
    let base = crate::applog::state_dir()
        .map(|dir| dir.join("vault-copies"))
        .unwrap_or_else(std::env::temp_dir);
    open_path(root, &base)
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

/// Copy a vault: every file, symlink and folder under `from`, without `.regolith/` (a saved layout
/// must not decide the copied session) or `.git/` (a fixture vault has no history to carry).
///
/// The copy is built beside its destination and renamed into place, so a failure part-way leaves
/// nothing that the next [`open_path`] would mistake for a complete copy.
fn copy_vault(from: &Path, to: &Path) -> io::Result<()> {
    let staging = to.with_extension("partial");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    copy_tree(from, &staging)?;
    if let Err(error) = fs::rename(&staging, to) {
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

/// FNV-1a, 64 bit: a stable name for a source folder across runs and machines (std's hasher is not
/// promised to stay the same between releases).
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
    use super::{MARKER, fnv1a64, map_note};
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

    #[test]
    fn a_note_inside_the_vault_follows_the_copy() {
        let from = Path::new("/repo/test-vault");
        let to = Path::new("/state/vault-copies/test-vault-1");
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
}
