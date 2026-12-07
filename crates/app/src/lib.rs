//! Process startup coordination for Regolith (REQ-WIN-4 / D186).
//!
//! The GUI entry point and headless acceptance tests call the same fail-closed single-instance decision.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use regolith_markdown_workspace::{
    Instance, InstanceOptions, LaunchRequest, PrimaryInstance, WorkspaceError, acquire_instance,
};

/// Validate and anchor a launch vault before IPC, logging or window I/O (REQ-OFF-1 / D184).
/// The `Logs` folder at the root of the source tree `manifest_dir` (a crate's `CARGO_MANIFEST_DIR`, two levels
/// below the root) if that tree is still there: a `Cargo.toml` and a `crates` folder at the root. A binary that has
/// left its source tree — an installed one, or one whose tree was removed — gets `None` and logs to the platform's
/// state folder instead (REL-3).
pub fn repo_logs_at(manifest_dir: &Path) -> Option<PathBuf> {
    let repo =
        regolith_markdown_vault_core::canonical_path(manifest_dir.join("..").join("..")).ok()?;
    (repo.join("Cargo.toml").is_file() && repo.join("crates").is_dir()).then(|| repo.join("Logs"))
}

pub fn local_vault_root(root: &Path) -> Result<PathBuf, WorkspaceError> {
    regolith_markdown_vault_core::validate_vault_root(root)
        .map_err(|error| WorkspaceError::InvalidSetting(error.to_string()))
}

/// What a launch argument names (D250): the vault folder, and the note to focus when the argument
/// was a file. Locality is checked on the argument before any filesystem access (REQ-OFF-1); the
/// caller still validates the returned folder with [`local_vault_root`].
pub fn launch_target(
    arg: &Path,
    home: Option<&Path>,
) -> Result<(PathBuf, Option<PathBuf>), WorkspaceError> {
    let anchored = local_vault_root(arg)?;
    if anchored.is_file() {
        let note = regolith_markdown_vault_core::canonical_path(&anchored).unwrap_or(anchored);
        let vault = vault_for_file(&note, home);
        Ok((vault, Some(note)))
    } else {
        Ok((anchored, None))
    }
}

/// The vault a note file belongs to (D250, VAULT-6): walking up from the file's folder, the first
/// folder holding `.regolith/` or `.obsidian/`, else the file's own folder. Only folders strictly
/// below `home` are tried, so a marker in the home folder (or above it) never turns the whole home
/// into a vault; for a file outside `home` the walk stops before the filesystem root.
pub fn vault_for_file(file: &Path, home: Option<&Path>) -> PathBuf {
    let parent = file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| file.to_path_buf());
    let below_home = home.filter(|h| parent.starts_with(h));
    let mut dir = Some(parent.as_path());
    while let Some(d) = dir {
        match below_home {
            Some(h) if d == h || !d.starts_with(h) => break,
            None if d.parent().is_none() => break,
            _ => {}
        }
        if d.join(".regolith").is_dir() || d.join(".obsidian").is_dir() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    parent
}

/// Acquire the primary instance or forward this launch to it.
///
/// `start_window` is called exactly once for the primary, with its listener. A forwarded launch returns
/// `Ok(false)` without starting a window. Every acquisition error is returned unchanged: callers must not
/// treat an IPC failure as permission to start a duplicate primary (D186).
pub fn start_instance(
    options: &InstanceOptions,
    request: &LaunchRequest,
    start_window: impl FnOnce(Option<Box<dyn PrimaryInstance>>),
) -> Result<bool, WorkspaceError> {
    match acquire_instance(options, request)? {
        Instance::Forwarded => Ok(false),
        Instance::Primary(primary) => {
            start_window(Some(primary));
            Ok(true)
        }
    }
}
