//! Running the `git` binary under Regolith's offline policy (REQ-OFF-1, D184, D185, D186).
//!
//! Local work and explicit remote work have different runners. Every invocation disables configured
//! hooks, fsmonitor, automatic maintenance, recursive submodules, external diff/textconv and signing.
//! Local invocations also prohibit every transport and lazy object fetches. Only [`RemoteGit`] can run
//! `fetch` or `push`, and those are the only production operations allowed to contact a remote.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use regolith_markdown_vault_core::path_is_local;

use crate::contract::VcsError;

/// What a git command returned.
pub(crate) struct Out {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Out {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }
}

/// Standard local install directories searched when `PATH` lacks `git` or is empty/unset, as
/// happens for GUI and desktop launcher processes. Only used on Unix; Windows keeps its PATH-only
/// lookup.
#[cfg(unix)]
const STANDARD_LOCAL_BIN_DIRS: &[&str] = &[
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/local/sbin",
    "/usr/sbin",
    "/sbin",
];

fn find_in_dir(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    if !path_is_local(dir) {
        return None;
    }
    for name in names {
        let candidate = dir.join(name);
        if path_is_local(&candidate) && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Look for `git` on `PATH`, then (on Unix) in the standard local install directories. Every
/// candidate is validated as a local path and returned as an explicit path so `Command` cannot
/// search the unsanitized `PATH` again.
pub(crate) fn find_on_path() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd"]
    } else {
        &["git"]
    };
    let cwd = std::env::current_dir().ok();
    if let Some(path) = std::env::var_os("PATH") {
        for mut dir in std::env::split_paths(&path) {
            if dir.as_os_str().is_empty() {
                // An empty PATH component means the process cwd. Keep the executed path explicit
                // so Command cannot search the unsanitized PATH again after this check.
                dir = PathBuf::from(".");
            }
            if !dir.is_absolute() {
                match &cwd {
                    Some(cwd) => dir = cwd.join(dir),
                    None => continue,
                }
            }
            if let Some(found) = find_in_dir(&dir, names) {
                return Some(found);
            }
        }
    }
    #[cfg(unix)]
    for dir in STANDARD_LOCAL_BIN_DIRS {
        if let Some(found) = find_in_dir(Path::new(dir), names) {
            return Some(found);
        }
    }
    None
}

/// How many times a network git command (`fetch`, `push`) is tried: the first try and four retries (D105).
pub(crate) const NET_ATTEMPTS: u32 = 5;
/// The pause between two tries of a network git command (D105). Never back to back.
pub(crate) const NET_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(5);
const _: () = assert!(NET_ATTEMPTS >= 5);
const _: () = assert!(NET_RETRY_DELAY.as_secs() >= 5);

/// Whether a failed network git command failed for a reason that a later try can fix: the host could not be reached,
/// or the connection timed out or broke. Authentication failures, rejected pushes and every other failure are not
/// retried, because a retry cannot change their outcome (D105). The text is git's (or curl's, or ssh's), read with
/// `LC_ALL=C` so that it is in English.
pub(crate) fn is_transient_network_failure(stderr: &str) -> bool {
    const TRANSIENT: &[&str] = &[
        "could not resolve host",
        "temporary failure in name resolution",
        "name or service not known",
        "failed to connect",
        "connection timed out",
        "operation timed out",
        "connection refused",
        "connection reset",
        "network is unreachable",
        "no route to host",
        "the remote end hung up unexpectedly",
        "early eof",
        "broken pipe",
        "kex_exchange_identification",
    ];
    let text = stderr.to_lowercase();
    TRANSIENT.iter().any(|p| text.contains(p))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunMode {
    Local,
    LocalClone,
    Fetch,
    Push,
}

/// Trace2 targets must be explicitly disabled, not removed: Git 2.56.1 falls back to system/global
/// `trace2.*Target` configuration when the corresponding environment variable is unset or empty.
const TRACE2_TARGET_ENV: &[&str] = &["GIT_TRACE2", "GIT_TRACE2_EVENT", "GIT_TRACE2_PERF"];

fn environment_name_is(name: &OsStr, expected: &str) -> bool {
    if cfg!(windows) {
        name.to_string_lossy().eq_ignore_ascii_case(expected)
    } else {
        name == OsStr::new(expected)
    }
}

fn is_trace2_environment(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    if cfg!(windows) {
        name.get(.."GIT_TRACE2".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("GIT_TRACE2"))
    } else {
        name.starts_with("GIT_TRACE2")
    }
}

/// Process-wide Git settings that can redirect a command away from `cwd`, replace its configuration,
/// choose helper programs, or copy remote credentials into trace files. They are removed before the
/// small set of environment variables Regolith supplies itself is applied. `GIT_INDEX_FILE` is the one
/// intentional exception: snapshots use a private temporary index.
const INHERITED_GIT_ENV_TO_REMOVE: &[&str] = &[
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_QUARANTINE_PATH",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_REPLACE_REF_BASE",
    "GIT_GRAFT_FILE",
    "GIT_EXEC_PATH",
    "GIT_TEMPLATE_DIR",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_EXTERNAL_DIFF",
    "GIT_TRACE",
    "GIT_TRACE2",
    "GIT_TRACE2_EVENT",
    "GIT_TRACE2_PERF",
    "GIT_TRACE2_REDACT",
    "GIT_TRACE2_PARENT_SID",
    "GIT_TRACE2_PARENT_NAME",
    "GIT_TRACE2_CONFIG_PARAMS",
    "GIT_TRACE2_ENV_VARS",
    "GIT_TRACE2_DST_DEBUG",
    "GIT_TRACE2_BRIEF",
    "GIT_TRACE2_EVENT_BRIEF",
    "GIT_TRACE2_EVENT_NESTING",
    "GIT_TRACE2_PERF_BRIEF",
    "GIT_TRACE2_MAX_FILES",
    "GIT_TRACE_PACKET",
    "GIT_TRACE_PERFORMANCE",
    "GIT_TRACE_SETUP",
    "GIT_TRACE_CURL",
    "GIT_TRACE_CURL_NO_DATA",
    "GIT_TRACE_SSH",
    "GIT_TRACE_GIT",
    "GIT_TRACE_REFS",
];

/// A git invocation in progress. This runner cannot contact a remote.
pub(crate) struct Git<'a> {
    pub binary: &'a Path,
    pub cwd: &'a Path,
    envs: Vec<(OsString, OsString)>,
    stdin: Option<Vec<u8>>,
    work_tree: Option<PathBuf>,
    check_policy: bool,
}

/// The only runner that may contact a remote, and only through `fetch` or `push`.
pub(crate) struct RemoteGit<'a> {
    git: Git<'a>,
}

impl<'a> Git<'a> {
    pub(crate) fn local(binary: &'a Path, cwd: &'a Path) -> Git<'a> {
        Git {
            binary,
            cwd,
            envs: Vec::new(),
            stdin: None,
            work_tree: None,
            check_policy: false,
        }
    }

    pub(crate) fn remote(binary: &'a Path, cwd: &'a Path) -> RemoteGit<'a> {
        RemoteGit {
            git: Git::local(binary, cwd).work_tree(cwd).checked(),
        }
    }

    /// Pin the worktree after inherited and caller-supplied environment has been filtered. Repository
    /// configuration cannot redirect a validated command through `core.worktree` (D186).
    pub(crate) fn work_tree(mut self, path: &'a Path) -> Self {
        self.work_tree = Some(path.to_path_buf());
        self
    }

    /// Revalidate repository policy immediately before every spawned process. The scan itself uses an
    /// unchecked runner so it cannot recurse (D186).
    pub(crate) fn checked(mut self) -> Self {
        self.check_policy = true;
        self
    }

    pub(crate) fn env(mut self, key: &str, value: impl Into<OsString>) -> Self {
        self.envs.push((OsString::from(key), value.into()));
        self
    }

    pub(crate) fn stdin(mut self, data: Vec<u8>) -> Self {
        self.stdin = Some(data);
        self
    }

    fn command(&self, args: &[&str], mode: RunMode) -> Command {
        self.command_inner(args, mode, false)
    }

    /// The runner construction, with one deliberate variation: `allow_auto_gc` omits the
    /// `gc.auto=0` setting, which exists to stop ordinary commands triggering a collection on
    /// their own. The detached maintenance `gc --auto` is itself that collection, so the
    /// setting would make it a no-op; every other part of the fence is shared (N6).
    fn command_inner(&self, args: &[&str], mode: RunMode, allow_auto_gc: bool) -> Command {
        let mut cmd = Command::new(self.binary);
        cmd.current_dir(self.cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        // The parent process must not be able to redirect Git to another repository/configuration or
        // select helper programs. Preserve `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_SYSTEM`: the safety
        // fence must see the same global filters that a later checkout would see.
        for key in INHERITED_GIT_ENV_TO_REMOVE {
            cmd.env_remove(key);
        }
        // Also remove future/unknown Trace2 selectors rather than only the ones known today.
        for (key, _) in std::env::vars_os() {
            if is_trace2_environment(&key) {
                cmd.env_remove(key);
            }
        }
        // Regolith's own settings come next. Filtered caller settings are never applied; the
        // temporary snapshot index is the one intentional exception.
        for (key, value) in &self.envs {
            let filtered = INHERITED_GIT_ENV_TO_REMOVE
                .iter()
                .any(|name| environment_name_is(key, name))
                || is_trace2_environment(key);
            if !filtered || environment_name_is(key, "GIT_INDEX_FILE") {
                // Remove the inherited spelling first so Windows' case-insensitive environment
                // cannot retain a different-case value beside the caller's effective last value.
                cmd.env_remove(key);
                cmd.env(key, value);
            }
        }
        if let Some(work_tree) = &self.work_tree {
            cmd.env("GIT_WORK_TREE", work_tree);
        }
        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_EDITOR", "true")
            .env("GIT_SEQUENCE_EDITOR", "true")
            .env("GIT_PAGER", "")
            .env("LC_ALL", "C");
        for key in TRACE2_TARGET_ENV {
            // Verified against Git 2.56.1: unset or empty still honors system/global Trace2 targets.
            cmd.env(key, "0");
        }

        // Command-scope configuration overrides repository, worktree and global configuration. `/dev/null`
        // is Git's documented way to disable every hook; Windows' null device is `NUL`.
        let hooks_path = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let mut settings: Vec<String> = vec![
            format!("core.hooksPath={hooks_path}"),
            "core.fsmonitor=false".to_string(),
            "commit.gpgSign=false".to_string(),
            "push.gpgSign=false".to_string(),
            "log.showSignature=false".to_string(),
            "merge.verifySignatures=false".to_string(),
            "maintenance.auto=false".to_string(),
        ];
        if !allow_auto_gc {
            settings.push("gc.auto=0".to_string());
        }
        settings.extend([
            "submodule.recurse=false".to_string(),
            "fetch.recurseSubmodules=false".to_string(),
            "push.recurseSubmodules=false".to_string(),
        ]);
        for setting in settings {
            cmd.arg("-c").arg(setting);
        }
        match mode {
            RunMode::Local => {
                cmd.arg("-c").arg("protocol.allow=never");
                cmd.env("GIT_NO_LAZY_FETCH", "1")
                    .env("GIT_ALLOW_PROTOCOL", "")
                    .env("GIT_PROTOCOL_FROM_USER", "0");
            }
            RunMode::LocalClone => {
                cmd.arg("-c").arg("protocol.allow=never");
                cmd.arg("-c").arg("protocol.file.allow=always");
                cmd.env("GIT_NO_LAZY_FETCH", "1")
                    .env("GIT_ALLOW_PROTOCOL", "file")
                    .env("GIT_PROTOCOL_FROM_USER", "0");
            }
            RunMode::Fetch => {
                // An explicit fetch must be able to hydrate a partial clone. It contacts only the named
                // remote because recursive submodule fetching is disabled above and on the command line.
            }
            RunMode::Push => {
                // Pushing must not implicitly fetch missing objects from some other promisor remote.
                cmd.env("GIT_NO_LAZY_FETCH", "1");
            }
        }
        cmd.args(hardened_args(args));
        cmd
    }
}

pub(crate) fn ensure_local_path(path: &Path, setting: &str) -> Result<(), VcsError> {
    if path_is_local(path) {
        Ok(())
    } else {
        Err(VcsError::OfflinePolicyRefusal(format!(
            "offline Git policy refuses {setting}: paths must be local"
        )))
    }
}

fn effective_environment(
    envs: &[(OsString, OsString)],
    key: &str,
    include_inherited: bool,
) -> Option<OsString> {
    envs.iter()
        .rev()
        .find(|(name, _)| environment_name_is(name, key))
        .map(|(_, value)| value.clone())
        .or_else(|| include_inherited.then(|| std::env::var_os(key)).flatten())
}

fn local_environment_path(cwd: &Path, key: &str, value: OsString) -> Result<PathBuf, VcsError> {
    let path = PathBuf::from(value);
    ensure_local_path(&path, key)?;
    let anchored = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    ensure_local_path(&anchored, key)?;
    Ok(anchored)
}

fn validate_config_environment(envs: &[(OsString, OsString)], cwd: &Path) -> Result<(), VcsError> {
    let global = effective_environment(envs, "GIT_CONFIG_GLOBAL", true);
    let system = effective_environment(envs, "GIT_CONFIG_SYSTEM", true);
    let home = effective_environment(envs, "HOME", true).filter(|value| !value.is_empty());
    let xdg =
        effective_environment(envs, "XDG_CONFIG_HOME", true).filter(|value| !value.is_empty());

    if let Some(value) = global.clone() {
        local_environment_path(cwd, "GIT_CONFIG_GLOBAL", value)?;
    }
    if let Some(value) = system.clone() {
        local_environment_path(cwd, "GIT_CONFIG_SYSTEM", value)?;
    }
    #[cfg(unix)]
    if system.is_none() {
        ensure_local_path(Path::new("/etc/gitconfig"), "GIT_CONFIG_SYSTEM")?;
    }

    let home = match home {
        Some(value) => Some(local_environment_path(cwd, "HOME", value)?),
        None => match std::env::home_dir() {
            Some(path) => {
                ensure_local_path(&path, "HOME")?;
                Some(path)
            }
            None => None,
        },
    };
    let xdg = match xdg {
        Some(value) => Some(local_environment_path(cwd, "XDG_CONFIG_HOME", value)?),
        None => None,
    };

    // With GIT_CONFIG_GLOBAL unset, Git reads both default user files. Validate the paths, not
    // their contents: authentication and credential helpers in those files must remain available.
    if global.is_none() {
        if let Some(home) = &home {
            ensure_local_path(&home.join(".gitconfig"), "default global Git config")?;
        }
        let xdg_base = xdg.or_else(|| home.as_ref().map(|home| home.join(".config")));
        if let Some(xdg) = xdg_base {
            ensure_local_path(&xdg.join("git/config"), "default global Git config")?;
        }
    }

    // Inherited GIT_INDEX_FILE is removed by the runner. Only Regolith's last caller value is
    // effective, and it must name the validated private temporary index.
    if let Some(value) = effective_environment(envs, "GIT_INDEX_FILE", false) {
        local_environment_path(cwd, "GIT_INDEX_FILE", value)?;
    }
    Ok(())
}

impl<'a> Git<'a> {
    fn execute(self, args: &[&str], mode: RunMode) -> Result<Out, VcsError> {
        validate_config_environment(&self.envs, self.cwd)?;
        ensure_local_path(self.binary, "Git binary")?;
        ensure_local_path(self.cwd, "repository root")?;
        if self.check_policy {
            crate::repo::ensure_offline_safe_at(self.binary, self.cwd)?;
        }
        let mut cmd = self.command(args, mode);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VcsError::GitBinaryMissing(missing_hint())
            } else {
                VcsError::Io(e.to_string())
            }
        })?;
        if let Some(data) = self.stdin
            && let Some(mut pipe) = child.stdin.take()
        {
            // A command that exits early closes the pipe; its own exit status says what happened.
            let _ = pipe.write_all(&data);
        }
        let output = child
            .wait_with_output()
            .map_err(|e| VcsError::Io(e.to_string()))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        Ok(Out {
            ok: output.status.success(),
            code: output.status.code(),
            stdout: output.stdout,
            stderr: redact_git_diagnostics(stderr.trim()),
        })
    }

    pub(crate) fn run(self, args: &[&str]) -> Result<Out, VcsError> {
        self.execute(args, RunMode::Local)
    }
}

impl<'a> RemoteGit<'a> {
    pub(crate) fn fetch(self, args: &[&str]) -> Result<Out, VcsError> {
        if args.first() != Some(&"fetch") {
            return Err(remote_subcommand_refusal());
        }
        self.git.execute(args, RunMode::Fetch)
    }

    pub(crate) fn push(self, args: &[&str]) -> Result<Out, VcsError> {
        if args.first() != Some(&"push") {
            return Err(remote_subcommand_refusal());
        }
        self.git.execute(args, RunMode::Push)
    }
}

fn remote_subcommand_refusal() -> VcsError {
    VcsError::Git("the remote Git runner permits only explicit fetch and push".to_string())
}

/// Defenses that depend on the subcommand. Global policy is added by [`Git::command`].
fn hardened_args<'a>(args: &'a [&'a str]) -> Vec<&'a str> {
    let mut hardened = args.to_vec();
    let Some(command) = args.first() else {
        return hardened;
    };
    let mut flags: Vec<&str> = match *command {
        "diff" | "diff-tree" | "log" | "show" => vec!["--no-ext-diff", "--no-textconv"],
        "commit" | "merge" | "rebase" => vec!["--no-gpg-sign"],
        "fetch" | "push" | "clone" | "checkout" | "reset" => vec!["--no-recurse-submodules"],
        _ => Vec::new(),
    };
    if *command == "merge" {
        flags.push("--no-stat");
    }
    hardened.splice(1..1, flags);
    hardened
}

/// Clone one already-validated local path. The local-clone mode permits only the `file` transport,
/// never HTTP, SSH, Git's own `ext` helper or an scp-style remote.
pub(crate) fn clone_local(
    binary: &Path,
    cwd: &Path,
    source: &Path,
    destination: &Path,
) -> Result<Out, VcsError> {
    let source = source.to_str().ok_or_else(|| {
        VcsError::OfflinePolicyRefusal("local clone paths must be UTF-8".to_string())
    })?;
    let destination = destination.to_str().ok_or_else(|| {
        VcsError::OfflinePolicyRefusal("local clone paths must be UTF-8".to_string())
    })?;
    Git::local(binary, cwd).execute(
        &[
            "clone",
            "-q",
            "--local",
            "--no-checkout",
            "--",
            source,
            destination,
        ],
        RunMode::LocalClone,
    )
}

/// Build the detached maintenance compaction command (`git gc --auto --quiet`, D268 §9) through
/// the same runner construction as every other local invocation: the inherited-environment
/// fence (including the dynamic `GIT_TRACE2*` sweep and explicitly zeroed Trace2 targets), the
/// hooks/signing/submodule `-c` settings, and the local mode's transport bans all come from
/// [`Git::command_inner`], so there is one fence list to maintain (N6). The only setting not
/// reused is `gc.auto=0` (see there). `--prune=now` is never added: `--auto` honours git's
/// thresholds and default grace. The caller spawns the command detached and reaps it.
pub(crate) fn maintenance_gc_command(binary: &Path, root: &Path) -> Result<Command, VcsError> {
    ensure_local_path(binary, "Git binary")?;
    ensure_local_path(root, "repository root")?;
    let mut cmd =
        Git::local(binary, root).command_inner(&["gc", "--auto", "--quiet"], RunMode::Local, true);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

/// What to tell a user whose machine has no `git`.
pub(crate) fn missing_hint() -> String {
    "The git program was not found. Install git (https://git-scm.com/downloads) or make sure it is \
     on PATH to sync with a remote; everything else keeps working."
        .to_string()
}

/// Turn a failed command into an error carrying git's own words.
pub(crate) fn failure(out: &Out, what: &str) -> VcsError {
    let msg = if out.stderr.is_empty() {
        format!("git {what} failed")
    } else {
        redact_git_diagnostics(&out.stderr)
    };
    VcsError::Git(msg)
}

/// Remove credentials before Git diagnostics reach an error or the in-app log. Git echoes the remote
/// URL in failures, including its userinfo and query string; neither belongs in either surface.
pub(crate) fn redact_git_diagnostics(text: &str) -> String {
    redact_query_values(&redact_url_userinfo(text))
}

fn redact_url_userinfo(text: &str) -> String {
    let mut out = text.to_string();
    let mut from = 0;
    while let Some(relative) = out[from..].find("://") {
        let authority = from + relative + 3;
        let end = out[authority..]
            .find(['/', '?', '#'])
            .map_or(out.len(), |offset| authority + offset);
        if let Some(at) = out[authority..end].rfind('@') {
            out.replace_range(authority..authority + at, "redacted");
            from = authority + "redacted".len() + 1;
        } else {
            from = end.max(authority.saturating_add(3).min(out.len()));
        }
    }
    out
}

fn redact_query_values(text: &str) -> String {
    fn boundary(character: char) -> bool {
        character.is_whitespace()
            || matches!(
                character,
                '\'' | '"' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '#'
            )
    }

    fn push_query(out: &mut String, query: &str) {
        let mut start = 0;
        for (at, character) in query.char_indices() {
            if matches!(character, '&' | ';') {
                push_query_part(out, &query[start..at]);
                out.push(character);
                start = at + character.len_utf8();
            }
        }
        push_query_part(out, &query[start..]);
    }

    fn push_query_part(out: &mut String, part: &str) {
        if let Some(equals) = part.find('=') {
            out.push_str(&part[..=equals]);
            out.push_str("redacted");
        } else {
            out.push_str(part);
        }
    }

    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(relative) = text[from..].find('?') {
        let question = from + relative;
        let end = text[question + 1..]
            .find(boundary)
            .map_or(text.len(), |offset| question + 1 + offset);
        out.push_str(&text[from..=question]);
        push_query(&mut out, &text[question + 1..end]);
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(cmd: &'a Command, key: &str) -> Option<&'a std::ffi::OsStr> {
        cmd.get_envs()
            .find(|(name, _)| *name == std::ffi::OsStr::new(key))
            .and_then(|(_, value)| value)
    }

    fn removed(cmd: &Command, key: &str) -> bool {
        cmd.get_envs()
            .any(|(name, value)| name == std::ffi::OsStr::new(key) && value.is_none())
    }

    fn has_arg(cmd: &Command, expected: &str) -> bool {
        cmd.get_args()
            .any(|arg| arg == std::ffi::OsStr::new(expected))
    }

    #[test]
    fn req_off_1_the_local_runner_blocks_lazy_fetches_and_every_protocol() {
        let git = Git::local(Path::new("git"), Path::new("."))
            .env("GIT_NO_LAZY_FETCH", "0")
            .env("GIT_ALLOW_PROTOCOL", "https")
            .env("GIT_PROTOCOL_FROM_USER", "1");
        let cmd = git.command(&["status"], RunMode::Local);
        assert_eq!(
            env(&cmd, "GIT_NO_LAZY_FETCH"),
            Some(std::ffi::OsStr::new("1"))
        );
        assert_eq!(
            env(&cmd, "GIT_ALLOW_PROTOCOL"),
            Some(std::ffi::OsStr::new(""))
        );
        assert_eq!(
            env(&cmd, "GIT_PROTOCOL_FROM_USER"),
            Some(std::ffi::OsStr::new("0"))
        );
        assert!(
            cmd.get_args()
                .any(|arg| arg == std::ffi::OsStr::new("protocol.allow=never"))
        );
        assert_eq!(env(&cmd, "GIT_EXTERNAL_DIFF"), None);
    }

    #[test]
    fn req_off_1_a_local_fetch_cannot_use_an_allowed_ext_transport() {
        let dir =
            regolith_markdown_testkit::tempdir::TempDir::new("git-protocol").expect("temp dir");
        dir.write("empty.gitconfig", b"").expect("empty config");
        for args in [
            vec!["init", "-q"],
            vec!["remote", "add", "origin", "ext::program-that-must-not-run"],
            vec!["config", "protocol.ext.allow", "always"],
        ] {
            let status = Command::new("git")
                .current_dir(dir.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", dir.path().join("empty.gitconfig"))
                .args(&args)
                .status()
                .expect("arrange the fixture");
            assert!(status.success(), "git {args:?}");
        }
        let out = Git::local(Path::new("git"), dir.path())
            .run(&["fetch", "origin"])
            .expect("the local command runs");
        assert!(!out.ok, "the local runner must refuse the transport");
        assert!(
            out.stderr.contains("transport 'ext' not allowed"),
            "{}",
            out.stderr
        );
    }

    #[test]
    fn req_off_1_only_explicit_fetch_and_push_have_a_remote_runner() {
        let fetch = Git::remote(Path::new("git"), Path::new("."));
        let cmd = fetch.git.command(&["fetch", "origin"], RunMode::Fetch);
        assert_eq!(env(&cmd, "GIT_ALLOW_PROTOCOL"), None);
        assert_eq!(env(&cmd, "GIT_NO_LAZY_FETCH"), None);
        assert!(has_arg(&cmd, "--no-recurse-submodules"));

        let push = Git::remote(Path::new("git"), Path::new("."));
        let cmd = push.git.command(&["push", "origin", "main"], RunMode::Push);
        assert_eq!(env(&cmd, "GIT_ALLOW_PROTOCOL"), None);
        assert_eq!(
            env(&cmd, "GIT_NO_LAZY_FETCH"),
            Some(std::ffi::OsStr::new("1"))
        );
        assert!(has_arg(&cmd, "--no-recurse-submodules"));
    }

    #[test]
    fn req_off_1_inherited_git_environment_cannot_redirect_or_trace_commands() {
        let cmd = Git::local(Path::new("git"), Path::new(".")).command(&["status"], RunMode::Local);
        for key in [
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
            "GIT_PREFIX",
            "GIT_SHALLOW_FILE",
            "GIT_REPLACE_REF_BASE",
            "GIT_EXEC_PATH",
            "GIT_TEMPLATE_DIR",
            "GIT_CEILING_DIRECTORIES",
            "GIT_DISCOVERY_ACROSS_FILESYSTEM",
            "GIT_TRACE",
            "GIT_TRACE_PACKET",
            "GIT_TRACE_CURL",
        ] {
            assert!(removed(&cmd, key), "inherited {key} must be removed");
        }
        assert_eq!(
            final_env(&cmd, "GIT_TRACE2"),
            Some(std::ffi::OsStr::new("0")),
            "Trace2 is explicitly disabled so global/system targets cannot take over"
        );
        let intentional = Git::local(Path::new("git"), Path::new("."))
            .env("GIT_INDEX_FILE", "snapshot.index")
            .command(&["write-tree"], RunMode::Local);
        assert_eq!(
            env(&intentional, "GIT_INDEX_FILE"),
            Some(std::ffi::OsStr::new("snapshot.index")),
            "Regolith's own temporary index is applied after inherited variables are removed"
        );
    }

    #[test]
    fn req_off_1_the_maintenance_gc_command_reuses_the_runner_fence() {
        let cmd = maintenance_gc_command(Path::new("git"), Path::new("repo"))
            .expect("the maintenance command builds");
        for key in [
            "GIT_DIR",
            "GIT_EXEC_PATH",
            "GIT_TRACE_CURL",
            "GIT_CONFIG_COUNT",
        ] {
            assert!(removed(&cmd, key), "inherited {key} must be removed");
        }
        assert_eq!(
            final_env(&cmd, "GIT_TRACE2"),
            Some(std::ffi::OsStr::new("0")),
            "Trace2 targets are explicitly disabled, as on every runner command"
        );
        assert_eq!(
            env(&cmd, "GIT_NO_LAZY_FETCH"),
            Some(std::ffi::OsStr::new("1")),
            "the local mode's transport bans apply"
        );
        assert!(
            cmd.get_args()
                .any(|arg| arg == std::ffi::OsStr::new("protocol.allow=never"))
        );
        assert!(cmd.get_args().any(|arg| {
            arg == std::ffi::OsStr::new(if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            })
        }));
        // The one setting deliberately not reused: gc.auto=0 would make this explicit
        // `gc --auto` a no-op.
        assert!(
            !cmd.get_args()
                .any(|arg| arg == std::ffi::OsStr::new("gc.auto=0")),
            "the maintenance gc must be allowed to collect"
        );
        let args: Vec<String> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        for expected in ["gc", "--auto", "--quiet"] {
            assert!(
                args.iter().any(|arg| arg == expected),
                "{expected} in {args:?}"
            );
        }
        assert!(
            !args.iter().any(|arg| arg.contains("prune")),
            "never an immediate prune: {args:?}"
        );
    }

    #[test]
    fn req_off_1_the_runner_pins_the_validated_worktree() {
        let git = Git::local(Path::new("git"), Path::new("/repo"))
            .env("GIT_WORK_TREE", "../inherited")
            .work_tree(Path::new("/repo"));
        let cmd = git.command(&["status"], RunMode::Local);
        assert_eq!(
            env(&cmd, "GIT_WORK_TREE"),
            Some(std::ffi::OsStr::new("/repo"))
        );
    }

    #[test]
    fn req_off_1_configured_programs_are_disabled_on_every_command() {
        let git = Git::local(Path::new("git"), Path::new("."));
        let cmd = git.command(&["status"], RunMode::Local);
        for setting in [
            "core.fsmonitor=false",
            "commit.gpgSign=false",
            "push.gpgSign=false",
            "log.showSignature=false",
            "merge.verifySignatures=false",
            "maintenance.auto=false",
            "gc.auto=0",
            "submodule.recurse=false",
            "fetch.recurseSubmodules=false",
            "push.recurseSubmodules=false",
        ] {
            assert!(
                cmd.get_args()
                    .any(|arg| arg == std::ffi::OsStr::new(setting))
            );
        }
        assert!(cmd.get_args().any(|arg| {
            arg == std::ffi::OsStr::new(if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            })
        }));
        assert_eq!(env(&cmd, "GIT_EDITOR"), Some(std::ffi::OsStr::new("true")));
        assert_eq!(
            env(&cmd, "GIT_SEQUENCE_EDITOR"),
            Some(std::ffi::OsStr::new("true"))
        );
        assert_eq!(env(&cmd, "GIT_PAGER"), Some(std::ffi::OsStr::new("")));
    }

    #[test]
    fn req_off_1_remote_methods_reject_every_other_subcommand() {
        for error in [
            Git::remote(Path::new("git"), Path::new("."))
                .fetch(&["merge", "origin"])
                .err()
                .expect("fetch method must reject merge"),
            Git::remote(Path::new("git"), Path::new("."))
                .push(&["clone", "origin"])
                .err()
                .expect("push method must reject clone"),
        ] {
            assert!(
                matches!(error, VcsError::Git(ref message) if message.contains("only explicit fetch and push")),
                "unexpected error: {error:?}"
            );
        }
    }

    #[test]
    fn req_off_1_diff_signing_and_submodule_flags_are_added_per_command() {
        let git = Git::local(Path::new("git"), Path::new("."));
        for command in ["diff", "diff-tree", "log", "show"] {
            let cmd = git.command(&[command], RunMode::Local);
            assert!(has_arg(&cmd, "--no-ext-diff"), "{command}");
            assert!(has_arg(&cmd, "--no-textconv"), "{command}");
        }
        for command in ["commit", "merge", "rebase"] {
            let cmd = git.command(&[command], RunMode::Local);
            assert!(has_arg(&cmd, "--no-gpg-sign"), "{command}");
        }
        for command in ["fetch", "push", "clone", "checkout", "reset"] {
            let cmd = git.command(&[command], RunMode::Local);
            assert!(has_arg(&cmd, "--no-recurse-submodules"), "{command}");
        }
    }

    #[test]
    fn req_off_1_local_clone_allows_only_the_file_transport() {
        let cmd = Git::local(Path::new("git"), Path::new("."))
            .command(&["clone", "source", "dest"], RunMode::LocalClone);
        assert_eq!(
            env(&cmd, "GIT_ALLOW_PROTOCOL"),
            Some(std::ffi::OsStr::new("file"))
        );
        assert_eq!(
            env(&cmd, "GIT_NO_LAZY_FETCH"),
            Some(std::ffi::OsStr::new("1"))
        );
        assert!(
            cmd.get_args()
                .any(|arg| arg == std::ffi::OsStr::new("protocol.file.allow=always"))
        );
    }

    #[test]
    fn a_host_that_cannot_be_reached_or_a_timed_out_connection_is_retried() {
        assert!(is_transient_network_failure(
            "fatal: unable to access 'https://example.invalid/r.git/': Could not resolve host: example.invalid"
        ));
        assert!(is_transient_network_failure(
            "ssh: connect to host example.invalid port 22: Connection timed out"
        ));
        assert!(is_transient_network_failure(
            "fatal: the remote end hung up unexpectedly"
        ));
    }

    #[test]
    fn an_authentication_failure_or_a_rejected_push_is_not_retried() {
        assert!(!is_transient_network_failure(
            "remote: Permission denied (publickey)."
        ));
        assert!(!is_transient_network_failure(
            "fatal: Authentication failed for https://x/r.git/"
        ));
        assert!(!is_transient_network_failure(
            " ! [rejected]        main -> main (non-fast-forward)"
        ));
        assert!(!is_transient_network_failure(
            "fatal: 'origin' does not appear to be a git repository"
        ));
    }

    #[test]
    fn the_hint_names_what_to_install() {
        assert!(missing_hint().contains("Install git"));
    }

    #[test]
    fn failures_carry_gits_words() {
        let out = Out {
            ok: false,
            code: Some(128),
            stdout: vec![],
            stderr: "fatal: nope".to_string(),
        };
        assert_eq!(failure(&out, "x"), VcsError::Git("fatal: nope".to_string()));
    }

    #[test]
    fn req_off_1_malformed_url_diagnostics_are_redacted_without_panicking() {
        for input in ["https://", "https://x", "https://ab", "fatal: https://"] {
            let redacted = redact_git_diagnostics(input);
            assert!(
                redacted.contains("https://"),
                "{input:?} became {redacted:?}"
            );
        }
        assert_eq!(
            redact_git_diagnostics("https://user:pass@x?token=secret"),
            "https://redacted@x?token=redacted"
        );
    }

    #[test]
    fn req_off_1_remote_url_secrets_are_redacted_from_diagnostics() {
        let input = "fatal: unable to access 'https://user:pass@example.invalid/repo.git?access_token=abc&sig=def': failed\n\
                     ssh://git@example.invalid/repo.git?mode=private";
        let redacted = redact_git_diagnostics(input);
        for secret in ["user", "pass", "abc", "def", "private", "git@"] {
            assert!(!redacted.contains(secret), "secret survived: {redacted}");
        }
        assert!(redacted.contains("redacted@example.invalid"));
        assert!(redacted.contains("access_token=redacted"));
        assert!(redacted.contains("sig=redacted"));
        assert!(redacted.contains("mode=redacted"));
    }

    fn final_env<'a>(cmd: &'a Command, key: &str) -> Option<&'a std::ffi::OsStr> {
        cmd.get_envs()
            .filter(|(name, _)| *name == std::ffi::OsStr::new(key))
            .last()
            .and_then(|(_, value)| value)
    }

    #[test]
    fn req_off_1_d186_trace2_targets_are_zeroed_after_caller_environment_attempts() {
        let targets = ["GIT_TRACE2", "GIT_TRACE2_EVENT", "GIT_TRACE2_PERF"];
        let selectors = [
            "GIT_TRACE2_REDACT",
            "GIT_TRACE2_PARENT_SID",
            "GIT_TRACE2_PARENT_NAME",
            "GIT_TRACE2_CONFIG_PARAMS",
            "GIT_TRACE2_ENV_VARS",
            "GIT_TRACE2_DST_DEBUG",
            "GIT_TRACE2_BRIEF",
            "GIT_TRACE2_EVENT_BRIEF",
            "GIT_TRACE2_EVENT_NESTING",
            "GIT_TRACE2_PERF_BRIEF",
            "GIT_TRACE2_MAX_FILES",
        ];
        let mut git = Git::local(Path::new("git"), Path::new("."));
        for key in targets.into_iter().chain(selectors) {
            git = git.env(key, "/unsafe/trace-target");
        }
        let cmd = git.command(&["status"], RunMode::Local);
        for key in targets {
            assert_eq!(
                final_env(&cmd, key),
                Some(std::ffi::OsStr::new("0")),
                "{key} must suppress system/global Trace2 targets"
            );
        }
        for key in selectors {
            assert!(removed(&cmd, key), "caller {key} must be removed");
        }
    }

    #[test]
    fn req_off_1_d186_duplicate_configuration_environment_keys_use_the_last_value() {
        for key in [
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_SYSTEM",
            "HOME",
            "XDG_CONFIG_HOME",
            "GIT_INDEX_FILE",
        ] {
            let name = OsString::from(key);
            let safe = OsString::from("safe-local-path");
            let unsafe_value = OsString::from("//server/share/config");
            let safe_last = [
                (name.clone(), unsafe_value.clone()),
                (name.clone(), safe.clone()),
            ];
            assert!(
                validate_config_environment(&safe_last, Path::new(".")).is_ok(),
                "the safe last {key} value must win"
            );
            let mut git = Git::local(Path::new("git"), Path::new("."));
            for (name, value) in &safe_last {
                git = git.env(name.to_str().expect("ASCII environment key"), value.clone());
            }
            let cmd = git.command(&["status"], RunMode::Local);
            assert_eq!(
                final_env(&cmd, key),
                Some(safe_last[1].1.as_os_str()),
                "the spawned command must use the safe last {key} value"
            );
            let unsafe_last = [(name.clone(), safe), (name.clone(), unsafe_value)];
            assert!(
                matches!(
                    validate_config_environment(&unsafe_last, Path::new(".")),
                    Err(VcsError::OfflinePolicyRefusal(_))
                ),
                "the unsafe last {key} value must be refused"
            );
        }
    }

    #[test]
    fn req_off_1_d186_authentication_configuration_environment_is_preserved() {
        let cmd = Git::local(Path::new("git"), Path::new("."))
            .env("GIT_CONFIG_GLOBAL", "/safe/global.gitconfig")
            .env("GIT_CONFIG_SYSTEM", "/safe/system.gitconfig")
            .command(&["status"], RunMode::Local);
        assert_eq!(
            final_env(&cmd, "GIT_CONFIG_GLOBAL"),
            Some(std::ffi::OsStr::new("/safe/global.gitconfig"))
        );
        assert_eq!(
            final_env(&cmd, "GIT_CONFIG_SYSTEM"),
            Some(std::ffi::OsStr::new("/safe/system.gitconfig"))
        );
    }
}
