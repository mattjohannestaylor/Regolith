//! REQ-OFF-1 / D184 / D185: normal Regolith operation never contacts a network.
//!
//! These tests build real local repositories with the real `git` binary. Configured programs write a
//! marker if Git runs them; a local `ext::` helper stands in for a promisor or submodule remote. No
//! test uses a network URL. Explicit fetch/push is exercised against a bare repository on disk.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use regolith_markdown_testkit::tempdir::{TempDir, scratch_root};
use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_vcs::{
    CommitId, FileState, HistoryKind, SnapshotRequest, SnapshotTrigger, SyncOptions, SyncStrategy,
    Vcs, VcsError, VcsOptions, clone_repo, detect, init,
};

fn empty_config() -> PathBuf {
    let base = scratch_root();
    let _ = std::fs::create_dir_all(&base);
    let path = base.join("regolith-offline-empty-gitconfig");
    let _ = std::fs::write(&path, b"");
    path
}

const CHILD_ENV: &str = "REGOLITH_OFFLINE_TEST_CHILD";

/// Run one test of this binary with a controlled Git environment. Changing process-wide environment
/// variables in the parallel test process would make unrelated fixtures race.
fn run_child(test: &str, vars: &[(&str, &str)]) -> Output {
    run_child_without(test, vars, &[])
}

fn run_child_without(test: &str, vars: &[(&str, &str)], removed: &[&str]) -> Output {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_ENV, "1")
        .envs(vars.iter().copied());
    for key in removed {
        command.env_remove(key);
    }
    command.output().expect("run the isolated test")
}

#[cfg(unix)]
fn run_child_at(test: &str, vars: &[(&str, &str)], cwd: &Path) -> Output {
    Command::new(std::env::current_exe().expect("test binary"))
        .current_dir(cwd)
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_ENV, "1")
        .envs(vars.iter().copied())
        .output()
        .expect("run the isolated test")
}

#[cfg(unix)]
fn real_git_path() -> PathBuf {
    let output = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("find git");
    assert!(output.status.success(), "git must be on PATH");
    PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn child_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).expect("child fixture path"))
}

fn assert_child(output: Output) {
    assert!(
        output.status.success(),
        "isolated test failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Raw Git is only for arranging and observing fixtures. It must not run the programs under test.
fn git_raw(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", empty_config())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .arg("-c")
        .arg(format!(
            "core.hooksPath={}",
            if cfg!(windows) { "NUL" } else { "/dev/null" }
        ))
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .output()
        .expect("the git binary must be installed to run these tests")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_raw(dir, args);
    assert!(
        out.status.success(),
        "git {args:?} failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn configure(dir: &Path) {
    git(dir, &["config", "user.name", "Offline Test"]);
    git(dir, &["config", "user.email", "offline@example.com"]);
}

fn repo_with(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new("offline-vcs").expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    configure(dir.path());
    for (path, content) in files {
        dir.write(path, content.as_bytes()).expect("write");
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);
    dir
}

fn cache_dir() -> PathBuf {
    let dir = scratch_root().join(format!("vcs-test-cache-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn options() -> VcsOptions {
    VcsOptions {
        device: "offline-test".to_string(),
        git_binary: None,
        cache_dir: cache_dir(),
    }
}

fn open(dir: &Path) -> Box<dyn Vcs> {
    detect(dir, &options())
        .expect("detect")
        .expect("a repository")
}

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a valid vault path")
}

fn request(changed: Option<&[&str]>) -> SnapshotRequest {
    SnapshotRequest {
        trigger: SnapshotTrigger::Idle,
        changed_paths: changed.map(|paths| paths.iter().map(|p| vp(p)).collect()),
        time: None,
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("make the fixture program executable");
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// A real configured program that leaves evidence if Git executes it.
fn marker_program(marker: &Path) -> (PathBuf, TempDir) {
    let dir = TempDir::new("offline-marker").expect("temp dir");
    let script = dir.path().join("marker.sh");
    let text = format!(
        "#!/bin/sh\nprintf ran > {}\n",
        shell_quote(&marker.to_string_lossy().replace('\\', "/"))
    );
    dir.write("marker.sh", text.as_bytes())
        .expect("write marker");
    make_executable(&script);
    (script, dir)
}

fn install_hooks(hooks: &Path, names: &[&str], marker: &Path) {
    std::fs::create_dir_all(hooks).expect("hooks dir");
    let (source, _source_dir) = marker_program(marker);
    let text = std::fs::read(&source).expect("marker program");
    for name in names {
        let path = hooks.join(name);
        // Publish by rename: Git may be executing a previous hook from this
        // directory, and writing the path in place makes the next `exec` fail
        // with ETXTBSY if this test binary forked while it was open.
        let tmp = path.with_extension("etxtbsy");
        std::fs::write(&tmp, &text).expect("write hook");
        std::fs::rename(&tmp, &path).expect("install hook");
        make_executable(&path);
    }
}

fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        format!("file:///{text}")
    } else {
        format!("file://{text}")
    }
}

fn expect_refusal<T>(result: Result<T, VcsError>, operation: &str) -> VcsError {
    match result {
        Err(error) => error,
        Ok(_) => panic!("{operation} must refuse"),
    }
}

fn refusal(error: VcsError, setting: &str) -> String {
    match error {
        VcsError::OfflinePolicyRefusal(message) => {
            assert!(
                message
                    .to_ascii_lowercase()
                    .contains(&setting.to_ascii_lowercase()),
                "the refusal names {setting}: {message}"
            );
            message
        }
        other => panic!("expected OfflinePolicyRefusal for {setting}, got {other:?}"),
    }
}

/// State a user can observe, read without invoking status or content filters.
#[derive(Debug, PartialEq, Eq)]
struct VisibleState {
    head: String,
    index: Option<Vec<u8>>,
    refs: String,
    note: Option<Vec<u8>>,
    config: Vec<u8>,
}

fn visible_state(dir: &Path) -> VisibleState {
    VisibleState {
        head: git(dir, &["rev-parse", "HEAD"]),
        index: std::fs::read(dir.join(".git/index")).ok(),
        refs: git(dir, &["for-each-ref"]),
        note: std::fs::read(dir.join("n.md")).ok(),
        config: std::fs::read(dir.join(".git/config")).expect("config"),
    }
}

#[test]
fn req_off_1_custom_filter_commands_are_refused_before_they_run() {
    for included in [false, true] {
        for command in ["clean", "smudge", "process"] {
            let dir = repo_with(&[("n.md", "base\n")]);
            let marker = dir.path().join("filter-ran");
            let (program, _program_dir) = marker_program(&marker);
            let setting = format!("filter.marker.{command}");
            let include =
                included.then(|| TempDir::new("offline-filter-config").expect("temp dir"));
            if let Some(include) = &include {
                include
                    .write(
                        "filters.gitconfig",
                        format!(
                            "[filter \"marker\"]\n\t{command} = {}\n\trequired = true\n",
                            program.display()
                        )
                        .as_bytes(),
                    )
                    .expect("include config");
                git(
                    dir.path(),
                    &[
                        "config",
                        "include.path",
                        include
                            .path()
                            .join("filters.gitconfig")
                            .to_str()
                            .expect("utf-8"),
                    ],
                );
            } else {
                git(
                    dir.path(),
                    &["config", &setting, program.to_str().expect("utf-8")],
                );
                git(dir.path(), &["config", "filter.marker.required", "true"]);
            }
            dir.write("n.md", b"edited\n").expect("edit note");
            dir.write(".gitattributes", b"*.md filter=marker\n")
                .expect("attributes");
            let before = visible_state(dir.path());
            let detected = detect(dir.path(), &options());
            let error = expect_refusal(detected, "a custom filter or its include");
            // D186: includes are refused before Git follows them, so an included filter is reported as
            // the include itself rather than read through a potentially network-backed config path.
            let message = refusal(error, if included { "include.path" } else { &setting });
            assert!(
                !message.contains(program.to_string_lossy().as_ref()),
                "a configured command value is not leaked: {message}"
            );
            assert!(!marker.exists(), "Git ran the {command} filter");
            assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
        }
    }
}

#[test]
fn req_off_1_unused_global_filter_is_allowed_and_lfs_attributes_refuse_it() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let marker = child_path("REGOLITH_TEST_MARKER");
        let mut v = open(&source);
        let snapshot = v
            .snapshot(&request(None))
            .expect("a global filter that no attribute selects is never run");
        assert!(snapshot.created, "the snapshot is written");
        assert!(
            !marker.exists(),
            "an unused global filter command must not be run"
        );
        std::fs::write(source.join(".gitattributes"), b"*.md filter=lfs\n")
            .expect("select the LFS filter");
        refusal(
            expect_refusal(
                detect(&source, &options()),
                "repository whose attributes select the global LFS filter",
            ),
            "filter.lfs.clean",
        );
        assert!(!marker.exists(), "the refused filter never runs");
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let marker = source.path().join("global-filter-ran");
    let (program, _program_dir) = marker_program(&marker);
    let global = TempDir::new("offline-lfs-filter").expect("temp dir");
    let config = global.path().join("gitconfig");
    let program = program.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &config,
        format!(
            "[filter \"lfs\"]\n\tclean = {program}\n\tsmudge = {program}\n\tprocess = {program}\n\trequired = true\n"
        )
        .as_bytes(),
    )
    .expect("global filter config");
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
    let config_path = config.to_str().expect("UTF-8 config").to_owned();
    assert_child(run_child(
        "req_off_1_unused_global_filter_is_allowed_and_lfs_attributes_refuse_it",
        &[
            ("GIT_CONFIG_GLOBAL", &config_path),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_MARKER", &marker_path),
        ],
    ));
}

#[test]
fn req_off_1_custom_merge_drivers_are_refused_before_they_run() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let marker = dir.path().join("merge-driver-ran");
    let (program, _program_dir) = marker_program(&marker);
    git(
        dir.path(),
        &[
            "config",
            "merge.marker.driver",
            program.to_str().expect("utf-8"),
        ],
    );
    dir.write(".gitattributes", b"*.md merge=marker\n")
        .expect("attributes");
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(detect(dir.path(), &options()), "detect"),
        "merge.marker.driver",
    );
    assert!(!marker.exists(), "Git ran the custom merge driver");
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_merge_option_configuration_is_refused_before_it_can_change_the_command() {
    for (key, value, setting) in [
        (
            "branch.main.mergeOptions",
            "-F /readable/secret --strategy=program-that-must-not-run",
            "branch.main.mergeoptions",
        ),
        ("pull.twohead", "program-that-must-not-run", "pull.twohead"),
    ] {
        let dir = repo_with(&[("n.md", "base\n")]);
        git(dir.path(), &["config", key, value]);
        let before = visible_state(dir.path());
        let message = refusal(
            expect_refusal(detect(dir.path(), &options()), "detect"),
            setting,
        );
        assert!(
            !message.contains(value),
            "the refusal names the setting, not its command value: {message}"
        );
        assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
    }
}

#[test]
fn req_off_1_path_valued_git_configuration_is_refused_before_filesystem_access() {
    for (key, value, setting) in [
        ("core.worktree", "../outside", "core.worktree"),
        (
            "core.attributesFile",
            "../outside.attributes",
            "core.attributesfile",
        ),
        (
            "core.excludesFile",
            "../outside.ignore",
            "core.excludesfile",
        ),
        ("include.path", "../outside.gitconfig", "include.path"),
        (
            "init.templateDir",
            "../outside-template",
            "init.templatedir",
        ),
        (
            "includeIf.gitdir:*.path",
            "../outside.gitconfig",
            "includeif.gitdir:*.path",
        ),
    ] {
        let dir = repo_with(&[("n.md", "base\n")]);
        let before = visible_state(dir.path());
        let head_file = std::fs::read(dir.path().join(".git/HEAD")).expect("HEAD file");
        let branch_ref =
            std::fs::read(dir.path().join(".git/refs/heads/main")).expect("branch ref");
        git(dir.path(), &["config", key, value]);
        refusal(
            expect_refusal(detect(dir.path(), &options()), "detect"),
            setting,
        );
        // Ordinary Git observation would follow the fixture's hostile core.worktree. Compare the raw
        // repository bytes instead: Regolith's refusal must leave HEAD, refs, index and note untouched.
        assert_eq!(
            std::fs::read(dir.path().join(".git/HEAD")).expect("HEAD unchanged"),
            head_file
        );
        assert_eq!(
            std::fs::read(dir.path().join(".git/refs/heads/main")).expect("branch ref unchanged"),
            branch_ref
        );
        assert_eq!(
            std::fs::read(dir.path().join(".git/index")).ok(),
            before.index
        );
        assert_eq!(std::fs::read(dir.path().join("n.md")).ok(), before.note);
        assert!(
            !dir.path()
                .parent()
                .expect("parent")
                .join("outside")
                .exists(),
            "the configured path was not opened"
        );
    }
}

#[test]
fn req_off_1_a_valueless_promisor_boolean_is_treated_as_true() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut config = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.path().join(".git/config"))
        .expect("open config");
    use std::io::Write;
    config
        .write_all(b"\n[remote \"origin\"]\n\tpromisor\n")
        .expect("write valueless promisor");
    drop(config);
    assert_eq!(
        git(
            dir.path(),
            &["config", "--type=bool", "--get", "remote.origin.promisor"]
        ),
        "true",
        "the fixture uses Git's valueless-true spelling"
    );
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(detect(dir.path(), &options()), "detect"),
        "promisor",
    );
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_promisor_repositories_fail_closed_without_lazy_fetch() {
    let origin = repo_with(&[("n.md", "a note whose blob will be missing\n")]);
    let bare = TempDir::new("offline-bare").expect("temp dir");
    git(
        bare.path(),
        &[
            "clone",
            "-q",
            "--bare",
            origin.path().to_str().expect("utf-8"),
            ".",
        ],
    );
    git(bare.path(), &["config", "uploadpack.allowFilter", "true"]);
    let partial = TempDir::new("offline-partial").expect("temp dir");
    git(
        partial.path(),
        &[
            "clone",
            "-q",
            "--no-checkout",
            "--filter=blob:none",
            &file_url(bare.path()),
            ".",
        ],
    );
    let missing = git_raw(partial.path(), &["cat-file", "-e", "HEAD:n.md"]);
    assert!(
        !missing.status.success(),
        "the fixture really is missing its note blob: {}",
        String::from_utf8_lossy(&missing.stderr)
    );
    let marker = partial.path().join("lazy-fetch-ran");
    let (program, _program_dir) = marker_program(&marker);
    git(
        partial.path(),
        &["config", "remote.origin.promisor", "true"],
    );
    git(
        partial.path(),
        &["config", "extensions.partialClone", "origin"],
    );
    git(partial.path(), &["config", "protocol.ext.allow", "always"]);
    git(
        partial.path(),
        &[
            "config",
            "remote.origin.url",
            &format!("ext::{}", program.to_string_lossy().replace('\\', "/")),
        ],
    );
    let before = visible_state(partial.path());
    refusal(
        expect_refusal(detect(partial.path(), &options()), "detect"),
        "partialclone",
    );
    assert!(
        !marker.exists(),
        "a local command lazily fetched a missing object"
    );
    assert_eq!(
        visible_state(partial.path()),
        before,
        "refusal changes nothing"
    );
}

#[test]
fn req_off_1_a_promisor_pack_marker_also_fails_closed() {
    let dir = repo_with(&[("n.md", "base\n")]);
    std::fs::create_dir_all(dir.path().join(".git/objects/pack")).expect("pack dir");
    dir.write(".git/objects/pack/offline.promisor", b"")
        .expect("promisor marker");
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(detect(dir.path(), &options()), "detect"),
        "promisor",
    );
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_reference_and_index_hooks_never_run_for_snapshots() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let marker = dir.path().join("snapshot-hook-ran");
    let hooks = dir.path().join("hooks");
    install_hooks(
        &hooks,
        &["reference-transaction", "post-index-change"],
        &marker,
    );
    git(
        dir.path(),
        &["config", "core.hooksPath", hooks.to_str().expect("utf-8")],
    );
    let mut v = open(dir.path());
    v.snapshot(&request(None)).expect("full snapshot");
    dir.write("n.md", b"edited\n").expect("edit note");
    v.snapshot(&request(Some(&["n.md"])))
        .expect("incremental snapshot");
    v.checkpoint(Some("checkpoint"), None).expect("checkpoint");
    assert!(
        !marker.exists(),
        "a snapshot or checkpoint ran a repository hook"
    );
    assert_eq!(v.snapshots().expect("snapshots").len(), 2);
}

#[test]
fn req_off_1_commit_and_merge_hooks_never_run() {
    let base = repo_with(&[("n.md", "base\n")]);
    let ours = TempDir::new("offline-ours").expect("temp dir");
    let theirs = TempDir::new("offline-theirs").expect("temp dir");
    git(
        ours.path(),
        &["clone", "-q", base.path().to_str().expect("utf-8"), "."],
    );
    git(
        theirs.path(),
        &["clone", "-q", base.path().to_str().expect("utf-8"), "."],
    );
    configure(ours.path());
    configure(theirs.path());
    theirs.write("n.md", b"theirs\n").expect("edit");
    git(theirs.path(), &["add", "n.md"]);
    git(theirs.path(), &["commit", "-q", "-m", "theirs"]);
    ours.write("n.md", b"ours\n").expect("edit");
    git(ours.path(), &["add", "n.md"]);
    git(ours.path(), &["commit", "-q", "-m", "ours"]);
    git(
        ours.path(),
        &[
            "remote",
            "add",
            "other",
            theirs.path().to_str().expect("utf-8"),
        ],
    );
    git(ours.path(), &["fetch", "-q", "other"]);
    let merge = git_raw(ours.path(), &["merge", "--no-edit", "other/main"]);
    assert!(
        !merge.status.success(),
        "the fixture has a merge conflict: {}\n{}",
        String::from_utf8_lossy(&merge.stdout),
        String::from_utf8_lossy(&merge.stderr)
    );
    let marker = ours.path().join("commit-hook-ran");
    let hooks = ours.path().join("hooks");
    install_hooks(
        &hooks,
        &[
            "pre-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "pre-merge-commit",
            "post-merge",
            "pre-rebase",
            "post-checkout",
        ],
        &marker,
    );
    git(
        ours.path(),
        &["config", "core.hooksPath", hooks.to_str().expect("utf-8")],
    );
    let mut v = open(ours.path());
    v.resolve_conflict(&vp("n.md"), b"resolved\n")
        .expect("resolve");
    v.complete_merge(Some("resolve the conflict"), false)
        .expect("complete merge");
    assert!(!marker.exists(), "merge completion ran a repository hook");
    assert_eq!(
        std::fs::read(ours.path().join("n.md")).expect("note"),
        b"resolved\n"
    );
}

#[test]
fn req_off_1_fsmonitor_is_disabled_for_status_and_snapshots() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let marker = dir.path().join("fsmonitor-ran");
    let (program, _program_dir) = marker_program(&marker);
    git(
        dir.path(),
        &["config", "core.fsmonitor", program.to_str().expect("utf-8")],
    );
    dir.write("n.md", b"edited\n").expect("edit note");
    let v = open(dir.path());
    let status = v.status().expect("status");
    assert!(
        status
            .iter()
            .any(|s| s.path == vp("n.md") && s.state == FileState::Modified)
    );
    let mut v = v;
    v.snapshot(&request(None)).expect("snapshot");
    assert!(!marker.exists(), "Git ran core.fsmonitor");
}

#[test]
fn req_off_1_external_diff_textconv_editors_and_signing_are_disabled() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let marker = dir.path().join("configured-program-ran");
    let (program_path, _program_dir) = marker_program(&marker);
    let program = program_path.to_string_lossy().into_owned();
    for (key, value) in [
        ("diff.external", program.as_str()),
        ("diff.marker.command", program.as_str()),
        ("diff.marker.textconv", program.as_str()),
        ("commit.gpgSign", "true"),
        ("push.gpgSign", "true"),
        ("log.showSignature", "true"),
        ("merge.verifySignatures", "true"),
        ("gpg.program", program.as_str()),
        ("core.editor", program.as_str()),
        ("sequence.editor", program.as_str()),
        ("core.pager", program.as_str()),
    ] {
        git(dir.path(), &["config", key, value]);
    }
    let mut v = open(dir.path());
    let head = v.info().head.clone().expect("HEAD");
    v.status().expect("status");
    v.snapshot(&request(None)).expect("snapshot");
    let history = v.note_history(&vp("n.md")).expect("history");
    assert!(history.iter().any(|h| h.kind == HistoryKind::Version));
    assert_eq!(
        v.file_at(&head, &vp("n.md")).expect("file").as_deref(),
        Some(&b"base\n"[..])
    );
    assert!(
        !marker.exists(),
        "Git ran a configured diff, editor, pager or signing program"
    );
}

#[test]
fn req_off_1_explicit_fetch_and_push_work_without_hooks_or_submodule_recursion() {
    let bare = TempDir::new("offline-remote").expect("temp dir");
    git(bare.path(), &["init", "-q", "--bare"]);
    let seed = repo_with(&[("n.md", "base\n")]);
    git(
        seed.path(),
        &[
            "remote",
            "add",
            "origin",
            bare.path().to_str().expect("utf-8"),
        ],
    );
    git(seed.path(), &["push", "-q", "-u", "origin", "main"]);
    let work = TempDir::new("offline-work").expect("temp dir");
    git(
        work.path(),
        &["clone", "-q", bare.path().to_str().expect("utf-8"), "."],
    );
    configure(work.path());
    let sub = repo_with(&[("sub.md", "submodule\n")]);
    let sub_head = git(sub.path(), &["rev-parse", "HEAD"]);
    git(
        work.path(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sub_head},modules/example"),
        ],
    );
    let marker = work.path().join("remote-hook-ran");
    let (program, _program_dir) = marker_program(&marker);
    work.write(
        ".gitmodules",
        format!(
            "[submodule \"example\"]\n\tpath = modules/example\n\turl = ext::{}\n",
            program.display()
        )
        .as_bytes(),
    )
    .expect("gitmodules");
    git(work.path(), &["add", ".gitmodules"]);
    git(work.path(), &["commit", "-q", "-m", "add a submodule"]);
    let hooks = work.path().join("hooks");
    install_hooks(&hooks, &["pre-push"], &marker);
    git(
        work.path(),
        &["config", "core.hooksPath", hooks.to_str().expect("utf-8")],
    );
    git(work.path(), &["config", "push.gpgSign", "true"]);
    git(
        work.path(),
        &["config", "gpg.program", program.to_str().expect("utf-8")],
    );
    for (key, value) in [
        ("fetch.recurseSubmodules", "true"),
        ("push.recurseSubmodules", "on-demand"),
        ("submodule.recurse", "true"),
    ] {
        git(work.path(), &["config", key, value]);
    }
    let mut v = open(work.path());
    let report = v
        .sync(&SyncOptions {
            remote: "origin".to_string(),
            strategy: SyncStrategy::FastForwardOnly,
            push: true,
        })
        .expect("explicit sync");
    assert!(
        report.fetched && report.pushed,
        "explicit fetch and push still run"
    );
    v.push_snapshots("origin").expect("explicit snapshot push");
    let local = git(work.path(), &["rev-parse", "HEAD"]);
    assert_eq!(git(bare.path(), &["rev-parse", "refs/heads/main"]), local);
    assert_eq!(
        git(
            bare.path(),
            &["rev-parse", "refs/regolith/autosave/offline-test"]
        ),
        git(
            work.path(),
            &["rev-parse", "refs/regolith/autosave/offline-test"]
        )
    );
    assert!(
        !marker.exists(),
        "a hook or recursive submodule transport ran"
    );
}

#[test]
fn req_off_1_remote_url_credentials_are_redacted_from_errors_and_logs() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let remote = "file://credential-user:topsecret@/nonexistent/regolith-redaction.git?access_token=querysecret";
    let message = match v.sync(&SyncOptions {
        remote: remote.to_string(),
        strategy: SyncStrategy::FastForwardOnly,
        push: false,
    }) {
        Err(VcsError::Git(message)) => message,
        other => panic!("the missing local URL must fail without a network: {other:?}"),
    };
    let log = v.git_log().join("\n");
    for secret in ["credential-user", "topsecret", "querysecret", remote] {
        assert!(
            !message.contains(secret) && !log.contains(secret),
            "a remote credential reached the error or log: {secret}"
        );
    }
    assert!(
        message.contains("redacted") && log.contains("redacted"),
        "the diagnostic keeps a visible redaction marker: {message}\n{log}"
    );
}

#[test]
fn req_off_1_remote_names_cannot_inject_git_options() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(
            v.sync(&SyncOptions {
                remote: "--all".to_string(),
                strategy: SyncStrategy::FastForwardOnly,
                push: false,
            }),
            "sync with an option as the remote",
        ),
        "remote",
    );
    refusal(
        expect_refusal(
            v.push_snapshots("--all"),
            "push with an option as the remote",
        ),
        "remote",
    );
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_remote_names_cannot_use_a_helper_transport() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let before = visible_state(dir.path());
    // Any `<helper>::` spelling makes git execute a transport helper program; `ext::` is the
    // documented case and the fence covers the whole spelling class.
    for remote in [
        "ext::cmd-that-must-not-run",
        "custom-helper::cmd-that-must-not-run",
    ] {
        refusal(
            expect_refusal(
                v.sync(&SyncOptions {
                    remote: remote.to_string(),
                    strategy: SyncStrategy::FastForwardOnly,
                    push: false,
                }),
                "sync with a helper-transport remote",
            ),
            "remote",
        );
        refusal(
            expect_refusal(v.push_snapshots(remote), "snapshot push to a helper remote"),
            "remote",
        );
    }
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
    // A plain remote name passes the fence and reaches git (which then reports the missing
    // remote itself, an ordinary Git error rather than the policy refusal).
    match v.push_snapshots("origin") {
        Err(VcsError::OfflinePolicyRefusal(_)) => {
            panic!("a plain remote name must pass the fence")
        }
        Err(_) => {}
        Ok(()) => panic!("pushing to a remote that does not exist must fail in git"),
    }
}

#[test]
fn req_off_1_explicit_snapshot_push_rechecks_the_repository_policy() {
    let dir = repo_with(&[("n.md", "base\n")]);
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    let mut v = open(dir.path());
    git(
        dir.path(),
        &["config", "filter.marker.clean", "program-that-must-not-run"],
    );
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(v.push_snapshots("origin"), "snapshot push"),
        "filter.marker.clean",
    );
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_clone_accepts_only_existing_local_paths() {
    let source = repo_with(&[("n.md", "local\n")]);
    let destination = TempDir::new("offline-local-clone").expect("temp dir");
    let target = destination.path().join("copy");
    let v = clone_repo(source.path().to_str().expect("utf-8"), &target, &options())
        .expect("a local clone remains available");
    assert_eq!(
        std::fs::read(target.join("n.md")).expect("note"),
        b"local\n"
    );
    assert!(v.info().head.is_some());

    let empty_target = destination.path().join("empty-copy");
    std::fs::create_dir(&empty_target).expect("existing empty destination");
    let v = clone_repo(
        source.path().to_str().expect("utf-8"),
        &empty_target,
        &options(),
    )
    .expect("clone into an existing empty directory");
    assert_eq!(
        std::fs::read(empty_target.join("n.md")).expect("note"),
        b"local\n"
    );
    assert!(v.info().head.is_some());

    for url in [
        "https://example.invalid/repo.git",
        "ssh://example.invalid/repo.git",
        "git@example.invalid:repo.git",
        "ext::program-that-must-not-run",
        r"\\server\share\repo.git",
        r"\\?\UNC\server\share\repo.git",
        "//server/share/repo.git",
    ] {
        let dest = TempDir::new("offline-refused-clone").expect("temp dir");
        let target = dest.path().join("copy");
        refusal(
            expect_refusal(clone_repo(url, &target, &options()), "remote clone"),
            "local",
        );
        assert!(!target.exists(), "a refused clone creates no destination");
    }
    for destination in [
        PathBuf::from(r"\\server\share\copy"),
        PathBuf::from(r"\\?\UNC\server\share\copy"),
        PathBuf::from(r"\??\UNC\server\share\copy"),
    ] {
        refusal(
            expect_refusal(
                clone_repo(
                    source.path().to_str().expect("utf-8"),
                    &destination,
                    &options(),
                ),
                "network clone destination",
            ),
            "local",
        );
    }
}

#[test]
fn req_off_1_clone_refuses_global_filters_before_checkout() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let destination = child_path("REGOLITH_TEST_DESTINATION");
        let marker = child_path("REGOLITH_TEST_MARKER");
        let result = clone_repo(
            source.to_str().expect("UTF-8 source"),
            &destination,
            &options(),
        );
        assert!(
            !marker.exists(),
            "clone executed a global smudge/process filter"
        );
        assert!(
            !destination.join("n.md").exists(),
            "refusal precedes checkout"
        );
        refusal(expect_refusal(result, "clone"), "filter.marker.");
        return;
    }

    let source = repo_with(&[("n.md", "local\n")]);
    source
        .write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    git(source.path(), &["add", ".gitattributes"]);
    git(source.path(), &["commit", "-q", "-m", "attributes"]);
    let marker = source.path().join("global-filter-ran");
    let (program, _program_dir) = marker_program(&marker);
    let global = TempDir::new("offline-global-filter").expect("temp dir");
    let config = global.path().join("gitconfig");
    let program = program.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &config,
        format!(
            "[filter \"marker\"]\n\tsmudge = {program}\n\tprocess = {program}\n\trequired = true\n"
        )
        .as_bytes(),
    )
    .expect("global filter config");
    let destination = source.path().join("clone");
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let destination_path = destination.to_str().expect("UTF-8 destination").to_owned();
    let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
    let config_path = config.to_str().expect("UTF-8 config").to_owned();
    assert_child(run_child(
        "req_off_1_clone_refuses_global_filters_before_checkout",
        &[
            ("GIT_CONFIG_GLOBAL", &config_path),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_DESTINATION", &destination_path),
            ("REGOLITH_TEST_MARKER", &marker_path),
        ],
    ));
}

#[cfg(unix)]
#[test]
fn req_off_1_a_failed_clone_into_an_existing_empty_directory_leaves_it_empty() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let target = child_path("REGOLITH_TEST_DESTINATION");
        let wrapper = child_path("REGOLITH_TEST_GIT_WRAPPER");
        let options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: Some(wrapper),
            cache_dir: cache_dir(),
        };
        refusal(
            expect_refusal(
                clone_repo(source.to_str().expect("utf-8"), &target, &options),
                "clone that becomes unsafe after creation",
            ),
            "filter.marker.clean",
        );
        assert!(target.is_dir(), "the pre-existing empty directory remains");
        assert!(
            std::fs::read_dir(&target)
                .expect("destination")
                .next()
                .is_none(),
            "a refused clone leaves no partial repository or checkout"
        );
        assert!(
            std::fs::read_dir(target.parent().expect("parent"))
                .expect("parent entries")
                .filter_map(Result::ok)
                .all(|entry| !entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".regolith-clone-")),
            "staging directories are cleaned up"
        );
        return;
    }

    let source = repo_with(&[
        ("n.md", "local\n"),
        (".gitattributes", "*.md filter=marker\n"),
    ]);
    let destination = TempDir::new("offline-clone-cleanup").expect("temp dir");
    let target = destination.path().join("copy");
    std::fs::create_dir(&target).expect("existing empty destination");
    let real_git = {
        let output = Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .expect("find git");
        assert!(output.status.success(), "git must be on PATH");
        PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let wrapper = destination.path().join("git-wrapper");
    let global = destination.path().join("gitconfig");
    std::fs::write(&global, b"").expect("safe global config");
    let script = format!(
        r#"#!/bin/sh
clone=0
for arg do
  if [ "$arg" = clone ]; then clone=1; fi
done
{} "$@"
status=$?
if [ "$clone" = 1 ] && [ "$status" = 0 ]; then
  cat >> "$GIT_CONFIG_GLOBAL" <<'EOF'

[filter "marker"]
	clean = program-that-must-not-run
EOF
fi
exit "$status"
"#,
        shell_quote(&real_git.to_string_lossy()),
    );
    std::fs::write(&wrapper, script).expect("write wrapper");
    make_executable(&wrapper);
    let source_path = source.path().to_str().expect("utf-8 source").to_owned();
    let target_path = target.to_str().expect("utf-8 target").to_owned();
    let wrapper_path = wrapper.to_str().expect("utf-8 wrapper").to_owned();
    let global_path = global.to_str().expect("utf-8 config").to_owned();
    assert_child(run_child(
        "req_off_1_a_failed_clone_into_an_existing_empty_directory_leaves_it_empty",
        &[
            ("GIT_CONFIG_GLOBAL", &global_path),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_DESTINATION", &target_path),
            ("REGOLITH_TEST_GIT_WRAPPER", &wrapper_path),
        ],
    ));
}

#[test]
fn req_off_1_policy_is_rechecked_before_status_and_content_writes() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let marker = dir.path().join("late-filter-ran");
    let (program, _program_dir) = marker_program(&marker);
    git(
        dir.path(),
        &[
            "config",
            "filter.marker.clean",
            program.to_str().expect("utf-8"),
        ],
    );
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    dir.write("n.md", b"edited\n").expect("edit note");
    let before = visible_state(dir.path());
    refusal(
        expect_refusal(v.status(), "status after adding a filter"),
        "filter.marker.clean",
    );
    refusal(
        expect_refusal(v.snapshot(&request(None)), "snapshot after adding a filter"),
        "filter.marker.clean",
    );
    assert!(
        !marker.exists(),
        "a filter added after opening was executed"
    );
    assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
}

#[test]
fn req_off_1_inherited_git_config_cannot_hide_an_unsafe_repository() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let marker = child_path("REGOLITH_TEST_MARKER");
        match detect(&source, &options()) {
            Err(error) => {
                refusal(error, "filter.marker.clean");
            }
            Ok(Some(vcs)) => {
                let _ = vcs.status();
                assert!(
                    !marker.exists(),
                    "GIT_CONFIG hid the repository filter from the safety check but not from status"
                );
                panic!("detect must refuse the unsafe repository");
            }
            Ok(None) => panic!("the fixture is a repository"),
        }
        assert!(!marker.exists(), "the refused filter never runs");
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let marker = source.path().join("hidden-filter-ran");
    let (program, _program_dir) = marker_program(&marker);
    git(
        source.path(),
        &[
            "config",
            "filter.marker.clean",
            program.to_str().expect("utf-8"),
        ],
    );
    source
        .write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
    let config_path = empty_config().to_str().expect("UTF-8 config").to_owned();
    assert_child(run_child(
        "req_off_1_inherited_git_config_cannot_hide_an_unsafe_repository",
        &[
            ("GIT_CONFIG", &config_path),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_MARKER", &marker_path),
        ],
    ));
}

#[test]
fn req_off_1_init_works_and_remote_commands_are_not_local_defaults() {
    let fresh = TempDir::new("offline-init").expect("temp dir");
    let mut v = init(fresh.path(), &options()).expect("init");
    fresh.write("n.md", b"first\n").expect("note");
    let snapshot = v.snapshot(&request(None)).expect("snapshot");
    assert!(snapshot.created);
    let commit: CommitId = snapshot.commit.expect("snapshot commit");
    assert_eq!(
        v.file_at(&commit, &vp("n.md")).expect("file").as_deref(),
        Some(&b"first\n"[..])
    );
}

#[test]
fn req_off_1_d186_trace2_environment_and_config_targets_cannot_write() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let v = open(&source);
        v.status().expect("status under Trace2 configuration");
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let configs = TempDir::new("offline-trace2-config").expect("config dir");
    let global = configs.path().join("global.gitconfig");
    let system = configs.path().join("system.gitconfig");
    let global_normal = configs.path().join("global.normal");
    let global_event = configs.path().join("global.event");
    let global_perf = configs.path().join("global.perf");
    let system_normal = configs.path().join("system.normal");
    let system_event = configs.path().join("system.event");
    let system_perf = configs.path().join("system.perf");
    let inherited_normal = configs.path().join("inherited.normal");
    let inherited_event = configs.path().join("inherited.event");
    let inherited_perf = configs.path().join("inherited.perf");
    let trace_config = |normal: &Path, event: &Path, perf: &Path| {
        let config_path = |path: &Path| path.to_string_lossy().replace('\\', "/");
        format!(
            "[trace2]\n\tnormalTarget = {}\n\teventTarget = {}\n\tperfTarget = {}\n",
            config_path(normal),
            config_path(event),
            config_path(perf)
        )
    };
    std::fs::write(
        &global,
        format!(
            "{}[credential]\n\thelper = store\n",
            trace_config(&global_normal, &global_event, &global_perf)
        )
        .as_bytes(),
    )
    .expect("global Trace2 and auth config");
    std::fs::write(
        &system,
        trace_config(&system_normal, &system_event, &system_perf).as_bytes(),
    )
    .expect("system Trace2 config");
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let global_path = global.to_str().expect("UTF-8 global config").to_owned();
    let system_path = system.to_str().expect("UTF-8 system config").to_owned();
    let inherited_normal = inherited_normal.to_str().expect("UTF-8 trace").to_owned();
    let inherited_event = inherited_event.to_str().expect("UTF-8 trace").to_owned();
    let inherited_perf = inherited_perf.to_str().expect("UTF-8 trace").to_owned();
    assert_child(run_child_without(
        "req_off_1_d186_trace2_environment_and_config_targets_cannot_write",
        &[
            ("GIT_CONFIG_GLOBAL", &global_path),
            ("GIT_CONFIG_SYSTEM", &system_path),
            ("GIT_TRACE2", &inherited_normal),
            ("GIT_TRACE2_EVENT", &inherited_event),
            ("GIT_TRACE2_PERF", &inherited_perf),
            ("REGOLITH_TEST_SOURCE", &source_path),
        ],
        &["GIT_CONFIG_NOSYSTEM"],
    ));
    for trace in [
        global_normal,
        global_event,
        global_perf,
        system_normal,
        system_event,
        system_perf,
        PathBuf::from(inherited_normal),
        PathBuf::from(inherited_event),
        PathBuf::from(inherited_perf),
    ] {
        assert!(!trace.exists(), "Trace2 wrote {}", trace.display());
    }
    assert!(
        std::fs::read_to_string(&global)
            .expect("global config")
            .contains("helper = store"),
        "the safety fence preserves authentication configuration"
    );
}

#[test]
fn req_off_1_d186_effective_git_configuration_environment_paths_are_local() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let setting = std::env::var("REGOLITH_TEST_SETTING").expect("setting");
        let unsafe_value = std::env::var_os("REGOLITH_TEST_UNSAFE").expect("unsafe path");
        let message = refusal(
            expect_refusal(detect(&source, &options()), "unsafe Git environment path"),
            &setting,
        );
        assert!(
            !message.contains(&*unsafe_value.to_string_lossy()),
            "the configured path is not leaked: {message}"
        );
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let unsafe_value = "//workspace/tmp/d186-unsafe-git-config".to_owned();
    for setting in [
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "HOME",
        "XDG_CONFIG_HOME",
    ] {
        assert_child(run_child(
            "req_off_1_d186_effective_git_configuration_environment_paths_are_local",
            &[
                (setting, &unsafe_value),
                ("REGOLITH_TEST_SOURCE", &source_path),
                ("REGOLITH_TEST_SETTING", setting),
                ("REGOLITH_TEST_UNSAFE", &unsafe_value),
            ],
        ));
    }
}

#[test]
fn req_off_1_d186_default_global_configuration_paths_are_validated() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let setting = std::env::var("REGOLITH_TEST_SETTING").expect("setting");
        refusal(
            expect_refusal(detect(&source, &options()), "default global config path"),
            &setting,
        );
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let home = TempDir::new("offline-safe-home").expect("home dir");
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let home_path = home.path().to_str().expect("UTF-8 home").to_owned();
    let unsafe_value = "//workspace/tmp/d186-unsafe-default-config";
    assert_child(run_child_without(
        "req_off_1_d186_default_global_configuration_paths_are_validated",
        &[
            ("HOME", &home_path),
            ("XDG_CONFIG_HOME", unsafe_value),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_SETTING", "XDG_CONFIG_HOME"),
        ],
        &["GIT_CONFIG_GLOBAL", "GIT_CONFIG_NOSYSTEM"],
    ));
    assert_child(run_child_without(
        "req_off_1_d186_default_global_configuration_paths_are_validated",
        &[
            ("HOME", unsafe_value),
            ("REGOLITH_TEST_SOURCE", &source_path),
            ("REGOLITH_TEST_SETTING", "HOME"),
        ],
        &[
            "GIT_CONFIG_GLOBAL",
            "XDG_CONFIG_HOME",
            "GIT_CONFIG_NOSYSTEM",
        ],
    ));
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_detect_and_init_validate_roots_before_io() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let root = child_path("REGOLITH_TEST_ROOT");
        let wrapper = child_path("REGOLITH_TEST_GIT_WRAPPER");
        let marker = child_path("REGOLITH_TEST_MARKER");
        let operation = std::env::var("REGOLITH_TEST_OPERATION").expect("operation");
        let options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: Some(wrapper),
            cache_dir: cache_dir(),
        };
        let result = if operation == "init" {
            init(&root, &options).map(|_| ())
        } else {
            detect(&root, &options).map(|_| ())
        };
        refusal(
            expect_refusal(result, "unsafe repository root"),
            "repository root",
        );
        assert!(!marker.exists(), "Git ran before the root was validated");
        return;
    }

    let dir = TempDir::new("offline-unsafe-root").expect("root dir");
    let root = dir.path().join("new-vault");
    let unsafe_root = format!("//{}", root.to_string_lossy().trim_start_matches('/'));
    let marker = dir.path().join("git-ran");
    let wrapper = dir.path().join("git-wrapper");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf ran > {}\nexit 97\n",
            shell_quote(&marker.to_string_lossy())
        ),
    )
    .expect("write wrapper");
    make_executable(&wrapper);
    let wrapper_path = wrapper.to_str().expect("UTF-8 wrapper").to_owned();
    let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
    for operation in ["detect", "init"] {
        assert_child(run_child(
            "req_off_1_d186_detect_and_init_validate_roots_before_io",
            &[
                ("REGOLITH_TEST_ROOT", &unsafe_root),
                ("REGOLITH_TEST_GIT_WRAPPER", &wrapper_path),
                ("REGOLITH_TEST_MARKER", &marker_path),
                ("REGOLITH_TEST_OPERATION", operation),
            ],
        ));
        assert!(!root.exists(), "a refused {operation} created the root");
        assert!(!marker.exists(), "a refused {operation} ran Git");
    }
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_gitfile_and_commondir_are_validated_before_git() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let root = child_path("REGOLITH_TEST_ROOT");
        let wrapper = child_path("REGOLITH_TEST_GIT_WRAPPER");
        let marker = child_path("REGOLITH_TEST_MARKER");
        let setting = std::env::var("REGOLITH_TEST_SETTING").expect("setting");
        let options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: Some(wrapper),
            cache_dir: cache_dir(),
        };
        let message = refusal(
            expect_refusal(detect(&root, &options), "unsafe repository link"),
            &setting,
        );
        assert!(
            !message.contains("//workspace/tmp"),
            "the target is not leaked"
        );
        assert!(!marker.exists(), "Git ran before the link was validated");
        return;
    }

    let real_git = real_git_path();
    for case in ["unsafe-gitfile", "malformed-gitfile", "commondir"] {
        let setting = if case == "commondir" {
            "commondir"
        } else {
            "gitfile"
        };
        let dir = TempDir::new("offline-repository-link").expect("repository dir");
        let repo = (setting == "commondir").then(|| repo_with(&[("n.md", "base\n")]));
        let root = repo
            .as_ref()
            .map(|repo| repo.path().to_path_buf())
            .unwrap_or_else(|| dir.path().to_path_buf());
        if setting == "commondir" {
            std::fs::write(
                root.join(".git/commondir"),
                b"//workspace/tmp/d186-unsafe-common-dir\n",
            )
            .expect("unsafe commondir");
        } else {
            let text = if case == "malformed-gitfile" {
                b"not a gitfile\n".to_vec()
            } else {
                b"gitdir: //workspace/tmp/d186-unsafe-git-dir\n".to_vec()
            };
            std::fs::write(root.join(".git"), text).expect("unsafe gitfile");
        }
        let marker = dir.path().join("git-ran");
        let wrapper = dir.path().join("git-wrapper");
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nprintf ran > {}\nexec {} \"$@\"\n",
                shell_quote(&marker.to_string_lossy()),
                shell_quote(&real_git.to_string_lossy())
            ),
        )
        .expect("write wrapper");
        make_executable(&wrapper);
        let root_path = root.to_str().expect("UTF-8 root").to_owned();
        let wrapper_path = wrapper.to_str().expect("UTF-8 wrapper").to_owned();
        let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
        assert_child(run_child(
            "req_off_1_d186_gitfile_and_commondir_are_validated_before_git",
            &[
                ("REGOLITH_TEST_ROOT", &root_path),
                ("REGOLITH_TEST_GIT_WRAPPER", &wrapper_path),
                ("REGOLITH_TEST_MARKER", &marker_path),
                ("REGOLITH_TEST_SETTING", setting),
            ],
        ));
        assert!(!marker.exists(), "Git ran before {setting} was validated");
    }
}

#[test]
fn req_off_1_d186_local_relative_gitfile_and_commondir_remain_usable() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let worktree = dir.path().join("worktree");
    git(
        dir.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            worktree.to_str().expect("UTF-8"),
        ],
    );
    std::fs::write(
        worktree.join(".git"),
        b"gitdir: ../.git/worktrees/worktree\n",
    )
    .expect("relative gitfile");
    let v = detect(&worktree, &options())
        .expect("detect")
        .expect("worktree");
    v.status().expect("status in a linked worktree");

    std::fs::create_dir_all(dir.path().join(".git/objects/info")).expect("objects info");
    std::fs::write(
        dir.path().join(".git/objects/info/alternates"),
        b"../outside-objects\n",
    )
    .expect("common-dir alternates");
    refusal(
        expect_refusal(detect(&worktree, &options()), "worktree alternates"),
        "alternates",
    );
}

#[test]
fn req_off_1_d186_alternates_and_http_alternates_are_refused() {
    for name in ["alternates", "http-alternates"] {
        let dir = repo_with(&[("n.md", "base\n")]);
        std::fs::create_dir_all(dir.path().join(".git/objects/info")).expect("objects info");
        std::fs::write(
            dir.path().join(".git/objects/info").join(name),
            b"../outside-objects\n",
        )
        .expect(name);
        let before = visible_state(dir.path());
        refusal(
            expect_refusal(detect(dir.path(), &options()), "object alternates"),
            "alternates",
        );
        assert_eq!(visible_state(dir.path()), before, "refusal changes nothing");
    }
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_git_reported_pack_and_exclude_paths_are_validated() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let wrapper = child_path("REGOLITH_TEST_GIT_WRAPPER");
        let reported = child_path("REGOLITH_TEST_REPORTED");
        let operation = std::env::var("REGOLITH_TEST_OPERATION").expect("operation");
        let git_options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: Some(wrapper),
            cache_dir: cache_dir(),
        };
        if operation == "pack" {
            refusal(
                expect_refusal(detect(&source, &git_options), "unsafe pack path"),
                "objects/pack",
            );
        } else {
            let mut v = detect(&source, &git_options)
                .expect("detect")
                .expect("repository");
            let before = std::fs::read(&reported).expect("exclude sentinel");
            refusal(
                expect_refusal(v.ensure_excluded(&["*.tmp"]), "unsafe exclude path"),
                "info/exclude",
            );
            assert_eq!(std::fs::read(&reported).expect("exclude unchanged"), before);
        }
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let fixtures = TempDir::new("offline-reported-paths").expect("fixture dir");
    let pack = fixtures.path().join("pack");
    std::fs::create_dir(&pack).expect("pack dir");
    let exclude = fixtures.path().join("exclude");
    std::fs::write(&exclude, b"sentinel\n").expect("exclude sentinel");
    let real_git = real_git_path();
    let wrapper = fixtures.path().join("git-wrapper");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ncase \"$REGOLITH_TEST_OPERATION:$*\" in\n  pack:*'rev-parse --git-path objects/pack') printf '%s\\n' \"$REGOLITH_TEST_REPORTED\"; exit 0;;\n  exclude:*'rev-parse --git-path info/exclude') printf '%s\\n' \"$REGOLITH_TEST_REPORTED\"; exit 0;;\nesac\nexec {} \"$@\"\n",
            shell_quote(&real_git.to_string_lossy())
        ),
    )
    .expect("write wrapper");
    make_executable(&wrapper);
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let wrapper_path = wrapper.to_str().expect("UTF-8 wrapper").to_owned();
    for (operation, reported, setting) in [
        ("pack", pack, "objects/pack"),
        ("exclude", exclude, "info/exclude"),
    ] {
        let reported = format!("//{}", reported.to_string_lossy().trim_start_matches('/'));
        assert_child(run_child(
            "req_off_1_d186_git_reported_pack_and_exclude_paths_are_validated",
            &[
                ("REGOLITH_TEST_SOURCE", &source_path),
                ("REGOLITH_TEST_GIT_WRAPPER", &wrapper_path),
                ("REGOLITH_TEST_REPORTED", &reported),
                ("REGOLITH_TEST_OPERATION", operation),
                ("REGOLITH_TEST_SETTING", setting),
            ],
        ));
    }
    assert_eq!(
        std::fs::read(fixtures.path().join("exclude")).expect("exclude sentinel"),
        b"sentinel\n"
    );
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_failed_history_and_blob_reads_are_errors() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let wrapper = child_path("REGOLITH_TEST_GIT_WRAPPER");
        let operation = std::env::var("REGOLITH_TEST_OPERATION").expect("operation");
        let options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: Some(wrapper),
            cache_dir: cache_dir(),
        };
        let v = detect(&source, &options)
            .expect("detect")
            .expect("repository");
        let result = if operation == "history" {
            v.note_history(&vp("n.md")).map(|_| ())
        } else {
            let commit = CommitId(git(&source, &["rev-parse", "HEAD"]));
            v.file_at(&commit, &vp("n.md")).map(|_| ())
        };
        match result {
            Err(VcsError::Git(message)) if message.contains("injected read failure") => {}
            other => panic!("{operation} must return the Git failure: {other:?}"),
        }
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let fixtures = TempDir::new("offline-read-failures").expect("fixture dir");
    let wrapper = fixtures.path().join("git-wrapper");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nwhile [ \"$1\" = \"-c\" ]; do shift 2; done\ncase \"$REGOLITH_TEST_OPERATION:$1\" in\n  history:log) printf 'injected read failure\\n' >&2; exit 1;;\n  blob:cat-file) printf 'injected read failure\\n' >&2; exit 1;;\nesac\nexec {} \"$@\"\n",
            shell_quote(&real_git_path().to_string_lossy())
        ),
    )
    .expect("write wrapper");
    make_executable(&wrapper);
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let wrapper_path = wrapper.to_str().expect("UTF-8 wrapper").to_owned();
    for operation in ["history", "blob"] {
        assert_child(run_child(
            "req_off_1_d186_failed_history_and_blob_reads_are_errors",
            &[
                ("REGOLITH_TEST_SOURCE", &source_path),
                ("REGOLITH_TEST_GIT_WRAPPER", &wrapper_path),
                ("REGOLITH_TEST_OPERATION", operation),
            ],
        ));
    }

    // A genuinely absent path is still a successful `None`, not the same error as a failed read.
    let commit = CommitId(git(source.path(), &["rev-parse", "HEAD"]));
    assert_eq!(
        open(source.path()).file_at(&commit, &vp("missing.md")),
        Ok(None)
    );
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_temporary_index_directory_is_validated() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let options = VcsOptions {
            device: "offline-test".to_string(),
            git_binary: None,
            cache_dir: child_path("REGOLITH_TEST_CACHE_DIR"),
        };
        let mut v = detect(&source, &options)
            .expect("detect")
            .expect("a repository");
        refusal(
            expect_refusal(v.snapshot(&request(None)), "unsafe temporary index"),
            "temporary index",
        );
        assert_eq!(
            std::fs::read(source.join("n.md")).expect("note"),
            b"base\n",
            "a refused snapshot does not touch the note"
        );
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let temp = TempDir::new("offline-unsafe-index").expect("temp dir");
    let unsafe_temp = format!(
        "//{}",
        temp.path().to_string_lossy().trim_start_matches('/')
    );
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    assert_child(run_child(
        "req_off_1_d186_temporary_index_directory_is_validated",
        &[
            ("REGOLITH_TEST_CACHE_DIR", &unsafe_temp),
            ("REGOLITH_TEST_SOURCE", &source_path),
        ],
    ));
}

#[cfg(unix)]
#[test]
fn req_off_1_d186_git_binary_and_path_candidates_are_local() {
    if std::env::var_os(CHILD_ENV).is_some() {
        let source = child_path("REGOLITH_TEST_SOURCE");
        let marker = child_path("REGOLITH_TEST_MARKER");
        let operation = std::env::var("REGOLITH_TEST_OPERATION").expect("operation");
        if matches!(operation.as_str(), "empty-path" | "unset-path") {
            match detect(&source, &options()) {
                Ok(Some(vcs)) => {
                    let binary = vcs
                        .info()
                        .git_binary
                        .as_ref()
                        .expect("git installed in a standard directory is found without PATH");
                    assert!(binary.is_absolute(), "the found git is an explicit path");
                    assert!(binary.is_file(), "the found git binary exists: {binary:?}");
                }
                Err(error) => panic!("{operation}: installed git must still be found: {error:?}"),
                Ok(None) => panic!("{operation} did not detect the repository"),
            }
            return;
        }
        let options = if matches!(operation.as_str(), "configured" | "configured-relative") {
            VcsOptions {
                device: "offline-test".to_string(),
                git_binary: Some(PathBuf::from(
                    std::env::var_os("REGOLITH_TEST_BINARY").expect("binary"),
                )),
                cache_dir: cache_dir(),
            }
        } else {
            options()
        };
        match detect(&source, &options) {
            Err(error) if operation == "configured" => {
                refusal(error, "git binary");
            }
            Ok(Some(_))
                if matches!(
                    operation.as_str(),
                    "path" | "relative-path" | "configured-relative"
                ) => {}
            Err(error) => panic!("unexpected {operation} error: {error:?}"),
            Ok(None) => panic!("{operation} did not detect the repository"),
            Ok(Some(_)) => panic!("an unsafe configured binary was accepted"),
        }
        assert!(!marker.exists(), "an unsafe binary candidate ran");
        return;
    }

    let source = repo_with(&[("n.md", "base\n")]);
    let fixtures = TempDir::new("offline-unsafe-binary").expect("fixture dir");
    let marker = fixtures.path().join("git-ran");
    let evil_text = format!(
        "#!/bin/sh\nprintf ran > {}\nexit 97\n",
        shell_quote(&marker.to_string_lossy())
    );
    let unsafe_dir = fixtures.path().join("unsafe-bin");
    std::fs::create_dir(&unsafe_dir).expect("unsafe binary dir");
    let unsafe_binary = unsafe_dir.join("git");
    std::fs::write(&unsafe_binary, &evil_text).expect("write unsafe git");
    make_executable(&unsafe_binary);

    // A relative PATH/configured binary is resolved by the parent, then executed with the repository
    // as cwd. Pin the validated absolute candidate so a different file at that relative path in the
    // repository cannot replace it between lookup and execution.
    let real_git = real_git_path();
    let relative_dir = fixtures.path().join("bin");
    std::fs::create_dir(&relative_dir).expect("relative binary dir");
    std::os::unix::fs::symlink(&real_git, relative_dir.join("git")).expect("safe Git symlink");
    let source_bin = source.path().join("bin");
    std::fs::create_dir(&source_bin).expect("repository binary dir");
    let repository_git = source_bin.join("git");
    std::fs::write(&repository_git, &evil_text).expect("write repository git");
    make_executable(&repository_git);

    let unsafe_dir = format!("//{}", unsafe_dir.to_string_lossy().trim_start_matches('/'));
    let unsafe_binary = format!("{unsafe_dir}/git");
    let safe_dir = real_git.parent().expect("Git directory").to_owned();
    let path = format!("{unsafe_dir}:{}", safe_dir.display());
    let relative_path = format!("bin:{}", safe_dir.display());
    let source_path = source.path().to_str().expect("UTF-8 source").to_owned();
    let marker_path = marker.to_str().expect("UTF-8 marker").to_owned();
    for (operation, binary, path, isolated_cwd) in [
        ("configured", Some(unsafe_binary.as_str()), None, false),
        ("path", None, Some(path.as_str()), false),
        ("relative-path", None, Some(relative_path.as_str()), true),
        ("configured-relative", Some("bin/git"), None, true),
        ("empty-path", None, Some(""), false),
        ("unset-path", None, None, false),
    ] {
        let mut vars = vec![
            ("REGOLITH_TEST_SOURCE", source_path.as_str()),
            ("REGOLITH_TEST_MARKER", marker_path.as_str()),
            ("REGOLITH_TEST_OPERATION", operation),
        ];
        if let Some(binary) = binary {
            vars.push(("REGOLITH_TEST_BINARY", binary));
        }
        if let Some(path) = path {
            vars.push(("PATH", path));
        }
        let output = if operation == "unset-path" {
            run_child_without(
                "req_off_1_d186_git_binary_and_path_candidates_are_local",
                &vars,
                &["PATH"],
            )
        } else if isolated_cwd {
            run_child_at(
                "req_off_1_d186_git_binary_and_path_candidates_are_local",
                &vars,
                fixtures.path(),
            )
        } else {
            run_child(
                "req_off_1_d186_git_binary_and_path_candidates_are_local",
                &vars,
            )
        };
        assert_child(output);
        assert!(!marker.exists(), "an unsafe {operation} binary ran");
    }
}
