//! Acceptance tests for `vcs` (task G0-6), written from the specification: REQ-GIT-1 to 12,
//! INV-GIT-1 (a snapshot changes nothing the user can see) and AC-GIT-1 to 4.
//!
//! The tests build real repositories in temporary directories with the real `git` binary (including a
//! bare remote on disk for the sync tests, AC-GIT-2) and then ask `vcs` about them. They need `git` on
//! `PATH`. D185 keeps these operations on the hardened CLI; `offline.rs` covers REQ-OFF-1. Where the
//! specification is silent, the expectation is marked `[A]` and listed in
//! `docs/code_documentation/interfaces/vcs.md`.
//!
//! Each test repository gets a local `user.name` and `user.email`, because commits made by the code
//! under test need an identity and a clean machine may have no global git configuration.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use regolith_markdown_testkit::hash::fnv1a64;
use regolith_markdown_testkit::tempdir::{TempDir, scratch_root};
use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_vcs::{
    CommitId, FileState, HistoryKind, Integration, RepoWarning, RetentionPolicy, SnapshotRequest,
    SnapshotResult, SnapshotTrigger, SyncOptions, SyncStrategy, Vcs, VcsError, VcsOptions,
    clone_repo, detect, init,
};

// ---- helpers: real repositories made with the real git ------------------------------------------------

fn empty_config() -> PathBuf {
    let base = scratch_root();
    let _ = std::fs::create_dir_all(&base);
    let path = base.join("regolith-empty-gitconfig");
    let _ = std::fs::write(&path, b"");
    path
}

fn git_raw(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", empty_config())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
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
    git(dir, &["config", "user.name", "Test User"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

/// `detect` through a just-published git wrapper, retrying the one transient spawn failure the
/// parallel suite can inflict: a sibling test's fork during the wrapper write leaves a child
/// holding the wrapper inode open for writing, so exec fails ETXTBSY ("Text file busy (os
/// error 26)") until that child exits — probe-verified on this kernel; the rename publish in
/// `TempDir::write` (see testkit) does not stop fork-during-write inheritance. Bounded at ~5 s;
/// every other outcome returns unchanged, and callers assert exactly as before.
fn detect_with_retry(path: &Path, options: &VcsOptions) -> Result<Option<Box<dyn Vcs>>, VcsError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match detect(path, options) {
            Err(VcsError::Io(message)) if message.contains("Text file busy") => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "detect kept failing with ETXTBSY: {message}"
                );
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// A repository with one commit holding `files`, on branch `main`.
fn repo_with(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new("vcs").expect("temp dir");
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
        device: "laptop".to_string(),
        git_binary: None,
        cache_dir: cache_dir(),
    }
}

fn open(dir: &Path) -> Box<dyn Vcs> {
    match detect(dir, &options()) {
        Ok(Some(v)) => v,
        Ok(None) => panic!("{} should be inside a repository", dir.display()),
        Err(e) => panic!("detect: {e:?}"),
    }
}

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a valid vault path")
}

fn request(
    trigger: SnapshotTrigger,
    changed: Option<&[&str]>,
    time: Option<i64>,
) -> SnapshotRequest {
    SnapshotRequest {
        trigger,
        changed_paths: changed.map(|c| c.iter().map(|p| vp(p)).collect()),
        time,
    }
}

fn snap(v: &mut dyn Vcs, trigger: SnapshotTrigger) -> SnapshotResult {
    v.snapshot(&request(trigger, None, None)).expect("snapshot")
}

fn sync_opts(strategy: SyncStrategy, push: bool) -> SyncOptions {
    SyncOptions {
        remote: "origin".to_string(),
        strategy,
        push,
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .expect("inside root")
            .to_string_lossy()
            .replace('\\', "/");
        if rel == ".git" {
            continue;
        }
        if entry.file_type().expect("type").is_dir() {
            walk(root, &path, out);
        } else {
            out.push(rel);
        }
    }
}

/// A digest of the working tree (everything but `.git`): names, content and modification times.
fn work_digest(dir: &Path) -> u64 {
    let mut files = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    let mut all: Vec<u8> = Vec::new();
    for rel in files {
        let full = dir.join(&rel);
        let mtime = std::fs::metadata(&full)
            .and_then(|m| m.modified())
            .map(|t| {
                t.duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        all.extend_from_slice(rel.as_bytes());
        all.push(0);
        all.extend_from_slice(&mtime.to_be_bytes());
        all.extend_from_slice(&std::fs::read(&full).expect("read"));
    }
    fnv1a64(&all)
}

/// Everything about a repository that a user who ignores Regolith's history could observe.
#[derive(Debug, PartialEq, Eq)]
struct Visible {
    index: Option<(Vec<u8>, Option<SystemTime>)>,
    head_file: Vec<u8>,
    refs: String,
    status: String,
    work: u64,
}

fn visible(dir: &Path) -> Visible {
    // Ask git first (with optional locks off it does not rewrite the index), then read the files, so
    // that observing the repository cannot itself change what is observed.
    let status = git(dir, &["status", "--porcelain"]);
    let refs = git(
        dir,
        &["for-each-ref", "refs/heads", "refs/remotes", "refs/tags"],
    );
    let index_path = dir.join(".git/index");
    let index = std::fs::read(&index_path).ok().map(|b| {
        (
            b,
            std::fs::metadata(&index_path)
                .and_then(|m| m.modified())
                .ok(),
        )
    });
    Visible {
        index,
        head_file: std::fs::read(dir.join(".git/HEAD")).expect("HEAD"),
        refs,
        status,
        work: work_digest(dir),
    }
}

const HIDDEN_REF: &str = "refs/regolith/autosave/laptop";

// ---- REQ-GIT-1: detection, exclusions, warnings --------------------------------------------------------------

#[test]
fn req_git_1_a_vault_inside_another_repository_gets_its_own() {
    let dir = repo_with(&[("notes/a.md", "a\n"), ("top.md", "t\n")]);
    let at_root = open(dir.path());
    let info = at_root.info();
    assert_eq!(
        std::fs::canonicalize(&info.root).expect("root"),
        std::fs::canonicalize(dir.path()).expect("dir")
    );
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert!(info.head.is_some());
    // D268: a repository above the vault is never adopted. The subfolder has no history of its own,
    // and enabling history there creates a repository inside the vault, not in the parent.
    let notes = dir.path().join("notes");
    assert!(
        matches!(detect(&notes, &options()), Ok(None)),
        "a vault that is a subfolder of a repository is not inside one"
    );
    init(&notes, &options()).expect("init at the vault root");
    let own = open(&notes);
    assert_eq!(
        std::fs::canonicalize(&own.info().root).expect("root"),
        std::fs::canonicalize(&notes).expect("notes")
    );
    assert!(
        own.info().head.is_none(),
        "a fresh repository has no commit"
    );
    let plain = TempDir::new("no-repo").expect("temp dir");
    assert!(
        matches!(detect(plain.path(), &options()), Ok(None)),
        "no repository is not an error"
    );
}

#[test]
fn req_git_1_init_and_local_clone() {
    let fresh = TempDir::new("init").expect("temp dir");
    let v = init(fresh.path(), &options()).expect("init");
    assert!(v.info().head.is_none(), "a new repository has no commit");
    assert!(fresh.path().join(".git").is_dir());

    let remote = repo_with(&[("n.md", "hello\n")]);
    let bare = TempDir::new("bare").expect("temp dir");
    git(
        bare.path(),
        &[
            "clone",
            "-q",
            "--bare",
            remote.path().to_str().expect("utf-8 path"),
            ".",
        ],
    );
    let dest = TempDir::new("clone-dest").expect("temp dir");
    let target = dest.path().join("copy");
    let cloned = clone_repo(
        bare.path().to_str().expect("utf-8 path"),
        &target,
        &options(),
    )
    .expect("clone");
    assert_eq!(
        std::fs::read(target.join("n.md")).expect("cloned file"),
        b"hello\n"
    );
    assert!(cloned.info().head.is_some());
}

#[test]
fn req_git_1_excluding_the_applications_files_is_idempotent_and_never_edits_git_config() {
    let dir = repo_with(&[("n.md", "x\n")]);
    let config_before = std::fs::read(dir.path().join(".git/config")).expect("config");
    let mut v = open(dir.path());
    assert!(
        v.ensure_excluded(&["/.regolith/cache/", "/.regolith/recovery/"])
            .expect("exclude"),
        "the first call writes"
    );
    assert!(
        !v.ensure_excluded(&["/.regolith/cache/", "/.regolith/recovery/"])
            .expect("exclude"),
        "the second changes nothing"
    );
    let exclude =
        std::fs::read_to_string(dir.path().join(".git/info/exclude")).expect("exclude file");
    assert_eq!(exclude.matches("/.regolith/cache/").count(), 1);
    assert_eq!(exclude.matches("/.regolith/recovery/").count(), 1);
    dir.write(".regolith/cache/index.db", b"x").expect("write");
    assert_eq!(
        git(dir.path(), &["status", "--porcelain"]),
        "",
        "the excluded paths do not show up as untracked"
    );
    assert_eq!(
        std::fs::read(dir.path().join(".git/config")).expect("config"),
        config_before,
        "REQ-GIT-1: the user's git config is never changed"
    );
}

/// D15: the exclude file is the user's own. Lines that are not UTF-8 stay as they are.
#[test]
fn req_git_1_an_exclude_file_that_is_not_utf8_keeps_every_byte() {
    let dir = repo_with(&[("n.md", "x\n")]);
    let path = dir.path().join(".git/info/exclude");
    let theirs = b"caf\xe9.txt\nbuild/";
    std::fs::write(&path, theirs).expect("write");
    let mut v = open(dir.path());
    assert!(v.ensure_excluded(&["/.regolith/cache/"]).expect("exclude"));
    let now = std::fs::read(&path).expect("read");
    assert_eq!(now, [&theirs[..], b"\n/.regolith/cache/\n"].concat());
}

#[test]
fn req_git_1_warnings_for_autocrlf_lfs_and_large_files() {
    let dir = repo_with(&[("n.md", "x\n")]);
    let v = open(dir.path());
    assert!(
        v.warnings().expect("warnings").is_empty(),
        "a plain repository has nothing to warn about"
    );
    git(dir.path(), &["config", "core.autocrlf", "true"]);
    assert!(
        open(dir.path())
            .warnings()
            .expect("warnings")
            .contains(&RepoWarning::AutoCrlf)
    );
    dir.write(
        ".gitattributes",
        b"*.png filter=lfs diff=lfs merge=lfs -text\n",
    )
    .expect("write");
    assert!(
        open(dir.path())
            .warnings()
            .expect("warnings")
            .contains(&RepoWarning::Lfs)
    );
    dir.write("big.bin", &vec![0u8; 11 * 1024 * 1024])
        .expect("write");
    let warnings = open(dir.path()).warnings().expect("warnings");
    assert!(warnings.iter().any(|w| matches!(w, RepoWarning::LargeFile { path, size } if path == "big.bin" && *size == 11 * 1024 * 1024)), "[A] files over 10 MB: {warnings:?}");
}

// ---- REQ-GIT-2, INV-GIT-1: hidden snapshots ----------------------------------------------------------------

fn dirty_repo() -> TempDir {
    let dir = repo_with(&[
        ("n.md", "one\n"),
        ("keep.md", "keep\n"),
        (".gitignore", "*.tmp\n"),
    ]);
    dir.write("n.md", b"one, then edited\n").expect("write");
    dir.write("new.md", b"brand new, untracked\n")
        .expect("write");
    dir.write("skip.tmp", b"ignored by .gitignore\n")
        .expect("write");
    dir
}

#[test]
fn req_git_2_a_snapshot_changes_nothing_the_user_can_see() {
    let dir = dirty_repo();
    let mut v = open(dir.path());
    let before = visible(dir.path());
    let result = snap(v.as_mut(), SnapshotTrigger::Idle);
    assert!(result.created && result.commit.is_some());
    assert_eq!(
        visible(dir.path()),
        before,
        "INV-GIT-1: index, HEAD, branches, status and working tree are exactly as they were"
    );
    assert_eq!(
        git(dir.path(), &["branch", "--list"]),
        "* main",
        "the snapshot is not a branch"
    );
    assert!(
        git(dir.path(), &["for-each-ref", HIDDEN_REF]).contains(HIDDEN_REF),
        "it lives on the hidden ref"
    );
}

#[test]
fn req_git_2_a_snapshot_holds_the_working_tree_including_untracked_files_and_not_ignored_ones() {
    let dir = dirty_repo();
    let mut v = open(dir.path());
    snap(v.as_mut(), SnapshotTrigger::Idle);
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:n.md")]),
        "one, then edited",
        "the edited, uncommitted content"
    );
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:new.md")]),
        "brand new, untracked"
    );
    let tree = git(dir.path(), &["ls-tree", "-r", "--name-only", HIDDEN_REF]);
    assert!(
        !tree.contains("skip.tmp"),
        "a gitignored file is not snapshotted: {tree}"
    );
}

#[test]
fn req_git_2_a_snapshot_takes_the_working_version_and_leaves_the_staged_one_alone() {
    let dir = repo_with(&[("n.md", "v1\n")]);
    dir.write("n.md", b"v2 staged\n").expect("write");
    git(dir.path(), &["add", "n.md"]);
    dir.write("n.md", b"v3 working only\n").expect("write");
    let mut v = open(dir.path());
    let before = visible(dir.path());
    snap(v.as_mut(), SnapshotTrigger::FocusLost);
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:n.md")]),
        "v3 working only"
    );
    assert_eq!(
        git(dir.path(), &["show", ":n.md"]),
        "v2 staged",
        "the staged version is still staged"
    );
    assert_eq!(visible(dir.path()), before);
}

#[test]
fn req_git_2_the_chain_is_linear_records_triggers_and_skips_unchanged_content() {
    let dir = repo_with(&[("n.md", "v1\n")]);
    let mut v = open(dir.path());
    dir.write("n.md", b"v2\n").expect("write");
    let first = v
        .snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_000)))
        .expect("snapshot");
    dir.write("n.md", b"v3\n").expect("write");
    let second = v
        .snapshot(&request(
            SnapshotTrigger::BeforeBulk("rename".to_string()),
            None,
            Some(1_700_000_100),
        ))
        .expect("snapshot");
    let chain = v.snapshots().expect("snapshots");
    assert_eq!(chain.len(), 2);
    assert_eq!(
        chain[0].commit,
        second.commit.clone().expect("commit"),
        "newest first"
    );
    assert_eq!(
        chain[0].parent, first.commit,
        "a linear chain, independent of the branch"
    );
    assert_eq!(chain[1].parent, None);
    assert_eq!(
        (chain[1].time, chain[0].time),
        (1_700_000_000, 1_700_000_100)
    );
    assert_eq!(
        (&chain[1].trigger, &chain[0].trigger),
        (
            &SnapshotTrigger::Idle,
            &SnapshotTrigger::BeforeBulk("rename".to_string())
        )
    );
    let again = v
        .snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_200)))
        .expect("snapshot");
    assert!(!again.created, "[A] nothing changed, so no new commit");
    assert_eq!(again.commit, second.commit);
    assert_eq!(v.snapshots().expect("snapshots").len(), 2);
}

#[test]
fn req_git_2_a_full_snapshot_hashes_the_working_text_when_the_stat_cache_is_stale() {
    let dir = repo_with(&[("n.md", "v1\n")]);
    let path = dir.path().join("n.md");
    // Whole seconds so the index's stat cache and the rewritten file match exactly on every
    // filesystem, whatever its timestamp precision.
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let set_stamp = |when: std::time::SystemTime| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open")
            .set_times(std::fs::FileTimes::new().set_modified(when))
            .expect("set mtime");
    };
    set_stamp(stamp);
    git(dir.path(), &["add", "n.md"]); // record that mtime in the real index
    let mut v = open(dir.path());

    // Same length and the exact mtime that git recorded in the real index. A full snapshot that
    // copies that index into its temporary one lets `git add -A` trust the stale stat cache and
    // stage the OLD blob, so it silently records "v1" instead of the working "v2".
    dir.write("n.md", b"v2\n").expect("write");
    set_stamp(stamp);

    let result = snap(v.as_mut(), SnapshotTrigger::FocusLost);
    assert!(result.created, "the working text really changed");
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:n.md")]),
        "v2",
        "the snapshot recorded the working text, not the cached blob"
    );
    assert_eq!(
        git(dir.path(), &["show", ":n.md"]),
        "v1",
        "the user's index is untouched"
    );
}

#[test]
fn req_git_2_a_repository_with_no_commit_can_be_snapshotted() {
    let dir = TempDir::new("unborn").expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    configure(dir.path());
    dir.write("n.md", b"first words\n").expect("write");
    let mut v = open(dir.path());
    let result = snap(v.as_mut(), SnapshotTrigger::AppClose);
    assert!(result.created);
    assert!(
        open(dir.path()).info().head.is_none(),
        "HEAD is still unborn: a snapshot is not a commit on a branch"
    );
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "?? n.md");
}

// ---- REQ-GIT-3: incremental snapshots ---------------------------------------------------------------------

#[test]
fn req_git_3_an_incremental_snapshot_looks_only_at_the_reported_paths_and_matches_a_full_scan() {
    let files: Vec<(String, String)> = (0..50)
        .map(|i| (format!("note-{i:02}.md"), format!("content {i}\n")))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    let dir = repo_with(&refs);
    let mut v = open(dir.path());
    let first = v
        .snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_000)))
        .expect("full snapshot");
    assert!(first.full_scan && first.paths_examined >= 50);
    dir.write("note-03.md", b"edited\n").expect("write");
    dir.write("added.md", b"added\n").expect("write");
    std::fs::remove_file(dir.path().join("note-07.md")).expect("remove");
    let incremental = v
        .snapshot(&request(
            SnapshotTrigger::Idle,
            Some(&["note-03.md", "added.md", "note-07.md"]),
            Some(1_700_000_050),
        ))
        .expect("incremental");
    assert!(incremental.created && !incremental.full_scan);
    assert_eq!(
        incremental.paths_examined, 3,
        "REQ-GIT-3: only the reported paths were examined"
    );
    let full = v
        .snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_100)))
        .expect("full");
    assert!(
        full.full_scan && !full.created,
        "a full scan finds nothing the incremental one missed"
    );
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:note-03.md")]),
        "edited"
    );
    assert_eq!(
        git(dir.path(), &["show", &format!("{HIDDEN_REF}:added.md")]),
        "added"
    );
    assert!(
        !git(dir.path(), &["ls-tree", "-r", "--name-only", HIDDEN_REF]).contains("note-07.md"),
        "a deleted path reported by the watcher is removed"
    );
}

#[test]
fn req_git_3_a_reported_path_that_is_gitignored_is_not_snapshotted() {
    let dir = repo_with(&[("n.md", "x\n"), (".gitignore", "*.tmp\n")]);
    let mut v = open(dir.path());
    snap(v.as_mut(), SnapshotTrigger::Idle);
    dir.write("scratch.tmp", b"ignored\n").expect("write");
    dir.write("n.md", b"x, edited\n").expect("write");
    v.snapshot(&request(
        SnapshotTrigger::Idle,
        Some(&["scratch.tmp", "n.md"]),
        None,
    ))
    .expect("snapshot");
    assert!(
        !git(dir.path(), &["ls-tree", "-r", "--name-only", HIDDEN_REF]).contains("scratch.tmp")
    );
}

/// V2 (residuals I): a file that becomes gitignored AFTER it was snapshotted leaves the
/// NEXT INCREMENTAL snapshot's tree — the seeded tree drops its stale entry exactly as a
/// full scan from an empty index would (distinct from req_git_3's never-added ignored
/// path, which was never in any tree).
#[test]
fn req_git_13_a_newly_ignored_file_leaves_the_next_incremental_snapshot() {
    // a.md is untracked in the repository (snapshots hold the working tree, tracked or
    // not); a tracked file would never be reported by check-ignore, which is exactly why
    // the newly-ignored case arises for files like this one.
    let dir = repo_with(&[("keep.md", "keep\n")]);
    dir.write("a.md", b"alpha\n").expect("write");
    let mut v = open(dir.path());
    v.snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_000)))
        .expect("full snapshot");
    let tree = |dir: &Path| {
        git(dir, &["ls-tree", "-r", "--name-only", HIDDEN_REF])
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert!(
        tree(dir.path()).iter().any(|p| p == "a.md"),
        "the first snapshot holds a.md"
    );
    dir.write(".gitignore", b"a.md\n").expect("ignore rule");
    let incremental = v
        .snapshot(&request(
            SnapshotTrigger::Idle,
            Some(&["a.md"]),
            Some(1_700_000_050),
        ))
        .expect("incremental snapshot");
    assert!(incremental.created && !incremental.full_scan);
    let after = tree(dir.path());
    assert!(
        !after.iter().any(|p| p == "a.md"),
        "the newly ignored file is dropped from the seeded tree: {after:?}"
    );
    assert!(
        after.iter().any(|p| p == "keep.md"),
        "and the rest of the tree is untouched: {after:?}"
    );
}

// ---- REQ-GIT-4: thinning --------------------------------------------------------------------------------------

#[test]
fn req_git_4_thinning_keeps_recent_snapshots_then_one_per_hour_then_one_per_day() {
    let now: i64 = 1_800_000_000;
    let dir = repo_with(&[("n.md", "start\n")]);
    let mut v = open(dir.path());
    let mut counter = 0;
    let mut take = |v: &mut dyn Vcs, time: i64, label: &str| {
        counter += 1;
        dir.write("n.md", format!("{label} {counter}\n").as_bytes())
            .expect("write");
        v.snapshot(&request(SnapshotTrigger::Idle, None, Some(time)))
            .expect("snapshot")
    };
    // Oldest first. Zone C is 44+ days old, in one UTC day: every 30 minutes for six hours.
    let day_start = ((now - 45 * 86_400) / 86_400) * 86_400;
    let mut protected_time = 0;
    for i in 0..12 {
        let t = day_start + 12 * 3600 + i * 1800;
        take(v.as_mut(), t, "zone-c");
        if i == 4 {
            // A checkpoint made now references this snapshot, so thinning must keep it.
            protected_time = t;
            v.checkpoint(Some("keep this one"), None)
                .expect("checkpoint");
        }
    }
    // Zone B is 8+ days old: 18 saves inside three rolling hours of age, offset so the first is
    // well inside a bucket and the last is well inside the third: six saves per bucket, and the
    // rolling rule (D268) keeps exactly one of each.
    let hour_start = now - 8 * 86_400;
    for i in 0..18 {
        take(v.as_mut(), hour_start + 900 + i * 570, "zone-b");
    }
    // Zone A is under 7 days old: hourly for a day.
    for i in 0..24 {
        take(v.as_mut(), now - 24 * 3600 + i * 3600, "zone-a");
    }
    let before = v.snapshots().expect("snapshots").len();
    assert!(
        before >= 12 + 18 + 24,
        "{before} snapshots: at least one per call above (a checkpoint may add its own)"
    );
    let report = v
        .thin_snapshots(now, &RetentionPolicy::default())
        .expect("thin");
    let chain = v.snapshots().expect("snapshots");
    assert_eq!(report.kept, chain.len());
    assert_eq!(report.kept + report.dropped, before);
    let in_range = |lo: i64, hi: i64| chain.iter().filter(|s| s.time >= lo && s.time < hi).count();
    assert_eq!(
        in_range(now - 7 * 86_400, now + 1),
        24,
        "everything under seven days old is kept"
    );
    assert_eq!(
        in_range(hour_start, hour_start + 3 * 3600),
        3,
        "one per rolling hour of age between seven and thirty-seven days"
    );
    let old = in_range(day_start, day_start + 86_400);
    assert!(
        (1..=2).contains(&old),
        "one per day beyond that, plus the one a checkpoint refers to: {old}"
    );
    let kept_protected = chain
        .iter()
        .find(|s| s.time == protected_time)
        .expect("the snapshot a checkpoint refers to is never dropped");
    assert_eq!(
        v.file_at(&kept_protected.commit, &vp("n.md"))
            .expect("file")
            .as_deref(),
        Some(&b"zone-c 5\n"[..])
    );
    for pair in chain.windows(2) {
        assert_eq!(
            pair[0].parent.as_ref(),
            Some(&pair[1].commit),
            "the chain is still linear after thinning"
        );
    }
    assert_eq!(chain.last().and_then(|s| s.parent.clone()), None);
    assert_eq!(
        v.thin_snapshots(now, &RetentionPolicy::default())
            .expect("thin again")
            .dropped,
        0,
        "thinning twice changes nothing"
    );
}

/// D268: the first version of a new vault is made with an unborn HEAD. `read-tree` leaves the
/// index exactly at the commit, where the old `reset -q` failed and `status` stayed dirty.
#[test]
fn req_git_5_a_first_version_works_with_an_unborn_head() {
    let dir = TempDir::new("unborn").expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    configure(dir.path());
    dir.write("a.md", b"one\n").expect("write");
    let mut v = open(dir.path());
    assert!(v.info().head.is_none(), "the repository has no commit yet");
    assert!(v.index_is_clean().expect("clean check"));
    let first = v
        .checkpoint(Some("Version — vault created"), None)
        .expect("the first version");
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), first.0);
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
    assert!(v.info().head.is_some());
    assert!(v.index_is_clean().expect("clean check after"));
}

/// D268 §9: one thinning run never rewrites an unbounded chain; `max_drops` defers the rest to the
/// next run, and every run keeps the chain linear.
#[test]
fn req_git_4_thinning_honours_max_drops() {
    let now: i64 = 1_800_000_000;
    let dir = repo_with(&[("n.md", "start\n")]);
    let mut v = open(dir.path());
    // Twenty saves inside one rolling hour, all beyond the 7-day full-resolution window: the hour
    // keeps one of them, so nineteen are droppable and the per-run cap must bite.
    for i in 0..20 {
        let t = now - (10 * 86_400) - i * 60;
        dir.write("n.md", format!("save {i}\n").as_bytes())
            .expect("write");
        v.snapshot(&request(SnapshotTrigger::Idle, None, Some(t)))
            .expect("snapshot");
    }
    let before = v.snapshots().expect("snapshots").len();
    let policy = RetentionPolicy {
        max_drops: 5,
        ..RetentionPolicy::default()
    };
    let first = v.thin_snapshots(now, &policy).expect("first thin");
    assert_eq!(first.dropped, 5, "one run drops at most max_drops");
    let second = v.thin_snapshots(now, &policy).expect("second thin");
    assert_eq!(second.dropped, 5, "the next run continues");
    assert!(first.kept + first.dropped == before);
    let chain = v.snapshots().expect("snapshots");
    for pair in chain.windows(2) {
        assert_eq!(pair[0].parent.as_ref(), Some(&pair[1].commit));
    }
    assert_eq!(chain.last().and_then(|s| s.parent.clone()), None);
}

/// D7: a checkpoint's message carries the snapshot's tree (`Regolith-Snapshot-Tree:`) beside
/// the snapshot commit trailer, so thinning still recognizes a protected save after the
/// referenced commit object can no longer be resolved (pruned). The wrapper makes exactly the
/// thinning lookup (`rev-parse --verify --quiet <id>^{tree}`) fail, as a pruned object would;
/// every other rev-parse (the checkpoint's own `-q` lookup included) still runs. Without the
/// tree trailer, the protected save below — whose commit id is not the referenced one, only
/// its tree matches — would be dropped as an ordinary second save in its daily bucket.
#[cfg(unix)]
#[test]
fn req_git_4_the_snapshot_tree_trailer_protects_after_the_referenced_commit_is_unresolvable() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo_with(&[("n.md", "start\n")]);
    let wrapper_dir = TempDir::new("tree-trailer-wrapper").expect("temp dir");
    let real = String::from_utf8(
        Command::new("sh")
            .arg("-c")
            .arg("command -v git")
            .output()
            .expect("a shell to find git")
            .stdout,
    )
    .expect("UTF-8 path")
    .trim()
    .to_string();
    let script = format!(
        "#!/bin/sh\n\
         REAL='{real}'\n\
         expect=\n\
         cmd=\n\
         quiet=\n\
         tree=\n\
         for arg in \"$@\"; do\n\
           if [ -n \"$expect\" ]; then expect=; continue; fi\n\
           if [ -z \"$cmd\" ]; then\n\
             if [ \"$arg\" = \"-c\" ]; then expect=1; else cmd=\"$arg\"; fi\n\
             continue\n\
           fi\n\
           if [ \"$arg\" = \"--quiet\" ]; then quiet=1; fi\n\
           case \"$arg\" in *'^{{tree}}'*) tree=1;; esac\n\
         done\n\
         if [ \"$cmd\" = \"rev-parse\" ] && [ -n \"$quiet\" ] && [ -n \"$tree\" ]; then exit 1; fi\n\
         exec \"$REAL\" \"$@\"\n",
    );
    let wrapper = wrapper_dir
        .write("git-wrapper", script.as_bytes())
        .expect("write the wrapper");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
        .expect("make the wrapper executable");
    let options = VcsOptions {
        device: "laptop".to_string(),
        git_binary: Some(wrapper),
        cache_dir: cache_dir(),
    };
    let mut v = match detect_with_retry(dir.path(), &options) {
        Ok(Some(v)) => v,
        Ok(None) => panic!("the folder is a repository"),
        Err(e) => panic!("detect: {e:?}"),
    };

    let now: i64 = 1_800_000_000;
    let day_start = ((now - 45 * 86_400) / 86_400) * 86_400;
    let mut protected_time = 0;
    for i in 0..6 {
        let t = day_start + 12 * 3600 + i * 1800;
        dir.write("n.md", format!("zone-c {}\n", i + 1).as_bytes())
            .expect("write");
        v.snapshot(&request(SnapshotTrigger::Idle, None, Some(t)))
            .expect("snapshot");
        if i == 2 {
            // The checkpoint's own snapshot holds this same tree, and its message records
            // both trailers; this save is protected by tree, not by commit id.
            protected_time = t;
            v.checkpoint(Some("keep this one"), None)
                .expect("checkpoint");
        }
    }
    let body = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert!(
        body.contains("Regolith-Snapshot-Tree: "),
        "the checkpoint records the snapshot tree: {body}"
    );

    let report = v
        .thin_snapshots(now, &RetentionPolicy::default())
        .expect("thin");
    assert!(
        report.dropped > 0,
        "thinning really dropped unprotected saves"
    );
    let chain = v.snapshots().expect("snapshots");
    let kept_protected = chain
        .iter()
        .find(|s| s.time == protected_time)
        .expect("the snapshot-tree trailer still protects the save");
    assert_eq!(
        v.file_at(&kept_protected.commit, &vp("n.md"))
            .expect("file")
            .as_deref(),
        Some(&b"zone-c 3\n"[..])
    );
}

// ---- REQ-GIT-5: checkpoints ------------------------------------------------------------------------------------

#[test]
fn req_git_5_a_checkpoint_is_a_real_commit_and_leaves_the_working_tree_alone() {
    let dir = dirty_repo();
    let mut v = open(dir.path());
    let work = work_digest(dir.path());
    let id = v
        .checkpoint(Some("Weekly review"), None)
        .expect("checkpoint");
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        id.0,
        "a commit on the current branch"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Weekly review"
    );
    assert_eq!(
        git(dir.path(), &["status", "--porcelain"]),
        "",
        "everything changed was committed, ignored files excepted"
    );
    assert_eq!(
        work_digest(dir.path()),
        work,
        "the working tree was not touched"
    );
    assert!(git(dir.path(), &["ls-tree", "-r", "--name-only", "HEAD"]).contains("new.md"));
    assert!(
        git(dir.path(), &["log", "-1", "--format=%B"]).contains("Regolith-Snapshot:"),
        "[A] the commit records the snapshot it was made from"
    );
}

#[test]
fn req_git_5_without_a_message_the_summary_names_the_changed_files() {
    let dir = repo_with(&[("a.md", "a\n"), ("b.md", "b\n")]);
    dir.write("a.md", b"a2\n").expect("write");
    dir.write("c.md", b"c\n").expect("write");
    let mut v = open(dir.path());
    v.checkpoint(None, None).expect("checkpoint");
    let subject = git(dir.path(), &["log", "-1", "--format=%s"]);
    assert!(
        subject.contains("a.md") && subject.contains("c.md") && !subject.contains("b.md"),
        "[A] {subject}"
    );
}

#[test]
fn req_git_5_a_checkpoint_of_chosen_paths_commits_only_those() {
    let dir = repo_with(&[("a.md", "a\n"), ("b.md", "b\n")]);
    dir.write("a.md", b"a2\n").expect("write");
    dir.write("b.md", b"b2\n").expect("write");
    let mut v = open(dir.path());
    v.checkpoint(Some("only a"), Some(&[vp("a.md")]))
        .expect("checkpoint");
    assert_eq!(git(dir.path(), &["show", "HEAD:a.md"]), "a2");
    assert_eq!(git(dir.path(), &["show", "HEAD:b.md"]), "b");
    assert_eq!(
        git(dir.path(), &["status", "--porcelain"]),
        "M b.md",
        "the other change is still pending"
    );
}

// ---- REQ-GIT-6: note history and restore -------------------------------------------------------------------

#[test]
fn req_git_6_a_notes_history_merges_checkpoints_and_snapshots_newest_first() {
    let dir = repo_with(&[("n.md", "v1\n"), ("other.md", "o1\n")]);
    let mut v = open(dir.path());
    dir.write("n.md", b"v2\n").expect("write");
    v.snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_100)))
        .expect("snapshot");
    dir.write("other.md", b"o2\n").expect("write");
    v.snapshot(&request(SnapshotTrigger::Idle, None, Some(1_700_000_200)))
        .expect("snapshot only other.md changed");
    dir.write("n.md", b"v3\n").expect("write");
    v.checkpoint(Some("third version"), None)
        .expect("checkpoint");
    dir.write("n.md", b"v4\n").expect("write");
    v.snapshot(&request(SnapshotTrigger::Idle, None, Some(2_000_000_000)))
        .expect("snapshot");
    let history = v.note_history(&vp("n.md")).expect("history");
    assert!(
        history.windows(2).all(|w| w[0].time >= w[1].time),
        "newest first"
    );
    let kinds: Vec<HistoryKind> = history.iter().map(|h| h.kind).collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == HistoryKind::Version).count(),
        2,
        "the base commit and the checkpoint: {history:?}"
    );
    assert!(kinds.contains(&HistoryKind::Save));
    assert!(
        history
            .iter()
            .any(|h| h.summary == "third version" && h.kind == HistoryKind::Version)
    );
    assert!(
        history
            .iter()
            .all(|h| v.file_at(&h.commit, &vp("n.md")).expect("file").is_some())
    );
    let contents: Vec<String> = history
        .iter()
        .filter_map(|h| v.file_at(&h.commit, &vp("n.md")).expect("file"))
        .map(|b| String::from_utf8(b).expect("utf-8"))
        .collect();
    assert!(
        !contents.windows(2).any(|w| w[0] == w[1]),
        "entries that did not change this note are left out: {contents:?}"
    );
}

#[test]
fn req_git_6_file_at_returns_none_for_a_file_that_did_not_exist() {
    let dir = repo_with(&[("n.md", "v1\n")]);
    let v = open(dir.path());
    let head = v.info().head.clone().expect("head");
    assert_eq!(
        v.file_at(&head, &vp("n.md")).expect("file").as_deref(),
        Some(&b"v1\n"[..])
    );
    assert_eq!(v.file_at(&head, &vp("never.md")).expect("file"), None);
    assert!(
        v.file_at(&CommitId("0".repeat(40)), &vp("n.md")).is_err(),
        "an unknown commit is an error"
    );
}

#[test]
fn req_git_6_restoring_snapshots_first_and_writes_nothing_itself() {
    let dir = repo_with(&[("n.md", "old version\n")]);
    let mut v = open(dir.path());
    let old = v.info().head.clone().expect("head");
    dir.write("n.md", b"unsaved work in progress\n")
        .expect("write");
    let work = work_digest(dir.path());
    let restored = v.restore_content(&old, &vp("n.md")).expect("restore");
    assert_eq!(restored, b"old version\n");
    assert_eq!(
        work_digest(dir.path()),
        work,
        "vcs returns the content; the caller writes it as an undoable edit"
    );
    let newest = v.snapshots().expect("snapshots").remove(0);
    assert_eq!(
        newest.trigger,
        SnapshotTrigger::BeforeBulk("restore".to_string()),
        "a snapshot was taken first"
    );
    assert_eq!(
        v.file_at(&newest.commit, &vp("n.md"))
            .expect("file")
            .as_deref(),
        Some(&b"unsaved work in progress\n"[..]),
        "so the work that is about to be replaced is recoverable"
    );
}

// ---- REQ-GIT-7, 8, AC-GIT-2: sync against a bare remote -----------------------------------------------------

struct Remote {
    bare: TempDir,
}

impl Remote {
    fn new() -> Remote {
        let bare = TempDir::new("remote").expect("temp dir");
        git(bare.path(), &["init", "-q", "--bare"]);
        Remote { bare }
    }

    fn url(&self) -> String {
        self.bare.path().to_str().expect("utf-8 path").to_string()
    }

    fn clone_to(&self, label: &str) -> TempDir {
        let dir = TempDir::new(label).expect("temp dir");
        git(dir.path(), &["clone", "-q", &self.url(), "."]);
        configure(dir.path());
        dir
    }

    fn main_tip(&self) -> String {
        git(self.bare.path(), &["rev-parse", "main"])
    }
}

/// A remote with one commit and two clones of it.
fn two_clones() -> (Remote, TempDir, TempDir) {
    let remote = Remote::new();
    let seed = remote.clone_to("seed");
    seed.write("n.md", b"line one\nline two\n").expect("write");
    seed.write("other.md", b"other\n").expect("write");
    git(seed.path(), &["add", "-A"]);
    git(seed.path(), &["commit", "-q", "-m", "base"]);
    git(seed.path(), &["push", "-q", "origin", "main"]);
    let a = remote.clone_to("clone-a");
    let b = remote.clone_to("clone-b");
    (remote, a, b)
}

#[test]
fn req_git_7_sync_snapshots_pushes_and_the_other_clone_fast_forwards() {
    let (remote, a, b) = two_clones();
    let mut va = open(a.path());
    a.write("n.md", b"line one\nline two, edited on a\n")
        .expect("write");
    va.checkpoint(Some("edit on a"), None).expect("checkpoint");
    a.write("dirty.md", b"uncommitted, but sync snapshots it first\n")
        .expect("write");
    let report = va
        .sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync a");
    assert!(report.snapshotted && report.pushed && report.conflicts.is_empty() && !report.diverged);
    let newest = va.snapshots().expect("snapshots").remove(0);
    assert_eq!(
        newest.trigger,
        SnapshotTrigger::BeforeBulk("sync".to_string()),
        "[A] sync takes a snapshot first (REQ-GIT-7)"
    );
    assert_eq!(
        va.file_at(&newest.commit, &vp("dirty.md"))
            .expect("file")
            .as_deref(),
        Some(&b"uncommitted, but sync snapshots it first\n"[..])
    );
    assert_eq!(
        remote.main_tip(),
        git(a.path(), &["rev-parse", "HEAD"]),
        "the remote has A's commit"
    );
    assert_eq!(
        git(remote.bare.path(), &["for-each-ref", "refs/regolith"]),
        "",
        "ordinary sync never pushes the hidden snapshot ref (REQ-GIT-12)"
    );

    let mut vb = open(b.path());
    let report = vb
        .sync(&sync_opts(SyncStrategy::FastForwardOnly, false))
        .expect("sync b");
    assert!(report.fetched);
    assert_eq!(report.integration, Integration::FastForward);
    assert_eq!(
        b.read("n.md").expect("read"),
        b"line one\nline two, edited on a\n"
    );

    let again = vb
        .sync(&sync_opts(SyncStrategy::FastForwardOnly, false))
        .expect("sync b again");
    assert_eq!(
        (again.integration, again.pushed),
        (Integration::None, false),
        "nothing left to do"
    );
}

#[test]
fn req_git_7_diverged_branches_are_reported_and_nothing_is_forced() {
    let (remote, a, b) = two_clones();
    a.write("a-only.md", b"from a\n").expect("write");
    let mut va = open(a.path());
    va.checkpoint(Some("a"), None).expect("checkpoint");
    va.sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync a");
    let tip_after_a = remote.main_tip();
    b.write("b-only.md", b"from b\n").expect("write");
    let mut vb = open(b.path());
    vb.checkpoint(Some("b"), None).expect("checkpoint");
    let b_head = git(b.path(), &["rev-parse", "HEAD"]);
    let report = vb
        .sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync b");
    assert!(report.diverged && !report.pushed && report.integration == Integration::None);
    assert_eq!(
        remote.main_tip(),
        tip_after_a,
        "the remote was not touched: never a force push"
    );
    assert_eq!(
        git(b.path(), &["rev-parse", "HEAD"]),
        b_head,
        "and neither was the local branch"
    );
}

#[test]
fn req_git_7_a_clean_merge_integrates_and_pushes() {
    let (remote, a, b) = two_clones();
    a.write("a-only.md", b"from a\n").expect("write");
    let mut va = open(a.path());
    va.checkpoint(Some("a"), None).expect("checkpoint");
    va.sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync a");
    b.write("b-only.md", b"from b\n").expect("write");
    let mut vb = open(b.path());
    vb.checkpoint(Some("b"), None).expect("checkpoint");
    let report = vb
        .sync(&sync_opts(SyncStrategy::Merge, true))
        .expect("sync b");
    assert_eq!(
        (report.integration, report.pushed, report.conflicts.len()),
        (Integration::Merge, true, 0)
    );
    assert_eq!(remote.main_tip(), git(b.path(), &["rev-parse", "HEAD"]));
    assert_eq!(
        git(b.path(), &["rev-list", "--parents", "-n", "1", "HEAD"])
            .split(' ')
            .count(),
        3,
        "a merge commit has two parents"
    );
    assert!(b.path().join("a-only.md").exists() && b.path().join("b-only.md").exists());
}

#[test]
fn req_git_8_a_conflict_leaves_the_note_clean_and_offers_the_three_sides() {
    let (remote, a, b) = two_clones();
    a.write("n.md", b"line one\nline two, A's version\n")
        .expect("write");
    let mut va = open(a.path());
    va.checkpoint(Some("a"), None).expect("checkpoint");
    va.sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync a");
    let tip = remote.main_tip();
    b.write("n.md", b"line one\nline two, B's version\n")
        .expect("write");
    let mut vb = open(b.path());
    vb.checkpoint(Some("b"), None).expect("checkpoint");
    let report = vb
        .sync(&sync_opts(SyncStrategy::Merge, true))
        .expect("sync b");
    assert_eq!(report.conflicts, [vp("n.md")]);
    assert!(!report.pushed, "nothing is pushed while a conflict is open");
    assert_eq!(remote.main_tip(), tip);
    let working = b.read("n.md").expect("read");
    assert_eq!(
        working, b"line one\nline two, B's version\n",
        "REQ-GIT-8: no conflict markers are left in the note"
    );
    assert!(!String::from_utf8_lossy(&working).contains("<<<<<<<"));
    assert_eq!(vb.conflicts().expect("conflicts"), [vp("n.md")]);
    assert!(
        vb.status()
            .expect("status")
            .iter()
            .any(|s| s.path == vp("n.md") && s.state == FileState::Conflicted)
    );
    let sides = vb.conflict_sides(&vp("n.md")).expect("sides");
    assert_eq!(sides.base.as_deref(), Some(&b"line one\nline two\n"[..]));
    assert_eq!(sides.ours, b"line one\nline two, B's version\n");
    assert_eq!(sides.theirs, b"line one\nline two, A's version\n");
    assert!(
        matches!(
            vb.sync(&sync_opts(SyncStrategy::Merge, true)),
            Err(VcsError::Unresolved)
        ),
        "no second sync on top of an unresolved merge"
    );

    vb.resolve_conflict(&vp("n.md"), b"line one\nline two, both versions\n")
        .expect("resolve");
    assert!(vb.conflicts().expect("conflicts").is_empty());
    let done = vb
        .complete_merge(Some("Merge A and B"), true)
        .expect("complete");
    assert!(done.pushed && done.conflicts.is_empty());
    assert_eq!(remote.main_tip(), git(b.path(), &["rev-parse", "HEAD"]));
    assert_eq!(
        git(remote.bare.path(), &["show", "main:n.md"]),
        "line one\nline two, both versions"
    );
    assert_eq!(
        git(b.path(), &["rev-list", "--parents", "-n", "1", "HEAD"])
            .split(' ')
            .count(),
        3
    );
}

#[test]
fn req_git_9_git_s_standard_error_is_kept_for_the_log_panel() {
    let dir = repo_with(&[("n.md", "x\n")]);
    let mut v = open(dir.path());
    let bad = SyncOptions {
        remote: "nowhere".to_string(),
        strategy: SyncStrategy::FastForwardOnly,
        push: false,
    };
    match v.sync(&bad) {
        Err(VcsError::Git(message)) => assert!(!message.is_empty()),
        other => panic!(
            "syncing with a remote that does not exist must fail with git's message: {other:?}"
        ),
    }
    let log = v.git_log();
    assert!(!log.is_empty(), "REQ-GIT-9: what git said is visible");
    assert!(log.iter().any(|l| l.contains("nowhere")), "{log:?}");
}

#[test]
fn req_git_10_without_the_git_binary_local_features_still_work() {
    // AC-GIT-3.
    let dir = repo_with(&[("n.md", "x\n")]);
    let no_git = VcsOptions {
        device: "laptop".to_string(),
        git_binary: Some(PathBuf::from("/nonexistent/path/to/git")),
        cache_dir: cache_dir(),
    };
    let mut v = match detect(dir.path(), &no_git) {
        Ok(Some(v)) => v,
        other => panic!("opening must work without the binary: {:?}", other.err()),
    };
    assert_eq!(v.info().git_binary, None);
    dir.write("n.md", b"edited\n").expect("write");
    assert!(
        snap(v.as_mut(), SnapshotTrigger::Idle).created,
        "the local runner finds git on PATH (D185)"
    );
    assert!(
        v.checkpoint(Some("local commit"), None).is_ok(),
        "checkpoints use the hardened local CLI (D185)"
    );
    assert!(v.status().is_ok() && v.note_history(&vp("n.md")).is_ok());
    match v.sync(&sync_opts(SyncStrategy::Merge, true)) {
        Err(VcsError::GitBinaryMissing(hint)) => {
            assert!(!hint.is_empty(), "the message says what to install")
        }
        other => panic!("sync needs the binary: {other:?}"),
    }
    let target = TempDir::new("clone-no-git").expect("temp dir");
    assert!(matches!(
        clone_repo("/nowhere", &target.path().join("x"), &no_git),
        Err(VcsError::GitBinaryMissing(_))
    ));
}

// ---- REQ-GIT-11, REQ-GIT-12 ------------------------------------------------------------------------------------

#[test]
fn req_git_11_status_and_divergence() {
    let (_remote, a, _b) = two_clones();
    let mut v = open(a.path());
    assert_eq!(
        v.divergence().expect("divergence"),
        Some(regolith_markdown_vcs::Divergence {
            ahead: 0,
            behind: 0
        })
    );
    a.write("n.md", b"changed\n").expect("write");
    a.write("new.md", b"new\n").expect("write");
    std::fs::remove_file(a.path().join("other.md")).expect("remove");
    let status = v.status().expect("status");
    let state_of = |p: &str| status.iter().find(|s| s.path == vp(p)).map(|s| s.state);
    assert_eq!(state_of("n.md"), Some(FileState::Modified));
    assert_eq!(state_of("new.md"), Some(FileState::Untracked));
    assert_eq!(state_of("other.md"), Some(FileState::Deleted));
    v.checkpoint(Some("local"), None).expect("checkpoint");
    assert_eq!(
        v.divergence()
            .expect("divergence")
            .map(|d| (d.ahead, d.behind)),
        Some((1, 0))
    );
    let seed = TempDir::new("seed2").expect("temp dir");
    git(
        seed.path(),
        &[
            "clone",
            "-q",
            &git(a.path(), &["config", "remote.origin.url"]),
            ".",
        ],
    );
    configure(seed.path());
    seed.write("remote-only.md", b"r\n").expect("write");
    git(seed.path(), &["add", "-A"]);
    git(seed.path(), &["commit", "-q", "-m", "remote change"]);
    git(seed.path(), &["push", "-q", "origin", "main"]);
    git(a.path(), &["fetch", "-q"]);
    assert_eq!(
        v.divergence()
            .expect("divergence")
            .map(|d| (d.ahead, d.behind)),
        Some((1, 1))
    );
    let lone = repo_with(&[("n.md", "x\n")]);
    assert_eq!(
        open(lone.path()).divergence().expect("divergence"),
        None,
        "no upstream, no divergence"
    );
}

#[test]
fn req_git_12_the_snapshot_ref_is_pushed_only_on_request() {
    let (remote, a, _b) = two_clones();
    let mut v = open(a.path());
    a.write("n.md", b"edited\n").expect("write");
    snap(v.as_mut(), SnapshotTrigger::Idle);
    v.sync(&sync_opts(SyncStrategy::FastForwardOnly, true))
        .expect("sync");
    assert_eq!(
        git(remote.bare.path(), &["for-each-ref", "refs/regolith"]),
        ""
    );
    v.push_snapshots("origin").expect("push snapshots");
    assert!(
        git(remote.bare.path(), &["for-each-ref", "refs/regolith"]).contains(HIDDEN_REF),
        "now it is there"
    );
    assert_eq!(
        git(remote.bare.path(), &["branch", "--list"]),
        "* main",
        "and it is still not a branch"
    );
}

// ---- REQ-GIT-9: authentication is git's own ------------------------------------------------------------

#[test]
fn req_git_9_credentials_are_never_stored_or_prompted_for_by_regolith() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut code = String::new();
    for entry in std::fs::read_dir(&src).expect("src folder").flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "rs") {
            for line in std::fs::read_to_string(&path).expect("source").lines() {
                if !line.trim_start().starts_with("//") {
                    code.push_str(&line.to_lowercase());
                    code.push('\n');
                }
            }
        }
    }
    for word in [
        "credential",
        "askpass",
        "password",
        "passphrase",
        "keyring",
        "ssh_auth_sock",
    ] {
        assert!(
            !code.contains(word),
            "the vcs crate must not handle `{word}`: git does"
        );
    }
    // Git is told not to ask on a terminal Regolith cannot answer, so a missing credential is git's own
    // error text in the log panel instead of a hang.
    assert!(
        code.contains("git_terminal_prompt"),
        "prompts are switched off"
    );
}

// ---- REQ-ED-9: git status at 10k files (0.2.36, benchmark) -----------------------------------------

/// Benchmark: a repository with 10,000 committed notes and one change; times `status()`. Run with
/// `REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-vcs --test acceptance req_ed_9_git_status -- --nocapture`.
/// It prints and skips otherwise. The limit is the `git_status_10k` budget of 7.5 (300 ms).
#[test]
fn req_ed_9_git_status_at_10k_files_is_within_budget() {
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!(
            "REQ-ED-9 git status benchmark skipped: set REGOLITH_BENCH=1 and run in release mode"
        );
        return;
    }
    let dir = TempDir::new("vcs-bench").expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    configure(dir.path());
    for i in 0..10_000u32 {
        let sub = dir.path().join(format!("d{:03}", i % 100));
        std::fs::create_dir_all(&sub).expect("a folder");
        std::fs::write(
            sub.join(format!("n{i:05}.md")),
            format!("# Note {i}\n\nBody {i}\n"),
        )
        .expect("a note");
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "bench"]);
    std::fs::write(dir.path().join("d000").join("n00000.md"), "changed\n").expect("the change");

    let vcs = regolith_markdown_vcs::detect(dir.path(), &options())
        .expect("detect runs")
        .expect("the folder is a repository");
    let started = std::time::Instant::now();
    let status = vcs.status().expect("status runs");
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let limit = regolith_markdown_app_model::budget("git_status_10k")
        .expect("the budget is in the table")
        .limit;
    println!("git status over 10k files: {ms:.1} ms (budget {limit:.0} ms)");
    assert!(!status.is_empty(), "the change shows in status");
    assert!(
        regolith_markdown_app_model::within_budget("git_status_10k", ms) == Some(true),
        "git status took {ms:.1} ms, over the {limit:.0} ms budget"
    );
}

// ---- D268 §8.5: the read-only diff the timeline reads ------------------------------------------

/// D268 §8.5: the timeline's hover text is the notes changed between adjacent versions. The read is
/// `diff-tree --name-only`, has no side effects, and the oldest version is read against the empty
/// tree so a first version still names what it added.
#[test]
fn req_git_6_changed_between_lists_the_notes_a_version_touched() {
    let dir = repo_with(&[("a.md", "a\n"), ("b.md", "b\n")]);
    let mut v = open(dir.path());
    let first = v.info().head.clone().expect("the base commit");
    dir.write("a.md", b"a2\n").expect("write");
    let second = v
        .checkpoint(Some("second version"), None)
        .expect("checkpoint");

    assert_eq!(
        v.changed_between(Some(&first), &second)
            .expect("the changed notes"),
        vec![vp("a.md")],
        "only the note the version changed"
    );
    assert_eq!(
        v.changed_between(None, &first).expect("the root's notes"),
        vec![vp("a.md"), vp("b.md")],
        "the oldest version is read against the empty tree"
    );
    assert_eq!(
        v.changed_between(Some(&second), &second)
            .expect("a pair with itself"),
        Vec::<VaultPath>::new(),
        "no change is an empty list, not an error"
    );
}

// ---- D268 §13: a version never overwrites a branch moved underneath it -------------------------

/// D268 §13: the version is written with `update-ref HEAD <new> <expected>`; if the branch moves
/// while the app prepares the commit, the update fails, the error is reported, and the branch is
/// left exactly where the other writer put it. A git wrapper moves the branch on the first
/// `update-ref HEAD`, which is the compare-and-swap attempt.
#[cfg(unix)]
#[test]
fn req_git_5_a_version_does_not_overwrite_a_moved_branch() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repo_with(&[("n.md", "base\n")]);
    let marker = TempDir::new("moved-branch").expect("temp dir");
    let flag = marker.path().join("moved");
    let real = String::from_utf8(
        Command::new("sh")
            .arg("-c")
            .arg("command -v git")
            .output()
            .expect("a shell to find git")
            .stdout,
    )
    .expect("UTF-8 path")
    .trim()
    .to_string();
    let repo = dir.path().to_str().expect("UTF-8 repo").to_owned();
    // A POSIX shell wrapper: on the first `update-ref HEAD`, move the branch to a new commit on
    // the current tree, then let git run the original compare-and-swap, which must now fail. The
    // runner puts `-c setting` pairs before the subcommand, so skip them to find it.
    let script = format!(
        "#!/bin/sh\n\
         REAL='{real}'\n\
         REPO='{repo}'\n\
         FLAG='{flag}'\n\
         expect=\n\
         cmd=\n\
         name=\n\
         for arg in \"$@\"; do\n\
           if [ -n \"$expect\" ]; then expect=; continue; fi\n\
           if [ -z \"$cmd\" ]; then\n\
             if [ \"$arg\" = \"-c\" ]; then expect=1; else cmd=\"$arg\"; fi\n\
           elif [ -z \"$name\" ]; then\n\
             name=\"$arg\"\n\
             break\n\
           fi\n\
         done\n\
         if [ \"$cmd\" = \"update-ref\" ] && [ \"$name\" = \"HEAD\" ] && [ ! -e \"$FLAG\" ]; then\n\
           : > \"$FLAG\"\n\
           tree=$(\"$REAL\" -C \"$REPO\" rev-parse 'HEAD^{{tree}}') || exit 1\n\
           moved=$(\"$REAL\" -C \"$REPO\" commit-tree \"$tree\" -p HEAD -m 'moved underneath') || exit 1\n\
           \"$REAL\" -C \"$REPO\" update-ref HEAD \"$moved\" || exit 1\n\
         fi\n\
         exec \"$REAL\" \"$@\"\n",
        flag = flag.to_str().expect("UTF-8 flag")
    );
    let wrapper = marker
        .write("git-wrapper", script.as_bytes())
        .expect("write the wrapper");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
        .expect("make the wrapper executable");
    let options = VcsOptions {
        device: "laptop".to_string(),
        git_binary: Some(wrapper),
        cache_dir: cache_dir(),
    };
    let mut v = match detect_with_retry(dir.path(), &options) {
        Ok(Some(v)) => v,
        Ok(None) => panic!("the folder is a repository"),
        Err(e) => panic!("detect: {e:?}"),
    };
    dir.write("n.md", b"next\n").expect("write");

    let result = v.checkpoint(Some("must not overwrite"), None);
    assert!(
        matches!(result, Err(VcsError::Git(_))),
        "the moved branch must refuse the version: {result:?}"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "moved underneath",
        "the branch holds the other writer's commit, not the version"
    );
    assert_eq!(
        git(dir.path(), &["status", "--porcelain", "--", "n.md"]),
        "M n.md",
        "the failed version left the working tree alone"
    );
    assert!(flag.exists(), "the wrapper did move the branch");
}

/// D3: an external `git checkout <oid>` after open detaches HEAD at the *same* commit the
/// compare-and-swap expects, so the CAS alone would happily advance the detached HEAD and
/// leave the branch behind. `checkpoint` refreshes the detached state immediately before
/// `update_ref` and refuses; the branch and the working tree are left alone.
#[test]
fn req_git_5_a_checkpoint_refuses_a_detached_head_at_the_same_commit() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let oid = git(dir.path(), &["rev-parse", "HEAD"]);
    let branch = git(dir.path(), &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(branch, "main");
    git(dir.path(), &["checkout", "-q", &oid]);
    assert!(
        !git_raw(dir.path(), &["symbolic-ref", "-q", "HEAD"])
            .status
            .success(),
        "HEAD really is detached now"
    );
    dir.write("n.md", b"next\n").expect("write");

    let result = v.checkpoint(Some("must not land on a detached HEAD"), None);
    assert!(
        matches!(result, Err(VcsError::Git(ref message)) if message.contains("detached")),
        "the detached HEAD must refuse the version: {result:?}"
    );
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        oid,
        "the detached HEAD did not advance"
    );
    assert_eq!(
        git(dir.path(), &["rev-parse", &branch]),
        oid,
        "the branch was left where it was, not left behind by a detached commit"
    );
    assert_eq!(
        git(dir.path(), &["status", "--porcelain", "--", "n.md"]),
        "M n.md",
        "the failed version left the working tree alone"
    );
}

/// D9: commit ids are accepted at `file_at` / `changed_between` / `restore_content` only as
/// 40 or 64 lowercase hex. Short ids, rev expressions, uppercase, wrong lengths and
/// leading-dash option spellings are refused before git sees them; a full-length hex id
/// still works (and an unknown one is still git's "unknown commit", a different refusal).
#[test]
fn req_git_6_commit_ids_must_be_full_lowercase_hex_at_the_entry_points() {
    let dir = repo_with(&[("n.md", "base\n")]);
    let mut v = open(dir.path());
    let head = CommitId(git(dir.path(), &["rev-parse", "HEAD"]));
    assert_eq!(head.0.len(), 40);

    for bad in [
        "ab".to_string(),
        "HEAD".to_string(),
        head.0[..39].to_string(),
        format!("{}0", head.0),
        "A".repeat(40),
        format!("-{}", &head.0[..39]),
        "--help".to_string(),
        format!("{}:n.md", head.0),
    ] {
        let bad_id = CommitId(bad.clone());
        assert!(
            matches!(
                v.file_at(&bad_id, &vp("n.md")),
                Err(VcsError::OfflinePolicyRefusal(_))
            ),
            "file_at must refuse {bad:?}"
        );
        assert!(
            matches!(
                v.changed_between(None, &bad_id),
                Err(VcsError::OfflinePolicyRefusal(_))
            ),
            "changed_between must refuse {bad:?} as the target"
        );
        assert!(
            matches!(
                v.changed_between(Some(&bad_id), &head),
                Err(VcsError::OfflinePolicyRefusal(_))
            ),
            "changed_between must refuse {bad:?} as the source"
        );
        assert!(
            matches!(
                v.restore_content(&bad_id, &vp("n.md")),
                Err(VcsError::OfflinePolicyRefusal(_))
            ),
            "restore_content must refuse {bad:?}"
        );
    }

    // A valid full hex id still resolves, lists changes, and restores.
    assert_eq!(
        v.file_at(&head, &vp("n.md"))
            .expect("file at head")
            .as_deref(),
        Some(&b"base\n"[..])
    );
    assert_eq!(
        v.changed_between(None, &head).expect("root changes"),
        vec![vp("n.md")]
    );
    assert_eq!(
        v.restore_content(&head, &vp("n.md")).expect("restore"),
        b"base\n"
    );
    // Full hex that simply is not a commit here is git's unknown-commit refusal, not the fence.
    let unknown = CommitId("0".repeat(40));
    assert!(
        matches!(v.file_at(&unknown, &vp("n.md")), Err(VcsError::Git(_))),
        "an unknown full hex id reaches git and fails there"
    );
    // 64 hex (the SHA-256 object format) is accepted by the fence too: likewise unknown here.
    let unknown256 = CommitId("0".repeat(64));
    assert!(
        matches!(v.file_at(&unknown256, &vp("n.md")), Err(VcsError::Git(_))),
        "a 64-hex id is accepted by the fence"
    );
}
