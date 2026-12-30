//! The repository: snapshots, checkpoints, history, status and sync, over the `git` binary.
//!
//! Snapshots are built in a **temporary index file** (`GIT_INDEX_FILE`), written with `write-tree` and
//! `commit-tree`, and recorded on the hidden ref with `update-ref`. The repository's own index, HEAD,
//! branches and working tree are never written by a snapshot (INV-GIT-1). REQ-OFF-1 / D186 validates
//! every repository, configuration and temporary path before Git or Regolith opens it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use regolith_markdown_vault_core::{VaultPath, path_is_local};

use crate::contract::*;
use crate::git::{
    Git, NET_ATTEMPTS, NET_RETRY_DELAY, Out, RemoteGit, clone_local, ensure_local_path, failure,
    find_on_path, is_transient_network_failure, missing_hint, redact_git_diagnostics,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
const LARGE_FILE: u64 = 10 * 1024 * 1024;
const NULL_OID: &str = "0000000000000000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NetworkCommand {
    Fetch,
    Push,
}

pub(crate) struct Repo {
    info: RepoInfo,
    /// The git used for local work: the configured one, else any on `PATH` or in the standard local
    /// install directories.
    local: PathBuf,
    device: String,
    git_dir: PathBuf,
    cache_dir: PathBuf,
    log: Vec<String>,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn trigger_text(t: &SnapshotTrigger) -> String {
    match t {
        SnapshotTrigger::Idle => "idle".to_string(),
        SnapshotTrigger::FocusLost => "focus-lost".to_string(),
        SnapshotTrigger::LastWindowClosed => "last-window-closed".to_string(),
        SnapshotTrigger::AppClose => "app-close".to_string(),
        SnapshotTrigger::BeforeBulk(n) => format!("before-bulk:{n}"),
    }
}

fn trigger_from(text: &str) -> SnapshotTrigger {
    match text {
        "focus-lost" => SnapshotTrigger::FocusLost,
        "last-window-closed" => SnapshotTrigger::LastWindowClosed,
        "app-close" => SnapshotTrigger::AppClose,
        other => match other.strip_prefix("before-bulk:") {
            Some(n) => SnapshotTrigger::BeforeBulk(n.to_string()),
            None => SnapshotTrigger::Idle,
        },
    }
}

const SNAPSHOT_SUBJECT: &str = "regolith snapshot: ";

fn offline_refusal(setting: &str, reason: &str) -> VcsError {
    VcsError::OfflinePolicyRefusal(format!("offline Git policy refuses {setting}: {reason}"))
}

fn remote_name(remote: &str) -> Result<&str, VcsError> {
    if remote.is_empty()
        || remote.starts_with('-')
        || remote.chars().any(|character| character.is_control())
    {
        return Err(offline_refusal(
            "remote name",
            "a remote must be a name or URL, not a Git command-line option",
        ));
    }
    // Any `<helper>::` spelling (`ext::cmd` included) makes git run a transport helper program;
    // that is command execution accepted as a "remote name", forbidden everywhere else in this
    // crate. A plain `:` (scp-style) or `://` URL has no `::` and is unaffected.
    if remote.contains("::") {
        return Err(offline_refusal(
            "remote name",
            "a remote name may not use Git's helper-transport (`::`) spelling",
        ));
    }
    Ok(remote)
}

/// A commit id accepted at the vcs entry points: exactly 40 (SHA-1) or 64 (SHA-256) lowercase
/// hex, as the `CommitId` contract already promises. Anything else — a short id, `HEAD`, a rev
/// expression, or a leading-dash option-injection spelling — is refused before it can reach a
/// rev spec or argv position. The constructor itself is unchanged (internal constructions are
/// git output and are always full hex).
fn validated_commit_id(commit: &CommitId) -> Result<&str, VcsError> {
    let text = commit.0.as_str();
    let valid = (text.len() == 40 || text.len() == 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if valid {
        Ok(text)
    } else {
        Err(offline_refusal(
            "commit id",
            "a commit id must be 40 or 64 lowercase hex characters",
        ))
    }
}

fn sanitize_device(device: &str) -> String {
    let s: String = device
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if s.is_empty() {
        "device".to_string()
    } else {
        s
    }
}

/// Find the git binary the options ask for and the one local work will use.
fn binaries(options: &VcsOptions) -> Result<(Option<PathBuf>, Option<PathBuf>), VcsError> {
    let info = match &options.git_binary {
        Some(path) => {
            ensure_local_path(path, "Git binary")?;
            let path = absolute_path(path);
            ensure_local_path(&path, "Git binary")?;
            path.is_file().then_some(path)
        }
        None => find_on_path(),
    };
    let local = info.clone().or_else(find_on_path);
    if info.is_none() && local.is_none() {
        regolith_markdown_vault_core::warn::emit(
            "warning: the git program was not found on PATH or in the standard local install directories",
        );
    }
    Ok((info, local))
}

fn validate_root_path(path: &Path) -> Result<PathBuf, VcsError> {
    ensure_local_path(path, "repository root")?;
    let absolute = absolute_path(path);
    ensure_local_path(&absolute, "repository root")?;
    Ok(absolute)
}

/// The vault's own repository (D268): only `<vault>/.git` counts. A repository above the vault is
/// never adopted, so the vault folder is always the repository root.
fn find_repo_root(start: &Path) -> Result<Option<PathBuf>, VcsError> {
    let dir = match regolith_markdown_vault_core::canonical_path(start) {
        Ok(path) => path,
        Err(_) => return Ok(None),
    };
    ensure_local_path(&dir, "repository root")?;
    let marker = dir.join(".git");
    ensure_local_path(&marker, "repository root")?;
    if marker.exists() {
        Ok(Some(dir))
    } else {
        Ok(None)
    }
}

fn read_repository_link(
    file: &Path,
    prefix: &str,
    base: &Path,
    setting: &str,
) -> Result<PathBuf, VcsError> {
    let bytes = std::fs::read(file).map_err(|error| VcsError::Io(error.to_string()))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| offline_refusal(setting, "repository link files must be UTF-8"))?;
    let target = text
        .strip_prefix(prefix)
        .ok_or_else(|| offline_refusal(setting, "repository link file is malformed"))?;
    let target = target.trim_end_matches(['\n', '\r']);
    if target.is_empty() || target.contains(['\n', '\r']) {
        return Err(offline_refusal(
            setting,
            "repository link files must contain one local target path",
        ));
    }
    let target = Path::new(target);
    ensure_local_path(target, setting)?;
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        base.join(target)
    };
    ensure_local_path(&resolved, setting)?;
    Ok(resolved)
}

/// Inspect repository indirection before Git can follow it. A gitfile is relative to the worktree;
/// commondir is relative to the per-worktree git directory (D186).
fn inspect_repository_links(cwd: &Path) -> Result<(), VcsError> {
    let cwd = validate_root_path(cwd)?;
    let dot_git = cwd.join(".git");
    ensure_local_path(&dot_git, "repository root")?;
    let git_dir = match std::fs::metadata(&dot_git) {
        Ok(metadata) if metadata.is_dir() => dot_git,
        Ok(metadata) if metadata.is_file() => {
            read_repository_link(&dot_git, "gitdir: ", &cwd, "gitfile")?
        }
        Ok(_) => {
            return Err(offline_refusal(
                "gitfile",
                "the repository marker must be a directory or gitfile",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => cwd.clone(),
        Err(error) => return Err(VcsError::Io(error.to_string())),
    };
    ensure_local_path(&git_dir, "gitfile")?;

    let commondir_file = git_dir.join("commondir");
    ensure_local_path(&commondir_file, "commondir")?;
    let common_dir = match std::fs::symlink_metadata(&commondir_file) {
        Ok(_) => read_repository_link(&commondir_file, "", &git_dir, "commondir")?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => git_dir,
        Err(error) => return Err(VcsError::Io(error.to_string())),
    };
    ensure_local_path(&common_dir, "commondir")?;

    // GIT_OBJECT_DIRECTORY and GIT_ALTERNATE_OBJECT_DIRECTORIES are removed by the runner, so the
    // common object database is the effective one. Refuse both local and HTTP alternates rather
    // than opening a path or allowing a later object read to lazy-fetch through them.
    let info = common_dir.join("objects/info");
    ensure_local_path(&info, "objects/info alternates")?;
    for name in ["alternates", "http-alternates"] {
        let path = info.join(name);
        ensure_local_path(&path, "objects/info alternates")?;
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                return Err(offline_refusal(
                    "objects/info alternates",
                    "alternate object stores are not followed; hydrate the repository before reopening",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(VcsError::Io(error.to_string())),
        }
    }
    Ok(())
}

fn git_reported_path(root: &Path, text: &str, setting: &str) -> Result<PathBuf, VcsError> {
    if text.is_empty() {
        return Err(offline_refusal(setting, "Git returned an empty path"));
    }
    let reported = Path::new(text);
    ensure_local_path(reported, setting)?;
    let resolved = if reported.is_absolute() {
        reported.to_path_buf()
    } else {
        root.join(reported)
    };
    ensure_local_path(&resolved, setting)?;
    Ok(resolved)
}

pub(crate) fn detect(
    vault_root: &Path,
    options: &VcsOptions,
) -> Result<Option<Box<dyn Vcs>>, VcsError> {
    let vault_root = validate_root_path(vault_root)?;
    let Some(root) = find_repo_root(&vault_root)? else {
        return Ok(None);
    };
    ensure_local_path(&root, "repository root")?;
    let (info_bin, local) = binaries(options)?;
    let local = local.ok_or_else(|| VcsError::GitBinaryMissing(missing_hint()))?;
    ensure_git_config_safe(&local, &root)?;
    let git_dir_out = Git::local(&local, &root)
        .work_tree(&root)
        .run(&["rev-parse", "--absolute-git-dir"])?;
    if !git_dir_out.ok {
        return Err(VcsError::NotARepo);
    }
    let git_dir = git_reported_path(&root, &git_dir_out.text(), "Git directory")?;
    let mut repo = Repo {
        info: RepoInfo {
            root,
            branch: None,
            head: None,
            git_binary: info_bin,
        },
        local,
        device: sanitize_device(&options.device),
        git_dir,
        cache_dir: options.cache_dir.clone(),
        log: Vec::new(),
    };
    repo.ensure_offline_safe()?;
    repo.refresh_info()?;
    Ok(Some(Box::new(repo)))
}

pub(crate) fn init(vault_root: &Path, options: &VcsOptions) -> Result<Box<dyn Vcs>, VcsError> {
    let root = validate_root_path(vault_root)?;
    let (_, local) = binaries(options)?;
    let local = local.ok_or_else(|| VcsError::GitBinaryMissing(missing_hint()))?;
    std::fs::create_dir_all(&root).map_err(|e| VcsError::Io(e.to_string()))?;
    let root = regolith_markdown_vault_core::canonical_path(&root)
        .map_err(|e| VcsError::Io(e.to_string()))?;
    ensure_local_path(&root, "repository root")?;
    ensure_git_config_safe(&local, &root)?;
    let out = Git::local(&local, &root).run(&["init", "-q"])?;
    if !out.ok {
        return Err(failure(&out, "init"));
    }
    detect(&root, options)?.ok_or(VcsError::NotARepo)
}

fn local_clone_refusal() -> VcsError {
    offline_refusal(
        "local clone path",
        "clone accepts only existing local paths; use explicit fetch or push for a remote",
    )
}

fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    }
}

struct CloneStage {
    root: PathBuf,
    repo: PathBuf,
    owner: String,
}

impl CloneStage {
    fn new(parent: &Path) -> Result<Self, VcsError> {
        let number = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let owner = format!("{}-{number}", std::process::id());
        let root = parent.join(format!(".regolith-clone-{owner}"));
        std::fs::create_dir(&root).map_err(|e| VcsError::Io(e.to_string()))?;
        let marker = root.join("owner");
        if let Err(error) = std::fs::write(&marker, owner.as_bytes()) {
            let _ = std::fs::remove_dir_all(&root);
            return Err(VcsError::Io(error.to_string()));
        }
        Ok(Self {
            repo: root.join("repo"),
            root,
            owner,
        })
    }

    fn mark_repo(&self) -> Result<(), VcsError> {
        let marker = self.repo.join(".git/regolith-clone-owner");
        std::fs::write(marker, self.owner.as_bytes()).map_err(|e| VcsError::Io(e.to_string()))
    }

    fn publish(&self, destination: &Path, existed_before: bool) -> Result<(), VcsError> {
        if destination.exists() {
            std::fs::remove_dir(destination).map_err(|e| VcsError::Io(e.to_string()))?;
        }
        if let Err(error) = std::fs::rename(&self.repo, destination) {
            if existed_before && !destination.exists() {
                let _ = std::fs::create_dir(destination);
            }
            return Err(VcsError::Io(error.to_string()));
        }
        Ok(())
    }
}

impl Drop for CloneStage {
    fn drop(&mut self) {
        let owned = std::fs::read_to_string(self.root.join("owner"))
            .map(|text| text == self.owner)
            .unwrap_or(false);
        if owned {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

fn discard_published_clone(destination: &Path, owner: &str, existed_before: bool) {
    let owned = std::fs::read_to_string(destination.join(".git/regolith-clone-owner"))
        .map(|text| text == owner)
        .unwrap_or(false);
    if owned {
        let _ = std::fs::remove_dir_all(destination);
        if existed_before && !destination.exists() {
            let _ = std::fs::create_dir(destination);
        }
    }
}

pub(crate) fn clone_repo(
    source: &str,
    destination: &Path,
    options: &VcsOptions,
) -> Result<Box<dyn Vcs>, VcsError> {
    if !path_is_local(destination) || !path_is_local(Path::new(source)) {
        return Err(local_clone_refusal());
    }
    let destination = absolute_path(destination);
    if !path_is_local(&destination) {
        return Err(local_clone_refusal());
    }
    let (info_bin, _) = binaries(options)?;
    let bin = info_bin.ok_or_else(|| VcsError::GitBinaryMissing(missing_hint()))?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !path_is_local(parent) {
        return Err(local_clone_refusal());
    }
    let source = absolute_path(&parent.join(source));
    if !path_is_local(&source) {
        return Err(local_clone_refusal());
    }
    let source =
        regolith_markdown_vault_core::canonical_path(&source).map_err(|_| local_clone_refusal())?;
    if !path_is_local(&source) || !source.exists() {
        return Err(local_clone_refusal());
    }
    // A global smudge/process filter is configuration too. Inspect it before Git can check out even
    // one file, then keep the clone without a checkout until the staged destination passes the fence.
    ensure_git_config_safe(&bin, &source)?;
    let existed_before = destination.exists();
    if existed_before {
        let empty = std::fs::read_dir(&destination)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty {
            return Err(VcsError::Io(format!(
                "clone destination {} is not an empty directory",
                destination.display()
            )));
        }
    }
    std::fs::create_dir_all(parent).map_err(|e| VcsError::Io(e.to_string()))?;
    let stage = CloneStage::new(parent)?;
    let out = clone_local(&bin, parent, &source, &stage.repo)?;
    if !out.ok {
        return Err(failure(&out, "clone"));
    }
    stage.mark_repo()?;
    let validated = (|| -> Result<(), VcsError> {
        ensure_git_config_safe(&bin, &stage.repo)?;
        ensure_no_promisor_pack(&bin, &stage.repo)?;
        let checkout = Git::local(&bin, &stage.repo)
            .work_tree(&stage.repo)
            .run(&["checkout", "-q"])?;
        if !checkout.ok {
            return Err(failure(&checkout, "checkout"));
        }
        // Detect before publication so a policy or repository-shape failure cannot leave a partial
        // clone at the caller's destination.
        detect(&stage.repo, options)?.ok_or(VcsError::NotARepo)?;
        Ok(())
    })();
    validated?;
    stage.publish(&destination, existed_before)?;
    match detect(&destination, options) {
        Ok(vcs) => {
            let _ = std::fs::remove_file(destination.join(".git/regolith-clone-owner"));
            vcs.ok_or(VcsError::NotARepo)
        }
        Err(error) => {
            discard_published_clone(&destination, &stage.owner, existed_before);
            Err(error)
        }
    }
}

/// Split Git's `--null --list` record. A valueless key has no newline and means boolean true; it is not
/// an absent setting (D186).
fn config_record(record: &[u8]) -> (&[u8], &[u8], bool) {
    match record.iter().position(|byte| *byte == b'\n') {
        Some(separator) => (&record[..separator], &record[separator + 1..], false),
        None => (record, &[], true),
    }
}

/// Inspect configuration without following includes. Includes and path-valued settings are refused
/// before any later Git process can open them, because an include or worktree/attributes/exclude path
/// may name a network share (D186). Global/system paths are checked by the runner before Git starts.
fn ensure_git_config_safe(binary: &Path, cwd: &Path) -> Result<(), VcsError> {
    inspect_repository_links(cwd)?;
    let out = Git::local(binary, cwd).work_tree(cwd).run(&[
        "config",
        "--null",
        "--list",
        "--no-includes",
    ])?;
    if !out.ok {
        return Err(failure(&out, "config --list"));
    }
    // Prefer the repository-wide extension over an individual remote's marker in the diagnostic;
    // both mean the same thing, but the extension explains why every promisor remote is unsafe.
    for record in out
        .stdout
        .split(|byte| *byte == 0)
        .filter(|r| !r.is_empty())
    {
        let (key, value, valueless) = config_record(record);
        let key = String::from_utf8_lossy(key).to_ascii_lowercase();
        let value = String::from_utf8_lossy(value);
        if key == "extensions.partialclone" && (valueless || !value.trim().is_empty()) {
            return Err(offline_refusal(
                &key,
                "partial/promisor clones can lazily fetch objects; hydrate with an explicit Git fetch before reopening",
            ));
        }
    }
    let mut configured_filters: Vec<(String, String)> = Vec::new();
    for record in out
        .stdout
        .split(|byte| *byte == 0)
        .filter(|r| !r.is_empty())
    {
        let (key, value, valueless) = config_record(record);
        let key = String::from_utf8_lossy(key).to_ascii_lowercase();
        let value = String::from_utf8_lossy(value);
        let nonempty = !value.trim().is_empty();

        if key == "include.path" || (key.starts_with("includeif.") && key.ends_with(".path")) {
            return Err(offline_refusal(
                &key,
                "configuration includes are not followed; inline the settings so every path stays local",
            ));
        }
        if matches!(
            key.as_str(),
            "core.worktree" | "core.attributesfile" | "core.excludesfile" | "init.templatedir"
        ) {
            return Err(offline_refusal(
                &key,
                "path-valued Git configuration can redirect file access to a network share",
            ));
        }
        if key.starts_with("filter.")
            && (key.ends_with(".clean") || key.ends_with(".smudge") || key.ends_with(".process"))
            && (valueless || nonempty)
        {
            let suffix_len = if key.ends_with(".clean") {
                ".clean".len()
            } else if key.ends_with(".smudge") {
                ".smudge".len()
            } else {
                ".process".len()
            };
            let driver = key["filter.".len()..key.len() - suffix_len].to_ascii_lowercase();
            configured_filters.push((driver, key.clone()));
        }
        if key.starts_with("merge.") && key.ends_with(".driver") && (valueless || nonempty) {
            return Err(offline_refusal(
                &key,
                "custom merge drivers are not run by offline Regolith",
            ));
        }
        if (key.starts_with("branch.") && key.ends_with(".mergeoptions")) || key == "pull.twohead" {
            return Err(offline_refusal(
                &key,
                "configured merge/pull options can inject command options or select a program",
            ));
        }
        if key.starts_with("remote.")
            && key.ends_with(".promisor")
            && (valueless
                || !matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "false" | "no" | "off" | "0"
                ))
        {
            return Err(offline_refusal(
                &key,
                "partial/promisor clones can lazily fetch objects; hydrate with an explicit Git fetch before reopening",
            ));
        }
        if key.starts_with("remote.")
            && key.ends_with(".partialclonefilter")
            && (valueless || nonempty)
        {
            return Err(offline_refusal(
                &key,
                "partial/promisor clones can lazily fetch objects; hydrate with an explicit Git fetch before reopening",
            ));
        }
    }
    if !configured_filters.is_empty() {
        // A global filter such as Git LFS's `filter.lfs.*` is ordinary user configuration and is
        // harmless when no path in this repository uses that driver. Refuse a configured command
        // only when `.gitattributes` (or info/attributes) actually selects its driver for a path.
        let used = attribute_filter_drivers(binary, cwd)?;
        // Pick the refusal deterministically rather than relying on `git config --list` order,
        // which differs between Git versions: prefer `.clean`, then `.smudge`, then `.process`.
        let rank = |key: &str| {
            if key.ends_with(".clean") {
                0
            } else if key.ends_with(".smudge") {
                1
            } else {
                2
            }
        };
        if let Some((_, key)) = configured_filters
            .iter()
            .filter(|(driver, _)| used.contains(driver))
            .min_by(|(driver_a, key_a), (driver_b, key_b)| {
                (driver_a, rank(key_a), key_a).cmp(&(driver_b, rank(key_b), key_b))
            })
        {
            return Err(offline_refusal(
                key,
                "custom filter commands are not run; bypassing one could store the wrong bytes",
            ));
        }
    }
    Ok(())
}

/// Filter driver names currently assigned by attributes to a path in this repository.
///
/// Reads attribute sources with `git check-attr` (which never runs a filter). Both the working
/// tree paths and `HEAD`'s tree are inspected so a staged clone with no checkout, a freshly
/// edited `.gitattributes`, and a deleted worktree copy are all covered.
fn attribute_filter_drivers(binary: &Path, cwd: &Path) -> Result<HashSet<String>, VcsError> {
    let mut used = HashSet::new();
    let worktree = Git::local(binary, cwd).work_tree(cwd).run(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])?;
    if worktree.ok && !worktree.stdout.is_empty() {
        collect_filter_attributes(binary, cwd, &worktree.stdout, None, &mut used)?;
    }
    let tree = Git::local(binary, cwd).work_tree(cwd).run(&[
        "ls-tree",
        "-r",
        "-z",
        "--name-only",
        "HEAD",
    ])?;
    if tree.ok && !tree.stdout.is_empty() {
        collect_filter_attributes(binary, cwd, &tree.stdout, Some("HEAD"), &mut used)?;
    }
    Ok(used)
}

fn collect_filter_attributes(
    binary: &Path,
    cwd: &Path,
    paths: &[u8],
    source: Option<&str>,
    used: &mut HashSet<String>,
) -> Result<(), VcsError> {
    let mut args: Vec<&str> = vec!["check-attr", "-z", "--stdin"];
    let source_arg = source.map(|source| format!("--source={source}"));
    if let Some(arg) = &source_arg {
        args.push(arg.as_str());
    }
    args.push("filter");
    let out = Git::local(binary, cwd)
        .work_tree(cwd)
        .stdin(paths.to_vec())
        .run(&args)?;
    if !out.ok {
        return Err(failure(&out, "check-attr"));
    }
    let mut fields: Vec<&[u8]> = out.stdout.split(|byte| *byte == 0).collect();
    if fields.last().is_some_and(|field| field.is_empty()) {
        fields.pop();
    }
    if !fields.len().is_multiple_of(3) {
        return Err(VcsError::Git(
            "git check-attr returned a malformed attribute list".to_string(),
        ));
    }
    for field in fields.as_chunks::<3>().0 {
        if field[1] == b"filter" {
            used.insert(String::from_utf8_lossy(field[2]).to_ascii_lowercase());
        }
    }
    Ok(())
}

/// Revalidate immediately before a repository-owned Git process is spawned (D186).
pub(crate) fn ensure_offline_safe_at(binary: &Path, cwd: &Path) -> Result<(), VcsError> {
    ensure_git_config_safe(binary, cwd)?;
    ensure_no_promisor_pack(binary, cwd)
}

/// A promisor marker can remain after its remote configuration has been removed. Ask Git for the
/// object path so linked worktrees and separate git directories use the right pack folder.
fn ensure_no_promisor_pack(binary: &Path, root: &Path) -> Result<(), VcsError> {
    let out = Git::local(binary, root).work_tree(root).run(&[
        "rev-parse",
        "--git-path",
        "objects/pack",
    ])?;
    if !out.ok {
        return Err(failure(&out, "rev-parse --git-path objects/pack"));
    }
    let pack = git_reported_path(root, &out.text(), "objects/pack path")?;
    match std::fs::read_dir(&pack) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|e| VcsError::Io(e.to_string()))?;
                if entry.file_name().to_string_lossy().ends_with(".promisor") {
                    return Err(offline_refusal(
                        "objects/pack promisor marker",
                        "partial/promisor clones can lazily fetch objects; hydrate with an explicit Git fetch before reopening",
                    ));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(VcsError::Io(e.to_string())),
    }
    Ok(())
}

/// Write `bytes` to `target` through a synced temporary file in the same directory, then rename
/// over the target and sync the directory (where the platform allows), so a crash or a failed
/// write cannot leave a truncated file at `target`.
fn write_file_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stem = target
        .file_name()
        // Short enough that a long note name still leaves room for the suffix.
        .map(|n| n.to_string_lossy().chars().take(40).collect::<String>())
        .unwrap_or_default();
    let temp = dir.join(format!(
        ".{stem}.regolith-tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        std::fs::rename(&temp, target)?;
        // D294: aligned with D291/F11 — the rename has landed, so a folder-sync failure
        // warns instead of reporting a failed write whose bytes are already on disk.
        #[cfg(unix)]
        if let Err(e) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
            regolith_markdown_vault_core::warn::emit(&format!(
                "warning: saved {} but syncing its folder failed ({e}); the file is on disk",
                target.display()
            ));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

impl Repo {
    fn git(&self) -> Git<'_> {
        Git::local(&self.local, &self.info.root)
            .work_tree(&self.info.root)
            .checked()
    }

    fn net_git(&self) -> Result<RemoteGit<'_>, VcsError> {
        match &self.info.git_binary {
            Some(b) => Ok(Git::remote(b, &self.info.root)),
            None => Err(VcsError::GitBinaryMissing(missing_hint())),
        }
    }

    /// Refuse repository features whose configured programs or lazy object fetches cannot be made
    /// safe without changing the bytes Regolith would store (REQ-OFF-1, D185). Git resolves includes,
    /// worktree config and boolean values for us; the error names keys, never configured values.
    fn ensure_offline_safe(&self) -> Result<(), VcsError> {
        ensure_offline_safe_at(&self.local, &self.info.root)
    }

    fn hidden_ref(&self) -> String {
        format!("refs/regolith/autosave/{}", self.device)
    }

    fn repo_path(&self, path: &VaultPath) -> String {
        path.as_str().to_string()
    }

    fn vault_path(&self, repo_path: &str) -> Option<VaultPath> {
        VaultPath::new(repo_path).ok()
    }

    fn refresh_info(&mut self) -> Result<(), VcsError> {
        let branch = self.git().run(&["symbolic-ref", "-q", "--short", "HEAD"])?;
        self.info.branch = branch.ok.then(|| branch.text()).filter(|b| !b.is_empty());
        let head = self
            .git()
            .run(&["rev-parse", "--verify", "-q", "HEAD^{commit}"])?;
        self.info.head = head.ok.then(|| CommitId(head.text()));
        Ok(())
    }

    fn rev(&self, spec: &str) -> Result<Option<String>, VcsError> {
        let out = self.git().run(&["rev-parse", "--verify", "-q", spec])?;
        Ok(out.ok.then(|| out.text()).filter(|s| !s.is_empty()))
    }

    fn temp_index(&self) -> Result<PathBuf, VcsError> {
        let dir = if self.cache_dir.is_absolute() {
            self.cache_dir.clone()
        } else {
            absolute_path(&self.cache_dir)
        };
        ensure_local_path(&dir, "temporary index directory")?;
        let dir = dir.join("vcs");
        ensure_local_path(&dir, "temporary index directory")?;
        std::fs::create_dir_all(&dir).map_err(|e| VcsError::Io(e.to_string()))?;
        ensure_local_path(&dir, "temporary index directory")?;
        let path = dir.join(format!(
            "regolith-index-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        ensure_local_path(&path, "temporary index directory")?;
        Ok(path)
    }

    fn ident_env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("GIT_AUTHOR_NAME", "Regolith".to_string()),
            ("GIT_AUTHOR_EMAIL", "regolith@localhost".to_string()),
            ("GIT_COMMITTER_NAME", "Regolith".to_string()),
            ("GIT_COMMITTER_EMAIL", "regolith@localhost".to_string()),
        ]
    }

    fn user_ident_missing(&self) -> bool {
        let name = self
            .git()
            .run(&["config", "--get", "user.name"])
            .map(|o| o.text())
            .unwrap_or_default();
        let email = self
            .git()
            .run(&["config", "--get", "user.email"])
            .map(|o| o.text())
            .unwrap_or_default();
        name.is_empty() || email.is_empty()
    }

    /// Build the tree of the working tree (or of the reported paths on top of the last snapshot) in a
    /// temporary index. Returns the tree id and the number of paths examined.
    fn snapshot_tree(
        &self,
        changed: Option<&[VaultPath]>,
        prev: Option<&str>,
    ) -> Result<(String, usize, bool), VcsError> {
        let tmp = self.temp_index()?;
        let result = self.snapshot_tree_in(&tmp, changed, prev);
        let _ = std::fs::remove_file(&tmp);
        result
    }

    fn snapshot_tree_in(
        &self,
        tmp: &Path,
        changed: Option<&[VaultPath]>,
        prev: Option<&str>,
    ) -> Result<(String, usize, bool), VcsError> {
        let incremental = changed.is_some() && prev.is_some();
        let examined = if incremental {
            let paths = changed.unwrap_or(&[]);
            let prev = prev.unwrap_or_default();
            let out = self
                .git()
                .env("GIT_INDEX_FILE", tmp.as_os_str())
                .run(&["read-tree", prev])?;
            if !out.ok {
                return Err(failure(&out, "read-tree"));
            }
            let mut add: Vec<u8> = Vec::new();
            let mut remove: Vec<u8> = Vec::new();
            for p in paths {
                let rp = self.repo_path(p);
                let full = self.info.root.join(&rp);
                let exists = std::fs::symlink_metadata(&full)
                    .map(|m| !m.is_dir())
                    .unwrap_or(false);
                if exists {
                    let ignored = self.git().run(&["check-ignore", "-q", "--", &rp])?;
                    if ignored.code == Some(0) {
                        // Newly ignored since the previous snapshot: drop the stale entry the
                        // seeded tree still holds, as a full scan from an empty index would.
                        remove.extend_from_slice(rp.as_bytes());
                        remove.push(0);
                        continue;
                    }
                    add.extend_from_slice(rp.as_bytes());
                    add.push(0);
                } else {
                    remove.extend_from_slice(rp.as_bytes());
                    remove.push(0);
                }
            }
            if !add.is_empty() {
                let out = self
                    .git()
                    .env("GIT_INDEX_FILE", tmp.as_os_str())
                    .stdin(add)
                    .run(&["update-index", "--add", "-z", "--stdin"])?;
                if !out.ok {
                    return Err(failure(&out, "update-index"));
                }
            }
            if !remove.is_empty() {
                let out = self
                    .git()
                    .env("GIT_INDEX_FILE", tmp.as_os_str())
                    .stdin(remove)
                    .run(&["update-index", "--force-remove", "-z", "--stdin"])?;
                if !out.ok {
                    return Err(failure(&out, "update-index"));
                }
            }
            paths.len()
        } else {
            // Use an empty index, not a copy of the real one. The real index belongs to the user and is
            // never written by a snapshot (commits use a temporary index), so its stat cache can be stale:
            // if a note is rewritten with the same size within the index's mtime second, `git add -A`
            // trusts that cache and stages the OLD blob, and a snapshot silently records the wrong text.
            // Seeding from an empty index makes git hash every file; only the temporary index is written,
            // so the user's staged version and the real index are still left alone (REQ-GIT-2).
            let _ = std::fs::remove_file(tmp);
            let out = self.git().env("GIT_INDEX_FILE", tmp.as_os_str()).run(&[
                "add",
                "-A",
                "--ignore-errors",
            ])?;
            if !out.ok && !out.stderr.contains("ignored") {
                return Err(failure(&out, "add"));
            }
            let listed = self
                .git()
                .env("GIT_INDEX_FILE", tmp.as_os_str())
                .run(&["ls-files", "-z"])?;
            listed
                .stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .count()
        };
        let tree = self
            .git()
            .env("GIT_INDEX_FILE", tmp.as_os_str())
            .run(&["write-tree"])?;
        if !tree.ok {
            return Err(failure(&tree, "write-tree"));
        }
        Ok((tree.text(), examined, !incremental))
    }

    fn commit_tree(
        &self,
        tree: &str,
        parent: Option<&str>,
        message: &str,
        env: &[(&'static str, String)],
    ) -> Result<String, VcsError> {
        let mut g = self.git().stdin(message.as_bytes().to_vec());
        for (k, v) in env {
            g = g.env(k, v.as_str());
        }
        let mut args = vec!["commit-tree", tree];
        if let Some(p) = parent {
            args.push("-p");
            args.push(p);
        }
        let out = g.run(&args)?;
        if !out.ok {
            return Err(failure(&out, "commit-tree"));
        }
        Ok(out.text())
    }

    fn update_ref(&self, name: &str, new: &str, old: Option<&str>) -> Result<(), VcsError> {
        let out = self
            .git()
            .run(&["update-ref", name, new, old.unwrap_or(NULL_OID)])?;
        if out.ok {
            Ok(())
        } else {
            Err(failure(&out, "update-ref"))
        }
    }

    fn record(&mut self, args: &str, out: &Out) {
        self.log
            .push(format!("$ git {}", redact_git_diagnostics(args)));
        for line in out.stderr.lines().chain(out.text().lines()) {
            if !line.trim().is_empty() {
                self.log.push(redact_git_diagnostics(line));
            }
        }
    }

    fn in_merge(&self) -> bool {
        self.git_dir.join("MERGE_HEAD").exists()
    }

    fn unmerged(&self) -> Result<Vec<String>, VcsError> {
        let out = self
            .git()
            .run(&["diff", "--name-only", "-z", "--diff-filter=U"])?;
        Ok(out
            .stdout
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect())
    }

    fn conflict_paths(&self) -> Result<Vec<VaultPath>, VcsError> {
        let mut v: Vec<VaultPath> = self
            .unmerged()?
            .iter()
            .filter_map(|p| self.vault_path(p))
            .collect();
        v.sort();
        v.dedup();
        Ok(v)
    }

    fn upstream_ref(&self, remote: &str) -> Result<Option<String>, VcsError> {
        let Some(branch) = self.info.branch.clone() else {
            return Err(VcsError::Git(
                "HEAD is detached; there is no branch to sync".to_string(),
            ));
        };
        let name = format!("refs/remotes/{remote}/{branch}");
        Ok(self.rev(&name)?.map(|_| name))
    }

    fn counts(&self, upstream: &str) -> Result<(usize, usize), VcsError> {
        let out = self.git().run(&[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...{upstream}"),
        ])?;
        if !out.ok {
            return Err(failure(&out, "rev-list"));
        }
        let text = out.text();
        let mut parts = text.split_whitespace();
        let ahead = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let behind = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        Ok((ahead, behind))
    }

    /// Run one explicit remote operation. A transient network failure is tried again, up to
    /// `NET_ATTEMPTS` tries, with `NET_RETRY_DELAY` between two tries (D105). Other failures return at
    /// once. Merge and rebase are local operations and never use this helper (D185).
    fn net(&mut self, operation: NetworkCommand, args: &[&str]) -> Result<Out, VcsError> {
        let mut attempt = 1;
        loop {
            let remote = self.net_git()?;
            let out = match operation {
                NetworkCommand::Fetch => remote.fetch(args),
                NetworkCommand::Push => remote.push(args),
            }?;
            self.record(
                &format!("{} (try {attempt} of {NET_ATTEMPTS})", args.join(" ")),
                &out,
            );
            if out.ok || attempt >= NET_ATTEMPTS || !is_transient_network_failure(&out.stderr) {
                return Ok(out);
            }
            std::thread::sleep(NET_RETRY_DELAY);
            attempt += 1;
        }
    }

    fn push_branch(&mut self, remote: &str) -> Result<(), VcsError> {
        let remote = remote_name(remote)?;
        let Some(branch) = self.info.branch.clone() else {
            return Err(VcsError::Git(
                "HEAD is detached; there is no branch to push".to_string(),
            ));
        };
        let out = self.net(NetworkCommand::Push, &["push", "-q", "--", remote, &branch])?;
        if out.ok {
            Ok(())
        } else {
            Err(failure(&out, "push"))
        }
    }
}

fn parse_author(line: &str) -> Option<(String, String, String)> {
    // "author Name <email> 1700000000 +0000"
    let rest = line.split_once(' ')?.1;
    let lt = rest.find('<')?;
    let gt = rest.find('>')?;
    let name = rest[..lt].trim().to_string();
    let email = rest[lt + 1..gt].to_string();
    let date = rest[gt + 1..].trim().to_string();
    Some((name, email, format!("@{date}")))
}

impl Vcs for Repo {
    fn info(&self) -> &RepoInfo {
        &self.info
    }

    fn warnings(&self) -> Result<Vec<RepoWarning>, VcsError> {
        let mut out = Vec::new();
        let crlf = self
            .git()
            .run(&["config", "--get", "core.autocrlf"])?
            .text();
        if crlf == "true" || crlf == "input" {
            out.push(RepoWarning::AutoCrlf);
        }
        let attrs =
            std::fs::read_to_string(self.info.root.join(".gitattributes")).unwrap_or_default();
        if attrs.contains("filter=lfs") {
            out.push(RepoWarning::Lfs);
        }
        let files = self.git().run(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])?;
        for raw in files.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            let rp = String::from_utf8_lossy(raw).into_owned();
            if let Ok(meta) = std::fs::metadata(self.info.root.join(&rp))
                && meta.is_file()
                && meta.len() > LARGE_FILE
                && let Some(vp) = self.vault_path(&rp)
            {
                out.push(RepoWarning::LargeFile {
                    path: vp.as_str().to_string(),
                    size: meta.len(),
                });
            }
        }
        Ok(out)
    }

    fn ensure_excluded(&mut self, patterns: &[&str]) -> Result<bool, VcsError> {
        let out = self
            .git()
            .run(&["rev-parse", "--git-path", "info/exclude"])?;
        if !out.ok {
            return Err(failure(&out, "rev-parse"));
        }
        let path = git_reported_path(&self.info.root, &out.text(), "info/exclude path")?;
        // The user's own file, kept byte for byte: it need not be UTF-8, and one that cannot be read
        // is an error, not an empty file to write over (D15).
        let existing = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(VcsError::Io(e.to_string())),
        };
        let have: HashSet<&[u8]> = existing
            .split(|b| *b == b'\n')
            .map(<[u8]>::trim_ascii)
            .collect();
        let missing: Vec<&&str> = patterns
            .iter()
            .filter(|p| !have.contains(p.as_bytes()))
            .collect();
        if missing.is_empty() {
            return Ok(false);
        }
        let mut text = existing.clone();
        if !text.is_empty() && !text.ends_with(b"\n") {
            text.push(b'\n');
        }
        for p in missing {
            text.extend_from_slice(p.as_bytes());
            text.push(b'\n');
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| VcsError::Io(e.to_string()))?;
        }
        write_file_atomic(&path, &text).map_err(|e| VcsError::Io(e.to_string()))?;
        Ok(true)
    }

    fn snapshot(&mut self, request: &SnapshotRequest) -> Result<SnapshotResult, VcsError> {
        self.ensure_offline_safe()?;
        let reference = self.hidden_ref();
        let prev = self.rev(&format!("{reference}^{{commit}}"))?;
        let (tree, examined, full) =
            self.snapshot_tree(request.changed_paths.as_deref(), prev.as_deref())?;
        if let Some(p) = &prev {
            let prev_tree = self.rev(&format!("{p}^{{tree}}"))?;
            if prev_tree.as_deref() == Some(tree.as_str()) {
                return Ok(SnapshotResult {
                    commit: Some(CommitId(p.clone())),
                    created: false,
                    paths_examined: examined,
                    full_scan: full,
                });
            }
        }
        let time = request.time.unwrap_or_else(now_secs);
        let mut env = self.ident_env();
        env.push(("GIT_AUTHOR_DATE", format!("@{time} +0000")));
        env.push(("GIT_COMMITTER_DATE", format!("@{time} +0000")));
        let message = format!("{SNAPSHOT_SUBJECT}{}\n", trigger_text(&request.trigger));
        let commit = self.commit_tree(&tree, prev.as_deref(), &message, &env)?;
        self.update_ref(&reference, &commit, prev.as_deref())?;
        Ok(SnapshotResult {
            commit: Some(CommitId(commit)),
            created: true,
            paths_examined: examined,
            full_scan: full,
        })
    }

    fn snapshots(&self) -> Result<Vec<Snapshot>, VcsError> {
        let reference = self.hidden_ref();
        if self.rev(&format!("{reference}^{{commit}}"))?.is_none() {
            return Ok(Vec::new());
        }
        let out = self.git().run(&[
            "log",
            "--topo-order",
            "--format=%H%x1f%P%x1f%ct%x1f%s",
            &reference,
        ])?;
        if !out.ok {
            return Err(failure(&out, "log"));
        }
        let mut v = Vec::new();
        for line in out.text().lines() {
            let mut f = line.split('\u{1f}');
            let (Some(h), Some(p), Some(t), Some(s)) = (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            v.push(Snapshot {
                commit: CommitId(h.to_string()),
                parent: p.split_whitespace().next().map(|x| CommitId(x.to_string())),
                time: t.parse().unwrap_or(0),
                trigger: trigger_from(s.strip_prefix(SNAPSHOT_SUBJECT).unwrap_or("")),
            });
        }
        Ok(v)
    }

    fn thin_snapshots(
        &mut self,
        now: i64,
        policy: &RetentionPolicy,
    ) -> Result<ThinReport, VcsError> {
        let chain = self.snapshots()?;
        if chain.is_empty() {
            return Ok(ThinReport {
                kept: 0,
                dropped: 0,
                protected: 0,
            });
        }
        // Snapshots a checkpoint was made from.
        let trailers = self.git().run(&["log", "--branches", "--format=%B"])?;
        let trailers_text = trailers.text();
        let referenced: HashSet<String> = trailers_text
            .lines()
            .filter_map(|l| l.strip_prefix("Regolith-Snapshot:"))
            .map(|s| s.trim().to_string())
            .collect();
        // A snapshot that thinning rewrites gets a new commit id but keeps its tree, so a checkpoint's
        // trailer must also find it by tree, or the second thinning would drop what the first kept.
        // New checkpoints carry that tree in their own message (`Regolith-Snapshot-Tree:`), which
        // survives the referenced commit object being pruned — protection *detection* after
        // pruning, not reachability (a trailer cannot keep objects alive for `git gc`). Older
        // checkpoints have only the commit trailer, resolved below for as long as it resolves.
        let mut referenced_trees: HashSet<String> = trailers_text
            .lines()
            .filter_map(|l| l.strip_prefix("Regolith-Snapshot-Tree:"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        for id in &referenced {
            let spec = format!("{id}^{{tree}}");
            if let Ok(out) = self.git().run(&["rev-parse", "--verify", "--quiet", &spec]) {
                let tree = out.text().trim().to_string();
                if !tree.is_empty() {
                    referenced_trees.insert(tree);
                }
            }
        }
        // One `git log` for every save's tree instead of one `rev-parse` per save: a 30-day chain
        // holds thousands of commits and the per-commit spawn dominated the cost (D268).
        let trees = self
            .git()
            .run(&["log", "--format=%H%x1f%T", &self.hidden_ref()])?;
        if !trees.ok {
            return Err(failure(&trees, "log"));
        }
        let mut tree_by_commit: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for line in trees.text().lines() {
            if let Some((commit, tree)) = line.split_once('\u{1f}') {
                tree_by_commit.insert(commit.to_string(), tree.to_string());
            }
        }
        let tree_of: Vec<String> = chain
            .iter()
            .map(|s| tree_by_commit.get(&s.commit.0).cloned().unwrap_or_default())
            .collect();
        let keep_all = i64::from(policy.keep_all_days) * 86_400;
        let hourly_until = keep_all + i64::from(policy.hourly_days) * 86_400;
        let mut seen: HashSet<(u8, i64)> = HashSet::new();
        let mut keep = vec![false; chain.len()];
        let mut protected = 0;
        let mut dropped_so_far = 0usize;
        for (i, s) in chain.iter().enumerate() {
            let age = now - s.time;
            // D268: rolling age buckets, so coverage does not bunch at clock boundaries.
            let bucket = if age < keep_all {
                keep[i] = true;
                continue;
            } else if age < hourly_until {
                (1u8, age.div_euclid(3600))
            } else {
                (2u8, age.div_euclid(86_400))
            };
            if seen.insert(bucket) {
                keep[i] = true;
            } else if referenced.contains(&s.commit.0)
                || (!tree_of[i].is_empty() && referenced_trees.contains(&tree_of[i]))
            {
                keep[i] = true;
                protected += 1;
            } else if policy.max_drops != 0 && dropped_so_far >= policy.max_drops {
                // Deferred to the next run: keep the save rather than rewrite a huge span at once.
                keep[i] = true;
            } else {
                dropped_so_far += 1;
            }
        }
        let kept = keep.iter().filter(|k| **k).count();
        let dropped = chain.len() - kept;
        if dropped == 0 {
            return Ok(ThinReport {
                kept,
                dropped: 0,
                protected,
            });
        }
        // Rebuild the chain from the oldest kept snapshot, reusing commits whose parent did not change.
        let mut new_parent: Option<String> = None;
        let mut new_head: Option<String> = None;
        for (i, s) in chain.iter().enumerate().rev() {
            if !keep[i] {
                continue;
            }
            let original_parent = s.parent.as_ref().map(|p| p.0.clone());
            let id = if new_parent == original_parent {
                s.commit.0.clone()
            } else {
                let raw = self.git().run(&["cat-file", "commit", &s.commit.0])?;
                let text = String::from_utf8_lossy(&raw.stdout).into_owned();
                let (header, message) = text.split_once("\n\n").unwrap_or((text.as_str(), ""));
                let tree = header
                    .lines()
                    .find_map(|l| l.strip_prefix("tree "))
                    .unwrap_or_default()
                    .to_string();
                let author = header
                    .lines()
                    .find(|l| l.starts_with("author "))
                    .and_then(parse_author);
                let committer = header
                    .lines()
                    .find(|l| l.starts_with("committer "))
                    .and_then(parse_author);
                let mut env: Vec<(&'static str, String)> = Vec::new();
                if let Some((n, e, d)) = author {
                    env.push(("GIT_AUTHOR_NAME", n));
                    env.push(("GIT_AUTHOR_EMAIL", e));
                    env.push(("GIT_AUTHOR_DATE", d));
                }
                if let Some((n, e, d)) = committer {
                    env.push(("GIT_COMMITTER_NAME", n));
                    env.push(("GIT_COMMITTER_EMAIL", e));
                    env.push(("GIT_COMMITTER_DATE", d));
                }
                self.commit_tree(&tree, new_parent.as_deref(), message, &env)?
            };
            new_parent = Some(id.clone());
            new_head = Some(id);
        }
        if let Some(head) = new_head {
            let reference = self.hidden_ref();
            self.update_ref(&reference, &head, Some(&chain[0].commit.0))?;
        }
        Ok(ThinReport {
            kept,
            dropped,
            protected,
        })
    }

    fn checkpoint(
        &mut self,
        message: Option<&str>,
        paths: Option<&[VaultPath]>,
    ) -> Result<CommitId, VcsError> {
        let snap = self.snapshot(&SnapshotRequest {
            trigger: SnapshotTrigger::BeforeBulk("checkpoint".to_string()),
            changed_paths: None,
            time: None,
        })?;
        let snapshot_id = snap.commit.map(|c| c.0).unwrap_or_default();
        let head = self.rev("HEAD^{commit}")?;
        let tree = match paths {
            None => self
                .rev(&format!("{snapshot_id}^{{tree}}"))?
                .ok_or_else(|| VcsError::Git("the snapshot has no tree".to_string()))?,
            Some(paths) => {
                let tmp = self.temp_index()?;
                let result = (|| -> Result<String, VcsError> {
                    if let Some(h) = &head {
                        let out = self
                            .git()
                            .env("GIT_INDEX_FILE", tmp.as_os_str())
                            .run(&["read-tree", h])?;
                        if !out.ok {
                            return Err(failure(&out, "read-tree"));
                        }
                    }
                    for p in paths {
                        let rp = self.repo_path(p);
                        let exists = std::fs::symlink_metadata(self.info.root.join(&rp))
                            .map(|m| !m.is_dir())
                            .unwrap_or(false);
                        let flag = if exists { "--add" } else { "--force-remove" };
                        let out = self.git().env("GIT_INDEX_FILE", tmp.as_os_str()).run(&[
                            "update-index",
                            flag,
                            "--",
                            &rp,
                        ])?;
                        if !out.ok {
                            return Err(failure(&out, "update-index"));
                        }
                    }
                    let out = self
                        .git()
                        .env("GIT_INDEX_FILE", tmp.as_os_str())
                        .run(&["write-tree"])?;
                    if out.ok {
                        Ok(out.text())
                    } else {
                        Err(failure(&out, "write-tree"))
                    }
                })();
                let _ = std::fs::remove_file(&tmp);
                result?
            }
        };
        // What changed, for the summary and to refuse an empty commit.
        let changed = match &head {
            Some(h) => self.git().run(&[
                "diff-tree",
                "-r",
                "--name-only",
                "--no-commit-id",
                "-z",
                h,
                &tree,
            ])?,
            None => self
                .git()
                .run(&["ls-tree", "-r", "--name-only", "-z", &tree])?,
        };
        let names: Vec<String> = changed
            .stdout
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if names.is_empty() {
            return Err(VcsError::Git("nothing to commit".to_string()));
        }
        let subject = match message {
            Some(m) if !m.trim().is_empty() => m.trim().to_string(),
            _ => {
                let shown: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
                if names.len() > 3 {
                    format!(
                        "Version — {} and {} more",
                        shown.join(", "),
                        names.len() - 3
                    )
                } else {
                    format!("Version — {}", shown.join(", "))
                }
            }
        };
        let body = format!(
            "{subject}\n\nRegolith-Snapshot: {snapshot_id}\nRegolith-Snapshot-Tree: {tree}\n"
        );
        let env = if self.user_ident_missing() {
            self.ident_env()
        } else {
            Vec::new()
        };
        let commit = self.commit_tree(&tree, head.as_deref(), &body, &env)?;
        // The guard the session checks (against cached info) belongs here too, against fresh
        // state: an external `git checkout <oid>` after open leaves `info()` stale, and
        // `update-ref HEAD` at the same oid would happily advance a detached HEAD and leave
        // the branch behind. Refreshing immediately before the update shrinks that window to
        // the update itself. An unborn HEAD (no branch, no head) is valid and still proceeds;
        // the compare-and-swap below still expects the `head` read at the start.
        self.refresh_info()?;
        if self.info.branch.is_none() && self.info.head.is_some() {
            return Err(VcsError::Git(
                "HEAD is detached; there is no branch to checkpoint onto".to_string(),
            ));
        }
        self.update_ref("HEAD", &commit, head.as_deref())?;
        // Bring the index in line with what was committed; the working tree is not touched. A
        // whole-tree version uses `read-tree`, which also works with an unborn HEAD where
        // `reset -q` fails (D268). Path mode keeps `reset -q -- <paths>`.
        let settle = match paths {
            None => self.git().run(&["read-tree", &commit])?,
            Some(paths) => {
                let rps: Vec<String> = paths.iter().map(|p| self.repo_path(p)).collect();
                let mut args: Vec<&str> = vec!["reset", "-q", "--"];
                args.extend(rps.iter().map(String::as_str));
                self.git().run(&args)?
            }
        };
        if !settle.ok {
            return Err(failure(&settle, "read-tree"));
        }
        self.refresh_info()?;
        Ok(CommitId(commit))
    }

    fn status(&self) -> Result<Vec<FileStatus>, VcsError> {
        self.ensure_offline_safe()?;
        let out = self
            .git()
            .run(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
        if !out.ok {
            return Err(failure(&out, "status"));
        }
        let mut v = Vec::new();
        let mut parts = out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty());
        while let Some(entry) = parts.next() {
            if entry.len() < 4 {
                continue;
            }
            let (x, y) = (entry[0] as char, entry[1] as char);
            let path = String::from_utf8_lossy(&entry[3..]).into_owned();
            if x == 'R' || x == 'C' {
                parts.next();
            }
            let state = if x == '?' && y == '?' {
                FileState::Untracked
            } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
                FileState::Conflicted
            } else if x == 'D' || y == 'D' {
                FileState::Deleted
            } else if x == 'A' {
                FileState::Added
            } else {
                FileState::Modified
            };
            if let Some(vp) = self.vault_path(&path) {
                v.push(FileStatus { path: vp, state });
            }
        }
        Ok(v)
    }

    fn index_is_clean(&self) -> Result<bool, VcsError> {
        // An unborn HEAD has no tree to compare against; anything in the index would be swept into
        // the first version, so "clean" means the index is empty.
        if self.rev("HEAD^{commit}")?.is_none() {
            let out = self.git().run(&["ls-files", "--cached"])?;
            if !out.ok {
                return Err(failure(&out, "ls-files"));
            }
            return Ok(out.text().trim().is_empty());
        }
        let out = self
            .git()
            .run(&["diff-index", "--cached", "--quiet", "HEAD", "--"])?;
        match out.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failure(&out, "diff-index")),
        }
    }

    fn divergence(&self) -> Result<Option<Divergence>, VcsError> {
        let up = self.git().run(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ])?;
        if !up.ok || up.text().is_empty() {
            return Ok(None);
        }
        let (ahead, behind) = self.counts("@{upstream}")?;
        Ok(Some(Divergence { ahead, behind }))
    }

    fn note_history(&self, path: &VaultPath) -> Result<Vec<HistoryEntry>, VcsError> {
        let rp = self.repo_path(path);
        let mut entries: Vec<(HistoryEntry, String)> = Vec::new();
        let sources: [(Option<String>, HistoryKind); 2] = [
            (
                self.rev("HEAD^{commit}")?.map(|_| "HEAD".to_string()),
                HistoryKind::Version,
            ),
            (
                self.rev(&format!("{}^{{commit}}", self.hidden_ref()))?
                    .map(|_| self.hidden_ref()),
                HistoryKind::Save,
            ),
        ];
        for (rev, kind) in sources {
            let Some(rev) = rev else { continue };
            let out = self
                .git()
                .run(&["log", "--format=%H%x1f%ct%x1f%s", &rev, "--", &rp])?;
            if !out.ok {
                // A failed read is not evidence of an empty history. Return Git's own diagnosis so
                // the session can report it instead of presenting a partial list as authoritative.
                return Err(failure(&out, "log"));
            }
            for line in out.text().lines() {
                let mut f = line.split('\u{1f}');
                let (Some(h), Some(t), Some(s)) = (f.next(), f.next(), f.next()) else {
                    continue;
                };
                let blob = self.rev(&format!("{h}:{rp}"))?.unwrap_or_default();
                entries.push((
                    HistoryEntry {
                        commit: CommitId(h.to_string()),
                        time: t.parse().unwrap_or(0),
                        summary: s.to_string(),
                        kind,
                    },
                    blob,
                ));
            }
        }
        // Newest first; checkpoints before snapshots at the same second.
        entries.sort_by(|a, b| {
            b.0.time
                .cmp(&a.0.time)
                .then((a.0.kind == HistoryKind::Save).cmp(&(b.0.kind == HistoryKind::Save)))
        });
        let mut out: Vec<(HistoryEntry, String)> = Vec::new();
        for (entry, blob) in entries {
            if let Some((last, last_blob)) = out.last_mut()
                && *last_blob == blob
            {
                if last.kind == HistoryKind::Save && entry.kind == HistoryKind::Version {
                    *last = entry;
                }
                continue;
            }
            out.push((entry, blob));
        }
        Ok(out.into_iter().map(|(e, _)| e).collect())
    }

    fn file_at(&self, commit: &CommitId, path: &VaultPath) -> Result<Option<Vec<u8>>, VcsError> {
        validated_commit_id(commit)?;
        if self.rev(&format!("{}^{{commit}}", commit.0))?.is_none() {
            return Err(VcsError::Git(format!("unknown commit {}", commit.0)));
        }
        // Resolve the tree entry first: a missing path is a successful `None`, but a failed object
        // read must not be reported as a version with no text (D186).
        let Some(blob) = self.rev(&format!("{}:{}", commit.0, self.repo_path(path)))? else {
            return Ok(None);
        };
        let out = self.git().run(&["cat-file", "blob", &blob])?;
        if !out.ok {
            return Err(failure(&out, "cat-file blob"));
        }
        Ok(Some(out.stdout))
    }

    fn changed_between(
        &self,
        from: Option<&CommitId>,
        to: &CommitId,
    ) -> Result<Vec<VaultPath>, VcsError> {
        if let Some(from) = from {
            validated_commit_id(from)?;
        }
        validated_commit_id(to)?;
        // `--root` compares a root commit with the empty tree, so the oldest version still lists
        // what it added. A pair is the ordinary case and never includes the commit id line.
        let out = match from {
            Some(from) => self.git().run(&[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "-r",
                "-z",
                &from.0,
                &to.0,
            ])?,
            None => self.git().run(&[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "--name-only",
                "-r",
                "-z",
                &to.0,
            ])?,
        };
        if !out.ok {
            return Err(failure(&out, "diff-tree"));
        }
        Ok(out
            .stdout
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .filter_map(|s| VaultPath::new(&String::from_utf8_lossy(s)).ok())
            .collect())
    }

    fn restore_content(
        &mut self,
        commit: &CommitId,
        path: &VaultPath,
    ) -> Result<Vec<u8>, VcsError> {
        // Refused before the restore snapshot, so an invalid id has no side effects at all.
        validated_commit_id(commit)?;
        self.snapshot(&SnapshotRequest {
            trigger: SnapshotTrigger::BeforeBulk("restore".to_string()),
            changed_paths: None,
            time: None,
        })?;
        self.file_at(commit, path)?
            .ok_or_else(|| VcsError::Git(format!("{} did not exist at that commit", path.as_str())))
    }

    fn sync(&mut self, options: &SyncOptions) -> Result<SyncReport, VcsError> {
        let remote = remote_name(&options.remote)?;
        self.ensure_offline_safe()?;
        let _ = self.net_git()?;
        if self.in_merge() || !self.conflict_paths()?.is_empty() {
            return Err(VcsError::Unresolved);
        }
        self.snapshot(&SnapshotRequest {
            trigger: SnapshotTrigger::BeforeBulk("sync".to_string()),
            changed_paths: None,
            time: None,
        })?;
        let mut report = SyncReport {
            snapshotted: true,
            fetched: false,
            integration: Integration::None,
            pushed: false,
            diverged: false,
            conflicts: Vec::new(),
        };
        let fetch = self.net(NetworkCommand::Fetch, &["fetch", "-q", "--", remote])?;
        if !fetch.ok {
            return Err(failure(&fetch, "fetch"));
        }
        report.fetched = true;
        self.refresh_info()?;
        let upstream = self.upstream_ref(remote)?;
        if let Some(up) = &upstream {
            let (ahead, behind) = self.counts(up)?;
            if behind > 0 && ahead == 0 {
                let out = self.git().run(&["merge", "-q", "--ff-only", up])?;
                if !out.ok {
                    return Err(failure(&out, "merge"));
                }
                report.integration = Integration::FastForward;
            } else if behind > 0 {
                match options.strategy {
                    SyncStrategy::FastForwardOnly => {
                        report.diverged = true;
                        return Ok(report);
                    }
                    SyncStrategy::Merge => {
                        let out = self.git().run(&["merge", "-q", "--no-edit", up])?;
                        if !out.ok {
                            let conflicts = self.conflict_paths()?;
                            if conflicts.is_empty() {
                                return Err(failure(&out, "merge"));
                            }
                            // Keep our version in the working tree: no conflict markers in a note.
                            // A failed checkout must surface as an error, never as a clean merge
                            // report: the conflict paths stay queryable via `conflicts()`.
                            for p in &conflicts {
                                let rp = self.repo_path(p);
                                let out = self.git().run(&["checkout", "--ours", "--", &rp])?;
                                if !out.ok {
                                    return Err(failure(&out, "checkout --ours"));
                                }
                            }
                            report.integration = Integration::Merge;
                            report.conflicts = conflicts;
                            self.refresh_info()?;
                            return Ok(report);
                        }
                        report.integration = Integration::Merge;
                    }
                    SyncStrategy::Rebase => {
                        let out = self.git().run(&["rebase", "-q", up])?;
                        if !out.ok {
                            let conflicts = self.conflict_paths()?;
                            // An abort that did not happen leaves the rebase in progress, so it
                            // surfaces as an error rather than a diverged report (as above, the
                            // state and its conflicts stay queryable afterwards).
                            let aborted = self.git().run(&["rebase", "--abort"])?;
                            if !aborted.ok {
                                return Err(failure(&aborted, "rebase --abort"));
                            }
                            report.diverged = true;
                            report.conflicts = conflicts;
                            self.refresh_info()?;
                            return Ok(report);
                        }
                        report.integration = Integration::Rebase;
                    }
                }
            }
        }
        self.refresh_info()?;
        if options.push {
            let needs_push = match &upstream {
                Some(up) => self.counts(up)?.0 > 0 || report.integration != Integration::None,
                None => self.info.head.is_some(),
            };
            if needs_push {
                self.push_branch(remote)?;
                report.pushed = true;
            }
        }
        Ok(report)
    }

    fn conflicts(&self) -> Result<Vec<VaultPath>, VcsError> {
        self.conflict_paths()
    }

    fn conflict_sides(&self, path: &VaultPath) -> Result<ConflictSides, VcsError> {
        let rp = self.repo_path(path);
        let stage = |n: u8| -> Result<Option<Vec<u8>>, VcsError> {
            let out = self.git().run(&["show", &format!(":{n}:{rp}")])?;
            Ok(out.ok.then_some(out.stdout))
        };
        let ours = stage(2)?
            .ok_or_else(|| VcsError::Git(format!("{} is not in conflict", path.as_str())))?;
        let theirs = stage(3)?.unwrap_or_default();
        Ok(ConflictSides {
            base: stage(1)?,
            ours,
            theirs,
        })
    }

    fn resolve_conflict(&mut self, path: &VaultPath, resolved: &[u8]) -> Result<(), VcsError> {
        self.ensure_offline_safe()?;
        let rp = self.repo_path(path);
        write_file_atomic(&self.info.root.join(&rp), resolved)
            .map_err(|e| VcsError::Io(e.to_string()))?;
        let out = self.git().run(&["add", "--", &rp])?;
        if out.ok {
            Ok(())
        } else {
            Err(failure(&out, "add"))
        }
    }

    fn complete_merge(
        &mut self,
        message: Option<&str>,
        push: bool,
    ) -> Result<SyncReport, VcsError> {
        self.ensure_offline_safe()?;
        if !self.conflict_paths()?.is_empty() {
            return Err(VcsError::Unresolved);
        }
        let mut args = vec!["commit", "-q"];
        match message {
            Some(m) if !m.trim().is_empty() => {
                args.push("-m");
                args.push(m);
            }
            _ => args.push("--no-edit"),
        }
        let env_missing = self.user_ident_missing();
        let mut g = self.git();
        if env_missing {
            for (k, v) in self.ident_env() {
                g = g.env(k, v);
            }
        }
        let out = g.run(&args)?;
        self.record(&args.join(" "), &out);
        if !out.ok {
            return Err(failure(&out, "commit"));
        }
        self.refresh_info()?;
        let mut pushed = false;
        if push {
            let remote = self.default_remote()?;
            self.push_branch(&remote)?;
            pushed = true;
        }
        Ok(SyncReport {
            snapshotted: false,
            fetched: false,
            integration: Integration::Merge,
            pushed,
            diverged: false,
            conflicts: Vec::new(),
        })
    }

    fn push_snapshots(&mut self, remote: &str) -> Result<(), VcsError> {
        let remote = remote_name(remote)?;
        self.ensure_offline_safe()?;
        let r = self.hidden_ref();
        let spec = format!("{r}:{r}");
        let out = self.net(NetworkCommand::Push, &["push", "-q", "--", remote, &spec])?;
        if out.ok {
            Ok(())
        } else {
            Err(failure(&out, "push"))
        }
    }

    fn git_log(&self) -> Vec<String> {
        self.log.clone()
    }
}

impl Repo {
    /// The remote of the current branch's upstream, else `origin`.
    fn default_remote(&self) -> Result<String, VcsError> {
        if let Some(branch) = &self.info.branch {
            let out = self
                .git()
                .run(&["config", "--get", &format!("branch.{branch}.remote")])?;
            if out.ok && !out.text().is_empty() {
                return Ok(out.text());
            }
        }
        Ok("origin".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_round_trip_through_the_message() {
        for t in [
            SnapshotTrigger::Idle,
            SnapshotTrigger::FocusLost,
            SnapshotTrigger::LastWindowClosed,
            SnapshotTrigger::AppClose,
            SnapshotTrigger::BeforeBulk("rename".to_string()),
        ] {
            assert_eq!(trigger_from(&trigger_text(&t)), t);
        }
    }

    #[test]
    fn device_names_are_made_safe_for_a_ref() {
        assert_eq!(sanitize_device("my laptop"), "my-laptop");
        assert_eq!(sanitize_device(""), "device");
    }

    #[test]
    fn author_lines_are_split() {
        let (n, e, d) = parse_author("author A B <a@b.c> 1700000000 +0100").expect("parsed");
        assert_eq!(
            (n.as_str(), e.as_str(), d.as_str()),
            ("A B", "a@b.c", "@1700000000 +0100")
        );
    }
}
