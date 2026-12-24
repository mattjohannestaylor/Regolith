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
/// left its source tree — an installed one, or one whose tree was removed — gets `None` and logs elsewhere
/// (REL-3). The binary's caller gates this dev convenience behind `debug_assertions` (audit F4, D356), so
/// only a debug build uses the builder's tree; a release binary logs to `Data/Logs` beside its own executable
/// ([`exe_logs_at`], owner 2026-12-24) or, when that folder cannot be written, to a stderr sink rather than
/// writing outside its install directory. This function itself stays the pure probe its tests pin.
pub fn repo_logs_at(manifest_dir: &Path) -> Option<PathBuf> {
    let repo =
        regolith_markdown_vault_core::canonical_path(manifest_dir.join("..").join("..")).ok()?;
    (repo.join("Cargo.toml").is_file() && repo.join("crates").is_dir()).then(|| repo.join("Logs"))
}

/// The `Data/Logs` folder beside the executable `exe` (owner, 2026-12-23; portable install layout
/// owner, 2026-12-24): a shipped binary keeps its log inside its own `Data` folder, beside it,
/// so the install directory (`LICENSE.md`, `Regolith`, `Data/`) is self-contained. `None` when the
/// folder cannot be made there (a read-only system install such as `/usr/bin`); the caller then
/// keeps a stderr log instead of falling back to a system folder. `exe` is a parameter so the
/// probe is testable without a running binary.
pub fn exe_logs_at(exe: &Path) -> Option<PathBuf> {
    let parent = exe.parent().filter(|p| !p.as_os_str().is_empty())?;
    let dir = parent.join("Data").join("Logs");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

pub fn local_vault_root(root: &Path) -> Result<PathBuf, WorkspaceError> {
    regolith_markdown_vault_core::validate_vault_root(root)
        .map_err(|error| WorkspaceError::InvalidSetting(error.to_string()))
}

/// What a launch argument names (D250, D279): a vault and the note to focus, or one Markdown file
/// outside every vault, which becomes a loose tab in the running window (REQ-WIN-12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A folder, or a file holding a `.regolith/`/`.obsidian/` marker above it: the vault root,
    /// and the note a file argument named.
    Vault {
        /// The vault folder.
        root: PathBuf,
        /// The note to focus, when the argument was a file.
        note: Option<PathBuf>,
    },
    /// A Markdown file with no vault marker above it (REQ-WIN-12). It opens as its own editable
    /// tab; no session, recent entry or `.regolith` folder is made for it.
    LooseFile(PathBuf),
}

/// The launcher's parsed arguments: every positional path, plus the known flags.
/// `--version` is not part of this parse; the binary answers it before calling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    /// Every argument that is not a `--` flag, in order (D279: `%F` passes all of them).
    pub positionals: Vec<PathBuf>,
    /// `--dark`: still accepted so old launch commands do not break (D213).
    pub dark: bool,
    /// `--new-window`.
    pub new_window: bool,
    /// `--log-dir DIR`: where this run's log goes when the binary asks.
    pub log_dir: Option<PathBuf>,
    /// `--test-vault` (D357; owner bug fix 2026-12-24): the hidden developer option. It asks for
    /// the test vault embedded in the binary, opened as a temporary copy under
    /// `<Data>/Cache/test-vaults` anywhere with no `test-vault` folder beside the launch folder,
    /// but it is deliberately absent from the usage line. A no-argument launch never opens the
    /// test vault by default; this flag (or File → Open test vault) is the explicit ask.
    pub test_vault: bool,
}

/// Parse the launcher's arguments, rejecting what it does not know (audit D4):
/// an unknown `--` flag is an error rather than a launch that silently differs
/// from what was asked for (a typo like `--logdir`), and `--log-dir` with no
/// following path is an error rather than silently no log folder. This mirrors
/// the project's other parsers (`cargo xtask verify`, the CLI). The known legacy
/// flags keep working, and anything not starting with `--` stays a positional.
pub fn parse_launch_args(args: &[String]) -> Result<LaunchArgs, String> {
    let mut parsed = LaunchArgs::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--dark" => parsed.dark = true,
            "--new-window" => parsed.new_window = true,
            "--test-vault" => parsed.test_vault = true,
            "--log-dir" => {
                let value = rest.next().ok_or("--log-dir needs a path")?;
                parsed.log_dir = Some(PathBuf::from(value));
            }
            other if !other.starts_with("--") => parsed.positionals.push(PathBuf::from(other)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    // The hidden flag names the built-in test vault; combining it with a positional would ask for
    // two vaults at once, so it is an error rather than a silent choice (D357).
    if parsed.test_vault && !parsed.positionals.is_empty() {
        return Err("--test-vault cannot be combined with a folder or file argument".to_string());
    }
    Ok(parsed)
}

/// What a launch argument names (D250): a vault folder, a note inside a marker vault, or a loose
/// Markdown file. Locality is checked on the argument before any filesystem access (REQ-OFF-1); the
/// caller still validates a vault root with [`local_vault_root`].
pub fn launch_target(arg: &Path, home: Option<&Path>) -> Result<LaunchTarget, WorkspaceError> {
    let anchored = local_vault_root(arg)?;
    if !anchored.is_file() {
        return Ok(LaunchTarget::Vault {
            root: anchored,
            note: None,
        });
    }
    let note = regolith_markdown_vault_core::canonical_path(&anchored).unwrap_or(anchored);
    let is_markdown = note
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
    match vault_marker_for_file(&note, home) {
        Some(root) => Ok(LaunchTarget::Vault {
            root,
            note: Some(note),
        }),
        // A loose tab is a Markdown editor, so only a Markdown file can be one. Other files keep
        // today's parent-folder vault, where they open in their own attachment tab.
        None if is_markdown => Ok(LaunchTarget::LooseFile(note)),
        None => Ok(LaunchTarget::Vault {
            root: note
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| note.clone()),
            note: Some(note),
        }),
    }
}

/// The vault marker above a note file (D250, VAULT-6): walking up from the file's folder, the
/// first folder holding `.regolith/` or `.obsidian/`. Only folders strictly below `home` are tried,
/// so a marker in the home folder (or above it) never turns the whole home into a vault; for a file
/// outside `home` the walk stops before the filesystem root. `None` means the file is loose and no
/// folder above it is a vault (REQ-WIN-12).
pub fn vault_marker_for_file(file: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let parent = file.parent()?;
    let below_home = home.filter(|h| parent.starts_with(h));
    let mut dir = Some(parent);
    while let Some(d) = dir {
        match below_home {
            Some(h) if d == h || !d.starts_with(h) => break,
            None if d.parent().is_none() => break,
            _ => {}
        }
        if d.join(".regolith").is_dir() || d.join(".obsidian").is_dir() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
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
