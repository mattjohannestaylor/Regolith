//! Acceptance tests for `workspace` (task G0-6), written from the specification: REQ-WIN-1 to 10,
//! REQ-DAILY-1 to 3, REQ-TPL-1, 3 and 4, the session-level parts of REQ-VLT-5 and REQ-VLT-7,
//! and the criteria AC-WIN-1 to 6 and AC-DAILY-1.
//!
//! `new_workspace`, `merge3`, `acquire_instance`, `endpoint_name` and the layout functions are
//! `todo!()` until Gate 1 task B8, so every test here fails until then and must pass unedited
//! afterwards. Every test calls an entry point first. The tests write only inside temporary
//! directories. Tests that need git build real repositories with the real `git` binary (as the `vcs`
//! tests do) and give each repository a local identity.
//!
//! Where the specification is silent, the expectation is marked `[A]` and listed in
//! `docs/code_documentation/interfaces/workspace.md`. AC-WIN-3 (memory with 1, 2 and 5 windows) is a
//! benchmark and stays pending in `acceptance_pending.rs`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::{UnixListener as TestListener, UnixStream as TestStream};
#[cfg(windows)]
use uds_windows::{UnixListener as TestListener, UnixStream as TestStream};

use regolith_markdown_editor_core::{OpenError, Origin, Selection, Transaction};
use regolith_markdown_index::{Field, IndexOptions, SearchOptions, open_index, parse_query};
use regolith_markdown_testkit::tempdir::{TempDir, scratch_root, tree_digest};
use regolith_markdown_vault_core::{
    CivilDate, CivilDateTime, DailySettings, DayDirection, VaultError, VaultPath,
};
use regolith_markdown_vcs::{CommitId, SnapshotTrigger, VcsError};
use regolith_markdown_workspace::{
    BulkKind, CalloutFold, Clock, ConflictChoice, DocumentId, EventSeq, Geometry, HistoryOptions,
    Instance, InstanceOptions, LaunchRequest, Merge3, NoteFolds, OpenedWindow, PaneLayout,
    PaneNode, RecentVault, RepositoryChoice, SaveResult, Session, SessionEvent, SessionId,
    SessionOptions, SplitDirection, TabLayout, UnsavedChoice, VaultLayout, VersionTrigger,
    ViewClosed, ViewId, WindowClosed, WindowId, WindowLayout, Workspace, WorkspaceError,
    WorkspaceOptions, acquire_instance, endpoint_name, layout_from_toml, layout_to_toml, merge3,
    new_workspace,
};

// ---- helpers ---------------------------------------------------------------------------------------

struct TestClock(Mutex<CivilDateTime>);

impl Clock for TestClock {
    fn now(&self) -> CivilDateTime {
        *self.0.lock().expect("clock lock")
    }
}

fn dt(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> CivilDateTime {
    dt_s(year, month, day, hour, minute, 0)
}

/// `dt` with a second, for the tests that drive the save throttle (D284).
fn dt_s(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> CivilDateTime {
    CivilDateTime {
        date: CivilDate { year, month, day },
        hour,
        minute,
        second,
    }
}

fn date(year: i32, month: u8, day: u8) -> CivilDate {
    CivilDate { year, month, day }
}

struct Env {
    state: TempDir,
    cache: TempDir,
    clock: Arc<TestClock>,
    ws: Box<dyn Workspace>,
}

/// A workspace whose state/cache directories and clock are the test's own. Calls the entry point first.
fn env() -> Env {
    let state = TempDir::new("ws-state").expect("temp dir");
    let cache = TempDir::new("ws-cache").expect("temp dir");
    let clock = Arc::new(TestClock(Mutex::new(dt(2026, 10, 15, 9, 30))));
    let options = WorkspaceOptions {
        state_dir: state.path().to_path_buf(),
        cache_dir: cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: clock.clone(),
        device: "test".to_string(),
    };
    let ws = new_workspace(options).expect("a workspace");
    Env {
        state,
        cache,
        clock,
        ws,
    }
}

fn vp(path: &str) -> VaultPath {
    VaultPath::new(path).expect("a valid vault path")
}

fn vault_with(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new("vault").expect("temp dir");
    for (path, content) in files {
        dir.write(path, content.as_bytes())
            .expect("write a fixture file");
    }
    dir
}

fn open(env: &mut Env, dir: &TempDir) -> OpenedWindow {
    env.ws
        .open_vault(dir.path(), &SessionOptions::default())
        .expect("open the vault")
}

fn sess(ws: &mut dyn Workspace, id: SessionId) -> &mut dyn Session {
    ws.session_mut(id).expect("the session is open")
}

/// Insert `text` at byte offset `at` in `view`, as an undo step of its own (not coalesced with typing).
fn insert(s: &mut dyn Session, view: ViewId, at: usize, text: &str) {
    let tx = Transaction::single(at..at, text, Selection::caret(at), Origin::Command);
    s.apply(view, tx).expect("the edit applies");
}

fn text_of(s: &dyn Session, view: ViewId) -> String {
    let doc = s.document_of(view).expect("the view shows a document");
    s.editor(doc).expect("the document is open").text()
}

/// A VCS refusal must not change ordinary editing, undo/redo or saving.
fn assert_local_editing_survives(
    s: &mut dyn Session,
    view: ViewId,
    doc: DocumentId,
    dir: &TempDir,
) {
    insert(s, view, 0, "still editable ");
    assert_eq!(text_of(&*s, view), "still editable draft one\n");
    assert!(s.undo(view).expect("undo").is_some());
    assert_eq!(text_of(&*s, view), "draft one\n");
    assert!(s.redo(view).expect("redo").is_some());
    assert_eq!(text_of(&*s, view), "still editable draft one\n");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(
        dir.read("a.md").expect("read"),
        b"still editable draft one\n"
    );
    assert!(events(&*s).contains(&SessionEvent::DocumentSaved(doc)));
}

fn events(s: &dyn Session) -> Vec<SessionEvent> {
    s.events_after(EventSeq(0))
        .into_iter()
        .map(|(_, e)| e)
        .collect()
}

/// Poll the session until `done` holds, for at most five seconds.
fn pump_until(s: &mut dyn Session, what: &str, done: impl Fn(&dyn Session) -> bool) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        s.pump();
        if done(&*s) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for: {what}");
}

#[test]
fn req_vlt_10_pump_paths_applies_external_changes_without_a_full_scan() {
    let mut e = env();
    let dir = vault_with(&[("one.md", "alpha\n")]);
    let opened = open(&mut e, &dir);
    let sid = opened.session;
    let before = sess(&mut *e.ws, sid).index().file_count();
    let cursor = sess(&mut *e.ws, sid)
        .events_after(EventSeq::default())
        .last()
        .map(|(seq, _)| *seq)
        .unwrap_or_default();

    dir.write("two.md", b"# Two\n\nA zeppelin appears here.\n")
        .expect("a file created outside the app");
    // D191: no `pump()` call — an OS notification hands the path straight to the session.
    let count = sess(&mut *e.ws, sid).pump_paths(&[
        ("two.md".to_string(), false),
        (".git/config".to_string(), false),
        // TREE-1: the app writes `.regolith/state.toml` while it runs, and a live event has no
        // walker to skip the folder. It must be ignored here too, or the folder enters the tree.
        (".regolith/state.toml".to_string(), false),
        (".hidden-folder/b.md".to_string(), false),
    ]);
    assert_eq!(count, 1, "ignored paths are not published");
    let session = sess(&mut *e.ws, sid);
    assert_eq!(session.index().file_count(), before + 1);
    let hits = session
        .index()
        .search(&parse_query("zeppelin"), &SearchOptions::default())
        .expect("search");
    assert_eq!(hits.len(), 1, "the new note is indexed from its path");
    let events = session.events_after(cursor);
    assert!(
        events
            .iter()
            .any(|(_, ev)| *ev == SessionEvent::FileChanged(vp("two.md"))),
        "the window is told about the change"
    );
    assert!(
        !events
            .iter()
            .any(|(_, ev)| *ev == SessionEvent::FileChanged(vp(".git/config"))),
        "the vault's ignored paths stay out of the event stream"
    );
    assert!(
        !events
            .iter()
            .any(|(_, ev)| *ev == SessionEvent::FileChanged(vp(".regolith/state.toml"))),
        "a live event in a dot-folder is ignored like the walker ignores it"
    );
    // The 30 s safety poll may repeat the event (the vault's own snapshot is older), but it must
    // not change the index or duplicate a note.
    let _ = sess(&mut *e.ws, sid).pump();
    assert_eq!(sess(&mut *e.ws, sid).index().file_count(), before + 1);
}

fn empty_config() -> PathBuf {
    let base = scratch_root();
    let _ = std::fs::create_dir_all(&base);
    let path = base.join("regolith-empty-gitconfig");
    let _ = std::fs::write(&path, b"");
    path
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", empty_config())
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .expect("the git binary must be installed to run these tests");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A vault that is a git repository with one commit holding `files`.
/// A vault with a repository of its own, in which the person has said yes to version history (owner, 2026-12-22, D360:
/// without that answer Regolith does not use a repository that was there).
fn git_vault(files: &[(&str, &str)]) -> TempDir {
    let dir = unanswered_git_vault(files);
    answer_yes(&dir);
    dir
}

fn answer_yes(dir: &TempDir) {
    dir.write(
        ".regolith/history.toml",
        b"asked = true\ndeclined = false\nlast_thinned_secs = 0\n",
    )
    .expect("the answer");
}

fn unanswered_git_vault(files: &[(&str, &str)]) -> TempDir {
    let dir = vault_with(files);
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Test User"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);
    dir
}

/// Make an already-open repository violate the offline policy before its next VCS command.
fn make_git_unsafe(dir: &TempDir) {
    git(
        dir.path(),
        &["config", "filter.marker.clean", "program-that-must-not-run"],
    );
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
}

// ---- REQ-WIN-1, REQ-WIN-10, REQ-WIN-4: one session per vault -----------------------------------

#[test]
fn req_win_1_a_second_window_on_an_open_vault_shares_the_session() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let first = open(&mut e, &dir);
    assert!(
        first.created_session,
        "the first window creates the session"
    );
    // A second spelling of the same directory is the same vault.
    let spelled = dir.path().join(".").join("");
    let second =
        e.ws.open_vault(&spelled, &SessionOptions::default())
            .expect("open again");
    assert!(!second.created_session);
    assert_eq!(second.session, first.session);
    assert_ne!(second.window, first.window);
    assert_eq!(e.ws.stats().sessions, 1);
    assert_eq!(e.ws.stats().watchers, 1, "no second watcher (AC-WIN-2)");
    assert_eq!(e.ws.stats().indexes, 1, "no second index (AC-WIN-2)");
    assert_eq!(e.ws.stats().windows, 2);
    assert_eq!(e.ws.session_of(second.window), Some(first.session));
}

#[test]
fn req_win_1_closing_the_last_window_releases_the_session() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w1 = open(&mut e, &dir);
    let w2 = open(&mut e, &dir);
    assert_eq!(
        e.ws.close_window(w1.window, None),
        Ok(WindowClosed::Closed {
            session_released: false
        })
    );
    assert_eq!(
        e.ws.stats().watchers,
        1,
        "the session lives while a window is open"
    );
    assert_eq!(
        e.ws.close_window(w2.window, None),
        Ok(WindowClosed::Closed {
            session_released: true
        })
    );
    let stats = e.ws.stats();
    assert_eq!(
        (stats.sessions, stats.windows, stats.watchers, stats.indexes),
        (0, 0, 0, 0)
    );
    assert!(e.ws.session(w1.session).is_none());
    let again = open(&mut e, &dir);
    assert!(again.created_session);
    assert_ne!(again.session, w1.session, "identifiers are never reused");
}

#[test]
fn req_win_4_handle_launch_focuses_or_opens_a_window_without_a_second_session() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let canonical = std::fs::canonicalize(dir.path()).expect("canonical path");
    let first = open(&mut e, &dir);
    let focus =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical.clone()),
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &HistoryOptions::default(),
        )
        .expect("launch");
    assert!(focus.focused_existing && !focus.created_session);
    assert_eq!((focus.session, focus.window), (first.session, first.window));
    assert_eq!(e.ws.stats().windows, 1);
    let another =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical),
                new_window: true,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &HistoryOptions::default(),
        )
        .expect("launch");
    assert!(!another.focused_existing && !another.created_session);
    assert_eq!(another.session, first.session);
    assert_ne!(another.window, first.window);
    let stats = e.ws.stats();
    assert_eq!(
        (stats.sessions, stats.windows, stats.watchers, stats.indexes),
        (1, 2, 1, 1)
    );
}

#[test]
fn req_win_4_a_launch_for_a_closed_vault_opens_it() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let canonical = std::fs::canonicalize(dir.path()).expect("canonical path");
    let out =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical),
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &HistoryOptions::default(),
        )
        .expect("launch");
    assert!(out.created_session && !out.focused_existing);
    assert_eq!(e.ws.stats().sessions, 1);
}

#[test]
fn req_win_4_a_second_launch_creates_a_session_with_the_global_history_preferences() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "alpha\n")]);
    let canonical = std::fs::canonicalize(dir.path()).expect("canonical path");
    // The global preference is "Don't use git": compiled-in defaults (enabled, Create) would
    // adopt this vault's repository, so a session created by the launch must not.
    let refused = HistoryOptions {
        repository: RepositoryChoice::None,
        ..HistoryOptions::default()
    };
    let out =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical),
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &refused,
        )
        .expect("launch");
    assert!(out.created_session && !out.focused_existing);
    let s = sess(&mut *e.ws, out.session);
    assert!(!s.has_vcs(), "a refused repository is not adopted");
    assert_eq!(
        s.history_state(),
        regolith_markdown_workspace::HistoryState::Off
    );
    let refusal = s.pin_version(None).expect_err("no service can pin");
    assert!(
        format!("{refusal:?}").contains("Version history is not running for this vault"),
        "{refusal:?}"
    );
}

#[test]
fn req_win_4_a_second_launch_applies_the_global_history_preferences_to_an_existing_session() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let canonical = std::fs::canonicalize(dir.path()).expect("canonical path");
    // Defaults open the bare vault with history on but no repository yet: it would ask.
    let first = open(&mut e, &dir);
    {
        let s = sess(&mut *e.ws, first.session);
        assert_eq!(
            s.history_state(),
            regolith_markdown_workspace::HistoryState::NeedsAsk
        );
    }
    // Focusing the existing window applies the global "off" preference to its session.
    let off = HistoryOptions {
        enabled: false,
        ..HistoryOptions::default()
    };
    let focus =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical.clone()),
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &off,
        )
        .expect("launch");
    assert!(focus.focused_existing && !focus.created_session);
    {
        let s = sess(&mut *e.ws, first.session);
        assert_eq!(
            s.history_state(),
            regolith_markdown_workspace::HistoryState::Off
        );
        let refusal = s.pin_version(None).expect_err("history is off");
        assert!(
            format!("{refusal:?}").contains("Version history is off for this vault"),
            "{refusal:?}"
        );
    }
    // A new window on the same session applies the preferences the other way: the global
    // "on / Create here" turns history on (the Settings-handler semantics).
    let another =
        e.ws.handle_launch(
            &LaunchRequest {
                vault: Some(canonical),
                new_window: true,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
            &HistoryOptions::default(),
        )
        .expect("launch");
    assert!(!another.focused_existing && !another.created_session);
    assert_eq!(e.ws.stats().windows, 2);
    let s = sess(&mut *e.ws, first.session);
    assert_eq!(
        s.history_state(),
        regolith_markdown_workspace::HistoryState::On
    );
    assert!(
        s.has_vcs(),
        "the repository was created under the new window"
    );
}

#[test]
fn req_win_12_a_loose_file_creates_no_session_and_no_folder() {
    let mut e = env();
    let dir = vault_with(&[("one-off.md", "# One-off\n")]);
    let loose = dir.path().join("one-off.md");
    let before_digest = tree_digest(dir.path()).expect("digest");
    let before_sessions = e.ws.sessions().len();
    let before_recent = e.ws.recent_vaults().len();
    let refused = e.ws.handle_launch(
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: true,
            files: vec![loose],
            test_vault: false,
        },
        &HistoryOptions::default(),
    );
    assert!(
        matches!(refused, Err(WorkspaceError::InvalidSetting(_))),
        "a loose file must be refused by the workspace: {refused:?}"
    );
    assert_eq!(e.ws.sessions().len(), before_sessions);
    assert_eq!(e.ws.recent_vaults().len(), before_recent);
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before_digest,
        "no .regolith folder was written beside the loose file"
    );
}

#[test]
fn req_vault_15_the_workspace_refuses_an_unresolved_built_in_test_vault() {
    // Owner bug fix, 2026-12-24: the window resolves `--test-vault` to an embedded temporary copy
    // before calling the workspace. An unresolved request must never open a nonexistent path.
    let mut e = env();
    let before_sessions = e.ws.sessions().len();
    let before_recent = e.ws.recent_vaults().len();
    let refused = e.ws.handle_launch(
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: true,
        },
        &HistoryOptions::default(),
    );
    assert!(
        matches!(refused, Err(WorkspaceError::InvalidSetting(_))),
        "an unresolved test-vault request must be refused by the workspace: {refused:?}"
    );
    assert_eq!(e.ws.sessions().len(), before_sessions);
    assert_eq!(e.ws.recent_vaults().len(), before_recent);
}

#[test]
fn req_win_4_the_endpoint_name_is_stable_short_and_per_user() {
    let a = endpoint_name("alice");
    assert_eq!(a, endpoint_name("alice"), "deterministic");
    assert_ne!(a, endpoint_name("bob"), "one endpoint per user");
    assert!(
        !a.contains('/') && !a.contains('\\') && !a.contains('\0'),
        "no path separators: {a}"
    );
    assert!(
        !a.is_empty() && a.len() <= 80,
        "short enough for a socket path: {a}"
    );
}

/// A runtime directory is private to its user, as the system's own is: the lock file in it holds the secret that lets a
/// program send the running instance a request, and the instance refuses a directory other users can open. `TempDir`
/// makes the usual mode (0755), so a test that locks in it makes it private first. Nothing to do where there are no modes.
fn make_private(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .expect("make the directory private");
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

#[test]
fn req_win_4_a_second_launch_is_handed_to_the_running_instance() {
    let runtime = TempDir::new("runtime").expect("temp dir");
    make_private(runtime.path());
    let vault = vault_with(&[("a.md", "alpha\n")]);
    let before = tree_digest(vault.path()).expect("digest");
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let canonical = std::fs::canonicalize(vault.path()).expect("canonical path");
    let first = LaunchRequest {
        vault: Some(canonical.clone()),
        new_window: false,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let mut primary = match acquire_instance(&options, &first).expect("acquire") {
        Instance::Primary(p) => p,
        Instance::Forwarded => panic!("nothing was running, so the first launch is the instance"),
    };
    let lock = runtime
        .path()
        .join(format!("{}.lock", endpoint_name("alice")));
    let lock_text = std::fs::read_to_string(&lock).expect("read the local endpoint marker");
    assert_eq!(
        lock_text.lines().next(),
        Some("local"),
        "single-instance handoff is local IPC, not TCP: {lock_text:?}"
    );
    assert_eq!(
        lock_text.lines().nth(1).map(str::len),
        Some(32),
        "the secret stays on line 2: {lock_text:?}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let socket = lock.with_extension("sock");
        assert!(
            std::fs::metadata(&socket)
                .expect("local socket exists")
                .file_type()
                .is_socket(),
            "the handoff endpoint is a Unix-domain socket"
        );
    }
    let second = LaunchRequest {
        vault: Some(canonical),
        new_window: true,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let (sender, receiver) = mpsc::channel();
    let mut received = Vec::new();
    std::thread::scope(|scope| {
        let options = options.clone();
        let second = second.clone();
        scope.spawn(move || {
            let outcome = acquire_instance(&options, &second).map(|instance| {
                assert!(
                    matches!(instance, Instance::Forwarded),
                    "an instance is running, so the second launch hands over its request"
                );
            });
            sender.send(outcome).expect("report the second launch");
        });
        let start = Instant::now();
        let outcome = loop {
            received.extend(primary.poll_requests());
            if let Ok(outcome) = receiver.try_recv() {
                break outcome;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the acknowledged handoff did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        outcome.expect("the second launch is forwarded");
    });
    assert_eq!(received, vec![second], "the request arrives intact");
    assert_eq!(
        tree_digest(vault.path()).expect("digest"),
        before,
        "no lock file in the vault (INV-NOWRITE)"
    );
}

#[test]
fn req_win_4_concurrent_first_launches_create_exactly_one_primary() {
    let runtime = TempDir::new("runtime-race").expect("temp dir");
    make_private(runtime.path());
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let request = LaunchRequest {
        vault: None,
        new_window: false,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    const LAUNCHES: usize = 6;
    let start = Arc::new(Barrier::new(LAUNCHES + 1));
    let release = Arc::new(Barrier::new(LAUNCHES + 1));
    let stop_polling = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..LAUNCHES {
            let options = options.clone();
            let request = request.clone();
            let start = Arc::clone(&start);
            let release = Arc::clone(&release);
            let stop_polling = Arc::clone(&stop_polling);
            let sender = sender.clone();
            scope.spawn(move || {
                start.wait();
                let mut instance = acquire_instance(&options, &request);
                let outcome = match &instance {
                    Ok(Instance::Primary(_)) => "primary".to_string(),
                    Ok(Instance::Forwarded) => "forwarded".to_string(),
                    Err(error) => format!("error: {error:?}"),
                };
                sender.send(outcome).expect("report outcome");
                // The winner must service acknowledgement reads while the other launches hand over.
                if matches!(instance, Ok(Instance::Primary(_))) {
                    while !stop_polling.load(Ordering::Acquire) {
                        if let Ok(Instance::Primary(primary)) = instance.as_mut() {
                            let _ = primary.poll_requests();
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                // Keep every primary alive until all launches have made their decision.
                release.wait();
                drop(instance);
            });
        }
        start.wait();
        let outcomes: Vec<_> = (0..LAUNCHES)
            .map(|_| {
                receiver
                    .recv_timeout(Duration::from_secs(10))
                    .expect("every launch decides")
            })
            .collect();
        stop_polling.store(true, Ordering::Release);
        release.wait();
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| *outcome == "primary")
                .count(),
            1,
            "one and only one launch owns the listener: {outcomes:?}"
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| *outcome == "forwarded")
                .count(),
            LAUNCHES - 1,
            "every other launch is handed to it: {outcomes:?}"
        );
    });
    let endpoint = endpoint_name("alice");
    assert!(!runtime.path().join(format!("{endpoint}.lock")).exists());
    assert!(!runtime.path().join(format!("{endpoint}.sock")).exists());
}

#[test]
fn req_win_4_a_rejected_token_is_not_reported_as_forwarded() {
    let runtime = TempDir::new("runtime-reject").expect("temp dir");
    make_private(runtime.path());
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let endpoint = endpoint_name("alice");
    let lock = runtime.path().join(format!("{endpoint}.lock"));
    let socket = lock.with_extension("sock");
    let lock_text = format!("local\n{}\n", "a".repeat(32));
    std::fs::write(&lock, &lock_text).expect("live lock");
    let listener = TestListener::bind(&socket).expect("live local listener");
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (mut stream, _) = listener.accept().expect("handoff connection");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("read timeout");
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while request.iter().filter(|&&b| b == b'\n').count() < 3 {
                assert_eq!(stream.read(&mut byte).expect("read request"), 1);
                request.push(byte[0]);
            }
            assert!(request.starts_with(format!("{}\n", "a".repeat(32)).as_bytes()));
            stream.write_all(b"reject\n").expect("reject handoff");
        });
        let error = match acquire_instance(
            &options,
            &LaunchRequest {
                vault: None,
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
        ) {
            Err(error) => error,
            Ok(_) => panic!("a rejected token must not be reported as forwarded"),
        };
        assert!(matches!(error, WorkspaceError::Ipc(_)), "{error:?}");
    });
    assert_eq!(std::fs::read_to_string(&lock).expect("lock"), lock_text);
    assert!(
        TestListener::bind(&socket).is_err(),
        "the rejected launch must not unlink the live endpoint"
    );
}

#[test]
fn req_win_4_malformed_and_unreadable_locks_fail_closed_without_unlinking_the_listener() {
    for unreadable in [false, true] {
        // REQ-WIN-4 / D186: leave room for the endpoint name under AF_UNIX's 107-byte limit even
        // when the shared temporary directory has a long path.
        let runtime =
            TempDir::new(if unreadable { "rt-lock" } else { "rt-bad" }).expect("temp dir");
        make_private(runtime.path());
        let options = InstanceOptions {
            runtime_dir: runtime.path().to_path_buf(),
            user: "alice".to_string(),
        };
        let request = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        let mut primary = match acquire_instance(&options, &request).expect("first primary") {
            Instance::Primary(primary) => primary,
            Instance::Forwarded => panic!("nothing was running"),
        };
        let endpoint = endpoint_name("alice");
        let lock = runtime.path().join(format!("{endpoint}.lock"));
        let socket = lock.with_extension("sock");
        let original = std::fs::read_to_string(&lock).expect("original lock");
        let token = original.lines().nth(1).expect("token").to_string();
        if unreadable {
            std::fs::remove_file(&lock).expect("remove readable lock");
            std::fs::create_dir(&lock).expect("unreadable lock representation");
            assert!(std::fs::metadata(&lock).expect("directory").is_dir());
        } else {
            std::fs::write(&lock, "not a local endpoint\n").expect("malformed lock");
            assert_eq!(
                std::fs::read_to_string(&lock).expect("malformed lock"),
                "not a local endpoint\n"
            );
        }
        let error = match acquire_instance(&options, &request) {
            Err(error) => error,
            Ok(_) => panic!("an invalid live lock must fail closed"),
        };
        assert!(matches!(error, WorkspaceError::Ipc(_)), "{error:?}");

        // Prove the original listener survived: its own token still receives an acknowledgement.
        let mut stream = TestStream::connect(&socket).expect("original listener still accepts");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("ack timeout");
        stream
            .write_all(format!("{token}\nnew_window=false\nvault=\n").as_bytes())
            .expect("probe request");
        assert_eq!(primary.poll_requests(), vec![request]);
        let mut ack = [0u8; 3];
        stream.read_exact(&mut ack).expect("acknowledgement");
        assert_eq!(&ack, b"ok\n");

        if unreadable {
            std::fs::remove_dir(&lock).expect("remove lock directory");
        }
        std::fs::write(&lock, original).expect("restore owned lock for cleanup");
        drop(primary);
        assert!(
            !socket.exists(),
            "the original primary cleans up its endpoint"
        );
    }
}

#[cfg(unix)]
#[test]
fn req_win_4_non_utf8_unix_vault_paths_round_trip_exactly() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let runtime = TempDir::new("runtime-raw-path").expect("temp dir");
    make_private(runtime.path());
    let vault = TempDir::new("vault-raw-path").expect("temp dir");
    let raw = vault
        .path()
        .join(OsString::from_vec(b"vault-\xff".to_vec()));
    std::fs::create_dir(&raw).expect("raw Unix directory");
    let raw = std::fs::canonicalize(&raw).expect("canonical raw path");
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let mut primary = match acquire_instance(
        &options,
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
    )
    .expect("primary")
    {
        Instance::Primary(primary) => primary,
        Instance::Forwarded => panic!("nothing was running"),
    };
    let request = LaunchRequest {
        vault: Some(raw.clone()),
        new_window: true,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let expected = request.clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::scope(|scope| {
        let options = options.clone();
        let request = request.clone();
        scope.spawn(move || {
            sender
                .send(acquire_instance(&options, &request).is_ok())
                .expect("report raw-path handoff");
        });
        let start = Instant::now();
        let mut received = Vec::new();
        loop {
            received.extend(primary.poll_requests());
            if let Ok(forwarded) = receiver.try_recv() {
                assert!(forwarded, "the raw-path handoff is acknowledged");
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "handoff timed out"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(received, vec![expected], "raw OsStr bytes survive the wire");
    });
}

#[test]
fn req_win_4_poll_requests_has_one_overall_deadline() {
    let runtime = TempDir::new("runtime-poll-deadline").expect("temp dir");
    make_private(runtime.path());
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let mut primary = match acquire_instance(
        &options,
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
    )
    .expect("primary")
    {
        Instance::Primary(primary) => primary,
        Instance::Forwarded => panic!("nothing was running"),
    };
    let lock = runtime
        .path()
        .join(format!("{}.lock", endpoint_name("alice")));
    let socket = lock.with_extension("sock");
    let token = std::fs::read_to_string(&lock)
        .expect("lock")
        .lines()
        .nth(1)
        .expect("token")
        .to_string();
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut stream = TestStream::connect(&socket).expect("connect slow client");
            stream
                .write_all(format!("{token}\n").as_bytes())
                .expect("token line");
            ready_tx.send(()).expect("client ready");
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(50));
                if stream.write_all(b"n").is_err() {
                    break;
                }
            }
        });
        ready_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("slow client connected");
        let start = Instant::now();
        let received = primary.poll_requests();
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "one slow client must not extend polling beyond the overall budget: {:?}",
            start.elapsed()
        );
        assert!(
            received.is_empty(),
            "an incomplete request is not delivered"
        );
    });
}

#[test]
fn req_win_4_a_stale_valid_lock_is_still_replaced() {
    let runtime = TempDir::new("runtime-stale-valid").expect("temp dir");
    make_private(runtime.path());
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let lock = runtime
        .path()
        .join(format!("{}.lock", endpoint_name("alice")));
    std::fs::write(&lock, format!("local\n{}\n", "b".repeat(32))).expect("stale valid lock");
    assert!(matches!(
        acquire_instance(
            &options,
            &LaunchRequest {
                vault: None,
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
        ),
        Ok(Instance::Primary(_))
    ));
}

/// D349 (F9/F12): cleanup no longer BLOCKS on the acquisition lock. The old pin required
/// the drop to wait out a held lock; the decided behaviour is fail-closed promptness — a
/// contended try-lock skips cleanup entirely (files remain, never a live replacement's),
/// so process exit can never hang behind a wedged starter. Stale files left behind are
/// startup's to recover, proven at the end by acquiring again over them.
#[test]
fn req_win_4_cleanup_never_blocks_on_the_acquisition_lock() {
    let runtime = TempDir::new("runtime-cleanup").expect("temp dir");
    make_private(runtime.path());
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let request = LaunchRequest {
        vault: None,
        new_window: false,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let endpoint = endpoint_name("alice");
    let lock = runtime.path().join(format!("{endpoint}.lock"));
    let socket = runtime.path().join(format!("{endpoint}.sock"));
    let (ready_tx, ready_rx) = mpsc::channel();
    let (drop_tx, drop_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let instance = acquire_instance(&options, &request).expect("acquire");
            assert!(matches!(instance, Instance::Primary(_)));
            ready_tx.send(()).expect("primary ready");
            drop_rx.recv().expect("drop the primary");
            drop(instance);
            done_tx.send(()).expect("cleanup done");
        });
        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("ready");
        // Hold the same inter-process lock that acquisition and cleanup use. The old primary must not
        // remove its files while a replacement can be between its check and its unlink.
        let acquisition = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(runtime.path().join(format!("{endpoint}.acquire")))
            .expect("acquisition lock file");
        acquisition.lock().expect("hold acquisition lock");
        drop_tx.send(()).expect("request cleanup");
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("cleanup finishes promptly despite the held lock (try-lock, D349)");
        assert!(
            lock.exists() && socket.exists(),
            "the contended cleanup skipped itself: files remain, fail-closed"
        );
        acquisition.unlock().expect("release acquisition lock");
    });
    assert!(
        lock.exists() && socket.exists(),
        "the skipped cleanup does not run later; the files are stale, for startup to recover"
    );
    // Startup recovers over the stale files: a fresh acquire replaces them as primary.
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    assert!(matches!(
        acquire_instance(
            &options,
            &LaunchRequest {
                vault: None,
                new_window: false,
                note: None,
                loose: false,
                files: Vec::new(),
                test_vault: false,
            },
        ),
        Ok(Instance::Primary(_))
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn req_win_4_a_long_runtime_path_still_binds_and_forwards() {
    // Owner bug, 2026-12-25: a portable install extracted under a long host folder made the
    // socket path longer than AF_UNIX's 107 bytes, so the release binary exited before logging.
    let temp = TempDir::new("runtime-long-ok").expect("temp dir");
    let runtime = temp.path().join("r".repeat(120));
    std::fs::create_dir_all(&runtime).expect("long runtime directory");
    make_private(&runtime);
    let endpoint = endpoint_name("alice");
    let lock = runtime.join(format!("{endpoint}.lock"));
    let socket = lock.with_extension("sock");
    assert!(
        socket.as_os_str().len() > 107,
        "the test must exceed the AF_UNIX pathname limit: {}",
        socket.display()
    );
    let options = InstanceOptions {
        runtime_dir: runtime,
        user: "alice".to_string(),
    };
    let first = LaunchRequest {
        vault: None,
        new_window: false,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let mut primary = match acquire_instance(&options, &first).expect("long runtime path binds") {
        Instance::Primary(primary) => primary,
        Instance::Forwarded => panic!("nothing was running, so the first launch is the instance"),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        assert!(
            std::fs::metadata(&socket)
                .expect("the socket file lives at the real long path")
                .file_type()
                .is_socket()
        );
    }
    let second = LaunchRequest {
        vault: None,
        new_window: true,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    let (sender, receiver) = mpsc::channel();
    let mut received = Vec::new();
    std::thread::scope(|scope| {
        let options = options.clone();
        let second = second.clone();
        scope.spawn(move || {
            let outcome = acquire_instance(&options, &second).map(|instance| {
                assert!(matches!(instance, Instance::Forwarded));
            });
            sender.send(outcome).expect("report the second launch");
        });
        let start = Instant::now();
        let outcome = loop {
            received.extend(primary.poll_requests());
            if let Ok(outcome) = receiver.try_recv() {
                break outcome;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the acknowledged handoff did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        outcome.expect("the second launch is forwarded through the long runtime directory");
    });
    assert_eq!(received, vec![second], "the request arrives intact");
    drop(primary);
    assert!(!socket.exists(), "the primary removes its real socket path");
}

#[cfg(not(target_os = "linux"))]
#[test]
fn req_win_4_an_overlong_socket_path_is_refused_before_binding() {
    let temp = TempDir::new("runtime-long").expect("temp dir");
    let runtime = temp.path().join("r".repeat(120));
    std::fs::create_dir_all(&runtime).expect("long runtime directory");
    make_private(&runtime);
    let options = InstanceOptions {
        runtime_dir: runtime,
        user: "alice".to_string(),
    };
    match acquire_instance(
        &options,
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
    ) {
        Err(WorkspaceError::Ipc(message)) => {
            assert!(
                message.contains("socket path"),
                "clear diagnosis: {message}"
            );
        }
        _ => panic!("an overlong AF_UNIX path must be refused before bind"),
    }
    let endpoint = endpoint_name("alice");
    assert!(
        !temp
            .path()
            .join("r".repeat(120))
            .join(format!("{endpoint}.sock"))
            .exists()
    );
}

#[test]
fn req_win_4d_single_instance_handoff_uses_no_tcp_socket_api() {
    let source = include_str!("../src/instance.rs");
    for forbidden in [
        "std::net",
        "TcpListener",
        "TcpStream",
        "UdpSocket",
        "SocketAddr",
        "Domain::IPV4",
        "Domain::IPV6",
    ] {
        assert!(
            !source.contains(forbidden),
            "the offline single-instance handoff must not use {forbidden}"
        );
    }
    assert!(
        source.contains("Domain::UNIX"),
        "the bounded socket2 client must remain AF_UNIX-only"
    );
}

#[test]
fn req_win_4d_windows_uses_a_stable_unix_socket_dependency() {
    let source = include_str!("../src/instance.rs");
    assert!(
        !source.contains("std::os::windows::net"),
        "the standard Windows AF_UNIX API is nightly-only; stable builds use uds_windows"
    );
    assert!(
        !source.contains("windows_unix_domain_sockets"),
        "Regolith does not require a nightly feature"
    );
    let manifest = include_str!("../Cargo.toml");
    assert!(
        manifest.contains("uds_windows = \"1.2.1\""),
        "the Windows target declares the stable MIT-licensed AF_UNIX implementation"
    );
}

#[test]
fn req_win_4e_windows_ipc_directory_has_an_explicit_private_dacl() {
    let source = include_str!("../../platform/src/lib.rs");
    assert!(
        source.contains("SetNamedSecurityInfoW"),
        "Windows must enforce the runtime directory DACL instead of assuming inheritance is private"
    );
    assert!(
        source.contains("PROTECTED_DACL_SECURITY_INFORMATION"),
        "the private DACL must not inherit permissive entries from TEMP or LOCALAPPDATA"
    );
    assert!(
        source.contains("D:P(A;OICI;FA;;;OW)"),
        "only the directory owner receives inheritable full access"
    );
    assert!(
        source.contains("EqualSid"),
        "an existing directory must belong to the process token owner before its ACL is changed"
    );
    let instance = include_str!("../src/instance.rs");
    assert!(
        instance.contains("regolith_markdown_platform::create_private_directory"),
        "the IPC directory must be created with its private DACL"
    );
    assert!(
        instance.contains("regolith_markdown_platform::reapply_and_verify_private_directory"),
        "the stored DACL must be hardened and read back before IPC files are written"
    );
    let manifest = include_str!("../../platform/Cargo.toml");
    assert!(
        manifest.contains("windows-sys"),
        "the narrow platform crate declares the Windows API used to enforce the DACL"
    );
}

#[test]
fn req_win_10_five_windows_share_one_watcher_and_one_index_and_the_last_close_releases_both() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let first = open(&mut e, &dir);
    let mut windows = vec![first.window];
    for _ in 0..4 {
        windows.push(e.ws.new_window(first.session).expect("another window"));
    }
    let stats = e.ws.stats();
    assert_eq!(
        (stats.sessions, stats.windows, stats.watchers, stats.indexes),
        (1, 5, 1, 1),
        "AC-WIN-3, counted: one of each"
    );
    for w in &windows[..4] {
        assert_eq!(
            e.ws.close_window(*w, None),
            Ok(WindowClosed::Closed {
                session_released: false
            })
        );
        assert_eq!((e.ws.stats().watchers, e.ws.stats().indexes), (1, 1));
    }
    assert_eq!(
        e.ws.close_window(windows[4], None),
        Ok(WindowClosed::Closed {
            session_released: true
        })
    );
    let stats = e.ws.stats();
    assert_eq!(
        (stats.sessions, stats.windows, stats.watchers, stats.indexes),
        (0, 0, 0, 0),
        "the last close releases both"
    );
}

// ---- REQ-WIN-2 and AC-WIN-1: shared documents, per-view caret ------------------------------------

#[test]
fn req_win_2_views_of_one_document_agree_at_every_step() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\nbeta\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let w3 = e.ws.new_window(w.session).expect("third window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    assert_eq!(
        s.open_document(&vp("a.md")),
        Ok(doc),
        "one document per file per session"
    );
    let views = [
        s.attach_view(w.window, doc).expect("view 1"),
        s.attach_view(w2, doc).expect("view 2"),
        s.attach_view(w3, doc).expect("view 3"),
    ];
    assert_eq!(s.views_of(doc).len(), 3);
    let agree = |s: &dyn Session, step: &str| {
        let info = s.document(doc).expect("document");
        for v in views {
            assert_eq!(
                text_of(s, v),
                s.editor(doc).expect("editor").text(),
                "{step}: text"
            );
        }
        assert_eq!(
            s.editor(doc).expect("editor").version(),
            info.version,
            "{step}: version"
        );
        info.dirty
    };
    assert!(!agree(&*s, "opened"), "opening does not dirty the document");
    insert(s, views[0], 0, "X");
    assert!(agree(&*s, "typed in window 1"));
    insert(s, views[1], 1, "Y");
    assert!(agree(&*s, "typed in window 2"));
    assert!(
        s.undo(views[2]).expect("undo").is_some(),
        "undo from a third window undoes the edit of the second"
    );
    assert!(agree(&*s, "undo in window 3"));
    assert!(s.redo(views[0]).expect("redo").is_some());
    assert!(agree(&*s, "redo in window 1"));
    s.undo(views[1]).expect("undo");
    s.undo(views[1]).expect("undo");
    assert!(
        !agree(&*s, "undone back to the saved text"),
        "undoing to the saved text is clean"
    );
}

#[test]
fn req_win_2_caret_and_scroll_belong_to_the_view() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\nbeta\ngamma\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let (a, b) = (
        s.attach_view(w.window, doc).expect("view"),
        s.attach_view(w2, doc).expect("view"),
    );
    s.set_view_selections(a, vec![Selection::caret(2)]);
    s.set_view_selections(b, vec![Selection::caret(12)]);
    s.set_view_scroll(a, 40.0);
    s.set_view_scroll(b, 0.0);
    insert(s, a, 0, "123");
    assert_eq!(
        s.view_selections(a),
        vec![Selection::caret(3)],
        "the editing view gets the transaction's own selection"
    );
    assert_eq!(
        s.view_selections(b),
        vec![Selection::caret(15)],
        "the other view's caret moves with the text"
    );
    assert_eq!(
        (s.view_scroll(a), s.view_scroll(b)),
        (40.0, 0.0),
        "scroll is per view"
    );
}

#[test]
fn req_win_2_every_window_reads_the_same_event_stream() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v1 = s.attach_view(w.window, doc).expect("view");
    let _v2 = s.attach_view(w2, doc).expect("view");
    let cursor = s
        .events_after(EventSeq(0))
        .last()
        .map(|(seq, _)| *seq)
        .unwrap_or(EventSeq(0));
    insert(s, v1, 0, "X");
    let seen_by_1 = s.events_after(cursor);
    let seen_by_2 = s.events_after(cursor);
    assert_eq!(
        seen_by_1, seen_by_2,
        "same events, same order, same positions"
    );
    let version = s.editor(doc).expect("editor").version();
    assert!(
        seen_by_1
            .iter()
            .any(|(_, ev)| *ev == SessionEvent::DocumentChanged { doc, version })
    );
    let positions: Vec<u64> = seen_by_1.iter().map(|(seq, _)| seq.0).collect();
    assert!(
        positions.windows(2).all(|p| p[0] < p[1]) && positions.iter().all(|p| *p > cursor.0),
        "positions only grow"
    );
}

// ---- REQ-WIN-3: closing windows and views --------------------------------------------------------

#[test]
fn req_win_3_closing_a_window_whose_dirty_document_is_open_elsewhere_does_not_prompt() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v1 = s.attach_view(w.window, doc).expect("view");
    let _v2 = s.attach_view(w2, doc).expect("view");
    insert(s, v1, 0, "X");
    assert_eq!(
        e.ws.close_window(w.window, None),
        Ok(WindowClosed::Closed {
            session_released: false
        })
    );
    let s = sess(&mut *e.ws, w.session);
    let info = s.document(doc).expect("the document survives");
    assert!(info.dirty && info.views == 1, "still dirty, one view left");
}

#[test]
fn req_win_3_the_last_view_of_a_dirty_document_asks_and_obeys() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n"), ("b.md", "beta\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let (da, db) = (
        s.open_document(&vp("a.md")).expect("open"),
        s.open_document(&vp("b.md")).expect("open"),
    );
    let (va, vb) = (
        s.attach_view(w.window, da).expect("view"),
        s.attach_view(w.window, db).expect("view"),
    );
    insert(s, va, 0, "X");
    insert(s, vb, 0, "Y");
    assert_eq!(
        s.close_view(va, None),
        Ok(ViewClosed::NeedsDecision),
        "nothing closed without a choice"
    );
    assert!(s.document_of(va).is_some());
    assert_eq!(
        s.close_view(va, Some(UnsavedChoice::Save)),
        Ok(ViewClosed::Closed {
            document_released: true
        })
    );
    assert_eq!(
        s.close_view(vb, Some(UnsavedChoice::Discard)),
        Ok(ViewClosed::Closed {
            document_released: true
        })
    );
    assert_eq!(
        dir.read("a.md").expect("read"),
        b"Xalpha\n",
        "Save wrote the edit"
    );
    assert_eq!(
        dir.read("b.md").expect("read"),
        b"beta\n",
        "Discard wrote nothing"
    );
    // A window close reports the same thing.
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("b.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "Z");
    assert_eq!(
        e.ws.close_window(w.window, None),
        Ok(WindowClosed::NeedsDecision {
            documents: vec![doc]
        })
    );
    assert_eq!(
        e.ws.close_window(w.window, Some(UnsavedChoice::Discard)),
        Ok(WindowClosed::Closed {
            session_released: true
        })
    );
    assert_eq!(dir.read("b.md").expect("read"), b"beta\n");
}

#[test]
fn req_win_3_recovery_snapshots_are_per_document_and_survive_closing_a_window() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v1 = s.attach_view(w.window, doc).expect("view");
    let _v2 = s.attach_view(w2, doc).expect("view");
    insert(s, v1, 0, "unsaved ");
    assert_eq!(
        s.flush_recovery(),
        Ok(1),
        "one dirty document, one recovery snapshot"
    );
    e.ws.close_window(w.window, None).expect("close");
    let s = sess(&mut *e.ws, w.session);
    let pending = s.pending_recovery().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, vp("a.md"));
    assert!(String::from_utf8_lossy(&pending[0].bytes).starts_with("unsaved alpha"));
}

#[test]
fn req_vlt_6_a_copy_written_on_another_thread_is_kept_only_while_the_note_is_unsaved() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    let written = |s: &mut dyn Session| {
        let mut copies = s.stage_recovery().expect("stage");
        assert_eq!(copies.len(), 1);
        let mut copy = copies.remove(0);
        let (stager, bytes) = copy.work.take().expect("work for the thread");
        let staged = std::thread::spawn(move || stager.write(bytes))
            .join()
            .expect("the thread")
            .expect("written");
        (copy, staged)
    };
    assert!(
        s.stage_recovery().expect("stage").is_empty(),
        "nothing is unsaved"
    );
    // Kept, although more was typed meanwhile: a copy a moment old is better than none.
    insert(s, v, 0, "one ");
    let (copy, staged) = written(s);
    insert(s, v, 0, "two ");
    assert_eq!(s.keep_recovery(copy, staged), Ok(true));
    let pending = s.pending_recovery().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].bytes, b"one alpha\n");
    // Saved meanwhile: the copy must not come back at the next start.
    let (copy, staged) = written(s);
    s.save(doc).expect("save");
    assert_eq!(s.keep_recovery(copy, staged), Ok(false));
    assert!(s.pending_recovery().expect("pending").is_empty());
    // Saved and edited again: the copy is older than the file.
    insert(s, v, 0, "three ");
    let (copy, staged) = written(s);
    s.save(doc).expect("save");
    insert(s, v, 0, "four ");
    assert_eq!(s.keep_recovery(copy, staged), Ok(false));
    assert!(s.pending_recovery().expect("pending").is_empty());
    let left: Vec<_> = dir
        .list()
        .expect("list")
        .into_iter()
        .filter(|p| p.contains("recovery/"))
        .collect();
    assert_eq!(left, Vec::<String>::new(), "and no temporary file is left");
}

#[test]
fn req_vlt_6_a_snapshot_from_an_earlier_run_waits_for_the_user() {
    let dir = vault_with(&[("a.md", "alpha\n"), ("b.md", "beta\n")]);
    {
        let mut e = env();
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        for name in ["a.md", "b.md"] {
            let doc = s.open_document(&vp(name)).expect("open");
            let v = s.attach_view(w.window, doc).expect("view");
            insert(s, v, 0, "lost ");
        }
        assert_eq!(s.flush_recovery(), Ok(2));
        assert_eq!(
            s.left_behind(),
            Ok(vec![]),
            "this run's own are not offered"
        );
        // The process ends here without closing the window: a crash.
    }
    dir.write("b.md", b"lost beta\n")
        .expect("b was saved after all");
    let mut e = env();
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let left = s.left_behind().expect("left behind");
    assert_eq!(left.len(), 1, "a snapshot equal to its file is not offered");
    assert_eq!(left[0].path, vp("a.md"));
    // Editing, snapshotting and saving the note again must not eat the older text.
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "new ");
    s.flush_recovery().expect("snapshot");
    s.save(doc).expect("save");
    let left = s.left_behind().expect("left behind");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].bytes, b"lost alpha\n");
    let copy = s
        .save_text_beside(&left[0].path, "recovered", &left[0].bytes)
        .expect("copy");
    assert_eq!(copy, vp("a (recovered).md"));
    assert_eq!(dir.read("a (recovered).md").expect("read"), b"lost alpha\n");
    assert_eq!(dir.read("a.md").expect("read"), b"new alpha\n");
    let again = s
        .save_text_beside(&left[0].path, "recovered", b"x")
        .expect("a second copy");
    assert_eq!(again, vp("a (recovered 2).md"), "never overwrites");
    s.discard_recovery(left[0].id).expect("discard");
    assert_eq!(s.left_behind(), Ok(vec![]));
}

#[test]
fn req_vlt_6_an_undone_edit_leaves_no_snapshot() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "X");
    assert_eq!(s.flush_recovery(), Ok(1));
    s.undo(v).expect("undo");
    assert_eq!(s.flush_recovery(), Ok(0));
    assert_eq!(s.pending_recovery(), Ok(vec![]));
}

#[test]
fn req_vlt_5_text_written_while_its_file_was_deleted_is_saved_again() {
    let mut e = env();
    let dir = vault_with(&[("sub/a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("sub/a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "kept ");
    std::fs::remove_dir_all(dir.path().join("sub")).expect("delete the folder outside");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(dir.read("sub/a.md").expect("read"), b"kept alpha\n");
    assert!(!s.document(doc).expect("doc").dirty);
    assert_eq!(s.dirty_documents(), vec![]);
}

#[test]
fn req_win_1_a_failed_save_keeps_the_window_open_and_still_saves_the_others() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n"), ("b.md", "beta\n"), ("c.md", "gamma\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let mut docs = Vec::new();
    for name in ["a.md", "b.md", "c.md"] {
        let doc = s.open_document(&vp(name)).expect("open");
        let v = s.attach_view(w.window, doc).expect("view");
        insert(s, v, 0, "mine ");
        docs.push(doc);
    }
    // The first document cannot be saved: the same line changed on disk.
    dir.write("a.md", b"theirs alpha\n").expect("write");
    assert!(
        e.ws.close_window(w.window, Some(UnsavedChoice::Save))
            .is_err()
    );
    assert_eq!(dir.read("b.md").expect("read"), b"mine beta\n");
    assert_eq!(dir.read("c.md").expect("read"), b"mine gamma\n");
    let s = sess(&mut *e.ws, w.session);
    assert_eq!(s.dirty_documents(), vec![docs[0]], "the text is still here");
    assert_eq!(dir.read("a.md").expect("read"), b"theirs alpha\n");
}

// ---- REQ-WIN-5: window commands ------------------------------------------------------------------

#[test]
fn req_win_5_a_tab_moves_to_a_new_window_with_its_history_and_caret() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "X");
    s.set_view_selections(v, vec![Selection::caret(4)]);
    s.set_view_scroll(v, 12.0);
    let (nw, nv) = e.ws.move_tab_to_new_window(v).expect("move");
    let s = sess(&mut *e.ws, w.session);
    assert_eq!(s.document_of(nv), Some(doc), "same document: no reload");
    assert_eq!(s.window_of(nv), Some(nw));
    assert_eq!(s.document_of(v), None, "the old view is gone");
    assert_eq!(s.view_selections(nv), vec![Selection::caret(4)]);
    assert_eq!(s.view_scroll(nv), 12.0);
    assert!(
        s.document(doc).expect("doc").dirty,
        "dirty state goes with it"
    );
    assert!(
        s.undo(nv).expect("undo").is_some(),
        "undo history goes with it"
    );
    assert_eq!(e.ws.session_of(nw), Some(w.session));
}

#[test]
fn req_win_5_a_tab_moves_to_an_existing_window() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    let moved = e.ws.move_tab_to_window(v, w2).expect("move");
    let s = sess(&mut *e.ws, w.session);
    assert_eq!(s.window_of(moved), Some(w2));
    assert_eq!(s.views_of(doc), vec![moved]);
}

#[test]
fn req_win_5_a_vault_opens_in_an_existing_window() {
    let mut e = env();
    let (a, b) = (
        vault_with(&[("a.md", "alpha\n")]),
        vault_with(&[("b.md", "beta\n")]),
    );
    let wa = open(&mut e, &a);
    let moved =
        e.ws.open_vault_in_window(wa.window, b.path(), &SessionOptions::default())
            .expect("open in this window");
    assert_eq!(moved.window, wa.window, "the same window");
    assert_ne!(moved.session, wa.session);
    assert!(moved.created_session);
    assert!(
        e.ws.session(wa.session).is_none(),
        "the first vault had no other window, so it is released"
    );
    let stats = e.ws.stats();
    assert_eq!(
        (stats.sessions, stats.windows, stats.watchers, stats.indexes),
        (1, 1, 1, 1)
    );
}

#[test]
fn req_win_5_a_window_with_the_last_view_of_a_dirty_document_cannot_leave_its_vault() {
    let mut e = env();
    let (a, b) = (
        vault_with(&[("a.md", "alpha\n")]),
        vault_with(&[("b.md", "beta\n")]),
    );
    let wa = open(&mut e, &a);
    let s = sess(&mut *e.ws, wa.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(wa.window, doc).expect("view");
    insert(s, v, 0, "X");
    let result =
        e.ws.open_vault_in_window(wa.window, b.path(), &SessionOptions::default());
    assert_eq!(
        result,
        Err(WorkspaceError::DirtyDocuments(vec![vp("a.md")]))
    );
    assert!(e.ws.session(wa.session).is_some(), "nothing was lost");
}

// ---- REQ-WIN-6 and AC-WIN-5: layout and recent vaults ------------------------------------------

fn sample_layout() -> VaultLayout {
    let tab = |name: &str, caret: usize, scroll: f32| TabLayout {
        path: vp(name),
        mode: regolith_markdown_editor_core::EditorMode::LivePreview,
        selections: vec![Selection {
            anchor: caret,
            head: caret + 2,
        }],
        scroll,
    };
    let left = PaneNode::Leaf(PaneLayout {
        tabs: vec![tab("a.md", 3, 0.5), tab("notes/b.md", 0, 120.0)],
        active: 1,
    });
    let right = PaneNode::Leaf(PaneLayout {
        tabs: vec![tab("c.md", 7, 0.0)],
        active: 0,
    });
    VaultLayout {
        note_folds: vec![NoteFolds {
            path: vp("a.md"),
            headings: vec![
                "## Plans; \"quoted\" = 1".to_string(),
                "# Back\\slash".to_string(),
            ],
            callouts: vec![CalloutFold {
                key: "> [!NOTE] Tip; \"x\"".to_string(),
                collapsed: true,
            }],
        }],
        windows: vec![
            WindowLayout {
                geometry: Some(Geometry {
                    x: -20,
                    y: 40,
                    width: 1200,
                    height: 800,
                    maximized: false,
                }),
                root: PaneNode::Split {
                    direction: SplitDirection::Horizontal,
                    ratio: 0.25,
                    first: Box::new(left),
                    second: Box::new(right),
                },
                sidebar: None,
                files_width: 300.0,
                files_collapsed: true,
                outline_width: 240.0,
                outline_collapsed: false,
            },
            WindowLayout {
                geometry: None,
                root: PaneNode::Leaf(PaneLayout {
                    tabs: vec![],
                    active: 0,
                }),
                sidebar: None,
                files_width: regolith_markdown_workspace::DEFAULT_PANEL_WIDTH,
                files_collapsed: false,
                outline_width: regolith_markdown_workspace::DEFAULT_PANEL_WIDTH,
                outline_collapsed: false,
            },
        ],
    }
}

#[test]
fn req_win_6_a_layout_survives_a_round_trip_through_toml() {
    let layout = sample_layout();
    let text = layout_to_toml(&layout);
    assert_eq!(
        layout_from_toml(&text),
        Ok(layout.clone()),
        "windows, panes, tabs, folds, geometry"
    );
    assert_eq!(
        layout_to_toml(&layout),
        text,
        "writing is deterministic, so the file does not churn"
    );
}

#[test]
fn req_ed_13_heading_folds_are_kept_per_note_in_state_toml_and_survive_a_round_trip() {
    // A fold is keyed by the heading line, so it is stored beside the note, never in it.
    let mut layout = VaultLayout::default();
    layout.set_folded_headings(
        &vp("notes/a.md"),
        vec!["## Intro".to_string(), "  ## Intro  ".to_string()],
    );
    assert_eq!(
        layout.folded_headings(&vp("notes/a.md")),
        &["## Intro".to_string()][..],
        "trimmed and without repeats"
    );
    assert!(
        layout.folded_headings(&vp("other.md")).is_empty(),
        "another note has none"
    );
    let text = layout_to_toml(&layout);
    assert_eq!(
        layout_from_toml(&text),
        Ok(layout.clone()),
        "the fold survives a round trip"
    );
    // D7: a legacy tab `folds =` byte-range key (written by older versions) still reads and is
    // ignored; the keyed folds above are the fold state now.
    let legacy = "[[window]]\n\n[[node]]\nkind = \"leaf\"\nactive = 0\n\n[[tab]]\npath = \"a.md\"\nmode = \"live\"\nselections = \"0:0\"\nscroll = 0.5\nfolds = \"4-9;20-31\"\n";
    let read = layout_from_toml(legacy).expect("a legacy layout reads");
    match &read.windows[0].root {
        PaneNode::Leaf(p) => {
            assert_eq!(p.tabs[0].path, vp("a.md"));
            assert_eq!(p.tabs[0].scroll, 0.5);
        }
        _ => panic!("expected a leaf"),
    }
    assert!(
        !layout_to_toml(&read).contains("folds ="),
        "the legacy key is not written back"
    );
    layout.set_folded_headings(&vp("notes/a.md"), vec![]);
    assert!(
        layout.note_folds.is_empty(),
        "an empty list removes the entry, so the file holds no fold table"
    );
}

#[test]
fn req_win_6_the_panel_widths_and_collapsed_flags_round_trip() {
    // D277: the four window-level pane values are written and read back exactly, and an older file that has none
    // of them still reads with the default width and both panes open.
    let mut layout = sample_layout();
    layout.windows[0].files_width = 340.0;
    layout.windows[0].files_collapsed = true;
    layout.windows[0].outline_width = 410.0;
    layout.windows[0].outline_collapsed = true;
    let back = layout_from_toml(&layout_to_toml(&layout)).expect("read back");
    assert_eq!(
        (
            back.windows[0].files_width,
            back.windows[0].files_collapsed,
            back.windows[0].outline_width,
            back.windows[0].outline_collapsed,
        ),
        (340.0, true, 410.0, true)
    );
    let old = "[[window]]\n\n[[node]]\nkind = \"leaf\"\nactive = 0\n";
    let read = layout_from_toml(old).expect("an old file reads");
    assert_eq!(
        read.windows[0].files_width,
        regolith_markdown_workspace::DEFAULT_PANEL_WIDTH
    );
    assert!(!read.windows[0].files_collapsed);
    assert_eq!(
        read.windows[0].outline_width,
        regolith_markdown_workspace::DEFAULT_PANEL_WIDTH
    );
    assert!(!read.windows[0].outline_collapsed);
}

#[test]
fn req_win_6_a_damaged_or_newer_state_file_never_panics() {
    let layout = sample_layout();
    assert_eq!(
        layout_from_toml(""),
        Ok(VaultLayout::default()),
        "an empty file is an empty layout"
    );
    let newer = format!("{}\nsome_future_key = 1\n", layout_to_toml(&layout));
    assert_eq!(
        layout_from_toml(&newer),
        Ok(layout),
        "keys from a newer version are ignored"
    );
    assert!(
        matches!(
            layout_from_toml("[[[ not toml"),
            Err(WorkspaceError::Layout(_))
        ),
        "damaged text is an error, not a panic"
    );
}

#[test]
fn req_win_6_opening_a_vault_writes_nothing_and_saving_the_layout_creates_only_state_toml() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n"), ("notes/b.md", "beta\n")]);
    let before_digest = tree_digest(dir.path()).expect("digest");
    let before_list = dir.list().expect("list");
    let w = open(&mut e, &dir);
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before_digest,
        "opening creates nothing, not even .regolith/ (REQ-VLT-1)"
    );
    let layout = sample_layout();
    sess(&mut *e.ws, w.session)
        .save_layout(&layout)
        .expect("save");
    let mut after = dir.list().expect("list");
    after.retain(|p| !before_list.contains(p));
    assert!(
        after.iter().all(|p| p.starts_with(".regolith")),
        "only .regolith/ gains files: {after:?}"
    );
    assert!(
        dir.read(".regolith/state.toml").is_ok(),
        "the layout is in .regolith/state.toml"
    );
    assert_eq!(sess(&mut *e.ws, w.session).load_layout(), Ok(Some(layout)));
}

#[test]
fn req_win_6_the_layout_is_restored_after_every_window_closed() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let layout = sample_layout();
    sess(&mut *e.ws, w.session)
        .save_layout(&layout)
        .expect("save");
    e.ws.close_window(w.window, None).expect("close");
    assert_eq!(e.ws.stats().sessions, 0);
    let again = open(&mut e, &dir);
    assert_eq!(
        sess(&mut *e.ws, again.session).load_layout(),
        Ok(Some(layout)),
        "AC-WIN-5"
    );
}

#[test]
fn req_win_6_a_vault_without_a_stored_layout_has_none() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    assert_eq!(sess(&mut *e.ws, w.session).load_layout(), Ok(None));
}

#[test]
fn req_win_6_recent_vaults_live_in_the_state_directory_not_in_a_vault() {
    let mut e = env();
    let (a, b) = (
        vault_with(&[("a.md", "alpha\n")]),
        vault_with(&[("b.md", "beta\n")]),
    );
    let (ca, cb) = (
        std::fs::canonicalize(a.path()).expect("canonical"),
        std::fs::canonicalize(b.path()).expect("canonical"),
    );
    open(&mut e, &a);
    open(&mut e, &b);
    assert_eq!(
        e.ws.recent_vaults(),
        vec![cb.clone(), ca.clone()],
        "most recent first"
    );
    open(&mut e, &a);
    assert_eq!(
        e.ws.recent_vaults(),
        vec![ca.clone(), cb.clone()],
        "opening again moves it to the front, with no duplicate"
    );
    assert!(
        !e.state.list().expect("list").is_empty(),
        "the list is stored in the state directory"
    );
    assert!(
        a.list().expect("list").iter().all(|p| p == "a.md"),
        "nothing was added to the vault"
    );
    // A new process with the same state directory remembers.
    let options = WorkspaceOptions {
        state_dir: e.state.path().to_path_buf(),
        cache_dir: e.cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: e.clock.clone(),
        device: "test".to_string(),
    };
    let mut fresh = new_workspace(options).expect("a second workspace");
    assert_eq!(fresh.recent_vaults(), vec![ca, cb.clone()]);
    fresh.forget_recent(&cb).expect("forget");
    assert_eq!(fresh.recent_vaults().len(), 1);
}

// ---- D250, D251: recent vaults with their last-opened time -----------------------------------------

#[test]
fn req_vault_recent_1_every_open_path_touches_recent() {
    let mut e = env();
    let (a, b, c) = (
        vault_with(&[("a.md", "alpha\n")]),
        vault_with(&[("b.md", "beta\n")]),
        vault_with(&[("c.md", "gamma\n")]),
    );
    let canonical = |d: &TempDir| std::fs::canonicalize(d.path()).expect("canonical");
    let first = open(&mut e, &a);
    assert_eq!(
        e.ws.recent_vaults()[0],
        canonical(&a),
        "open_vault touches recent"
    );
    e.ws.open_vault_in_window(first.window, b.path(), &SessionOptions::default())
        .expect("open in the window");
    assert_eq!(
        e.ws.recent_vaults()[0],
        canonical(&b),
        "open_vault_in_window touches recent"
    );
    e.ws.handle_launch(
        &LaunchRequest {
            vault: Some(canonical(&c)),
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
        &HistoryOptions::default(),
    )
    .expect("a launch request");
    assert_eq!(
        e.ws.recent_vaults()[0],
        canonical(&c),
        "a launch touches recent"
    );
}

#[test]
fn req_vault_recent_2_last_opened_is_recorded() {
    let mut e = env();
    let a = vault_with(&[("a.md", "alpha\n")]);
    open(&mut e, &a);
    let entries = e.ws.recent_vault_entries();
    assert_eq!(
        entries[0],
        RecentVault {
            root: std::fs::canonicalize(a.path()).expect("canonical"),
            last_opened: Some(dt(2026, 10, 15, 9, 30)),
        }
    );
    assert_eq!(e.ws.recent_vaults(), vec![entries[0].root.clone()]);
    // A new process with the same state directory reads the same time back.
    let fresh = new_workspace(WorkspaceOptions {
        state_dir: e.state.path().to_path_buf(),
        cache_dir: e.cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: e.clock.clone(),
        device: "test".to_string(),
    })
    .expect("a second workspace");
    assert_eq!(fresh.recent_vault_entries(), entries);
}

#[test]
fn req_vault_recent_4_transient_test_vault_copies_are_not_recent() {
    // Owner, 2026-12-24: a temporary test-vault copy is deleted when its vault closes, so it
    // must never be recorded in the recent list.
    let state = TempDir::new("ws-state-transient").expect("temp dir");
    let cache = TempDir::new("ws-cache-transient").expect("temp dir");
    let copies = TempDir::new("ws-transient-copies").expect("temp dir");
    let copy = copies.path().join("test-vault-0123456789abcdef");
    std::fs::create_dir_all(&copy).expect("copy folder");
    std::fs::write(copy.join("a.md"), b"temporary copy\n").expect("copy note");
    let ordinary = vault_with(&[("b.md", "ordinary vault\n")]);
    let mut ws = new_workspace(WorkspaceOptions {
        state_dir: state.path().to_path_buf(),
        cache_dir: cache.path().to_path_buf(),
        transient_vaults_dir: Some(copies.path().to_path_buf()),
        clock: Arc::new(TestClock(Mutex::new(dt(2026, 10, 15, 9, 30)))),
        device: "test".to_string(),
    })
    .expect("workspace");
    ws.open_vault(&copy, &SessionOptions::default())
        .expect("temporary copy opens");
    assert!(
        ws.recent_vaults().is_empty(),
        "a transient test-vault copy never enters the recent list"
    );
    ws.open_vault(ordinary.path(), &SessionOptions::default())
        .expect("ordinary vault opens");
    assert_eq!(
        ws.recent_vaults(),
        vec![std::fs::canonicalize(ordinary.path()).expect("canonical")]
    );
}

#[test]
fn req_vault_recent_3_old_recent_file_still_loads() {
    let mut e = env();
    let (old_a, old_b) = (
        PathBuf::from("/nowhere/old-a"),
        PathBuf::from("/nowhere/old-b"),
    );
    let file = e.state.path().join("recent.txt");
    std::fs::write(&file, format!("{}\n{}\n", old_a.display(), old_b.display()))
        .expect("write the old recent list");
    let mut ws = new_workspace(WorkspaceOptions {
        state_dir: e.state.path().to_path_buf(),
        cache_dir: e.cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: e.clock.clone(),
        device: "test".to_string(),
    })
    .expect("a workspace over the old list");
    assert_eq!(
        ws.recent_vault_entries(),
        vec![
            RecentVault {
                root: old_a.clone(),
                last_opened: None
            },
            RecentVault {
                root: old_b.clone(),
                last_opened: None
            },
        ]
    );
    let c = vault_with(&[("c.md", "gamma\n")]);
    ws.open_vault(c.path(), &SessionOptions::default())
        .expect("open a third vault");
    let text = std::fs::read_to_string(&file).expect("read the list back");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert_eq!(
        lines[0],
        format!(
            "2026-10-15T09:30:00\t{}",
            std::fs::canonicalize(c.path())
                .expect("canonical")
                .display()
        )
    );
    assert_eq!(lines[1], old_a.display().to_string());
    assert_eq!(lines[2], old_b.display().to_string());
    // The env's own workspace is untouched by the second one.
    let _ = &mut e;
}

// ---- REQ-WIN-7: vaults are isolated --------------------------------------------------------------

#[test]
fn req_win_7_vaults_do_not_share_search_links_or_files() {
    let mut e = env();
    let a = vault_with(&[
        ("one.md", "mentions zebra only here\n"),
        ("link.md", "see [[OnlyInB]]\n"),
    ]);
    let b = vault_with(&[
        ("OnlyInB.md", "a quokka lives here\n"),
        ("two.md", "also a zebra\n"),
    ]);
    let wa = open(&mut e, &a);
    let wb = open(&mut e, &b);
    assert_ne!(wa.session, wb.session);
    let hits = |e: &Env, s: SessionId, q: &str| -> Vec<String> {
        let session = e.ws.session(s).expect("session");
        session
            .index()
            .search(&parse_query(q), &SearchOptions::default())
            .expect("search")
            .into_iter()
            .map(|h| h.path)
            .collect()
    };
    assert_eq!(
        hits(&e, wa.session, "zebra"),
        vec!["one.md".to_string()],
        "vault A finds only its own note"
    );
    assert_eq!(hits(&e, wb.session, "zebra"), vec!["two.md".to_string()]);
    assert!(
        hits(&e, wa.session, "quokka").is_empty(),
        "no cross-vault search"
    );
    let unresolved =
        e.ws.session(wa.session)
            .expect("session")
            .index()
            .unresolved_links();
    assert_eq!(
        unresolved.len(),
        1,
        "[[OnlyInB]] does not resolve into the other vault"
    );
    assert!(
        e.ws.session(wa.session)
            .expect("session")
            .index()
            .file_count()
            == 2
    );
    assert!(
        e.ws.session(wb.session)
            .expect("session")
            .index()
            .file_count()
            == 2
    );
}

// ---- REQ-WIN-8, REQ-VLT-7, AC-WIN-6: bulk operations ---------------------------------------------

fn rename_vault() -> TempDir {
    vault_with(&[
        ("old.md", "# Old\n"),
        ("ref.md", "see [[old]] and [[old|the old note]]\n"),
        ("other.md", "nothing\n"),
    ])
}

#[test]
fn req_win_8_a_rename_is_one_operation_that_every_window_sees_the_same_way() {
    let mut e = env();
    let dir = rename_vault();
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("ref.md")).expect("open");
    let (v1, v2) = (
        s.attach_view(w.window, doc).expect("view"),
        s.attach_view(w2, doc).expect("view"),
    );
    let cursor = s
        .events_after(EventSeq(0))
        .last()
        .map(|(seq, _)| *seq)
        .unwrap_or(EventSeq(0));
    let report = s.rename(&vp("old.md"), &vp("new.md")).expect("rename");
    assert!(report.edited.contains(&vp("ref.md")));
    let after = s.events_after(cursor);
    let bulk: Vec<&SessionEvent> = after
        .iter()
        .map(|(_, ev)| ev)
        .filter(|ev| matches!(ev, SessionEvent::BulkApplied(_)))
        .collect();
    assert_eq!(
        bulk.len(),
        1,
        "one event for the whole operation, read by every window"
    );
    assert_eq!(
        bulk[0],
        &SessionEvent::BulkApplied(BulkKind::Rename {
            from: vp("old.md"),
            to: vp("new.md"),
            edited: vec![vp("ref.md")]
        })
    );
    for v in [v1, v2] {
        let text = text_of(&*s, v);
        assert!(
            text.contains("[[new]]")
                && text.contains("[[new|the old note]]")
                && !text.contains("[[old"),
            "{text:?}"
        );
    }
    assert!(
        !s.document(doc).expect("doc").dirty,
        "the rewrite is on disk, so the open document is clean"
    );
    let on_disk = String::from_utf8(dir.read("ref.md").expect("read")).expect("utf-8");
    assert_eq!(on_disk, text_of(&*s, v1), "buffer and disk agree");
    assert!(dir.read("new.md").is_ok() && dir.read("old.md").is_err());
}

#[test]
fn req_win_8_an_open_renamed_note_keeps_its_document_and_changes_path() {
    let mut e = env();
    let dir = rename_vault();
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("old.md")).expect("open");
    let _v = s.attach_view(w.window, doc).expect("view");
    s.rename(&vp("old.md"), &vp("new.md")).expect("rename");
    assert_eq!(
        s.document(doc).expect("the document survives").path,
        vp("new.md")
    );
    assert_eq!(
        s.open_document(&vp("new.md")),
        Ok(doc),
        "the new path finds the same document"
    );
}

/// S9 (residuals I): a folder rename reloads an edited inner note at its NEW path. The
/// inner note is open and stale (an outside rewrite changed it on disk after opening);
/// the folder rename's plan edits its link, so the reload loop maps the pre-rename edited
/// path into the renamed folder and reloads the on-disk (externally rewritten, then
/// link-rewritten) text there — the open document follows its file with the new content,
/// not the stale buffer.
#[test]
fn req_vlt_12_a_folder_rename_reloads_an_inner_note_edited_elsewhere() {
    let mut e = env();
    let dir = vault_with(&[
        ("sub/target.md", "# Target\n"),
        ("sub/inner.md", "see [[sub/target]]\n"),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("sub/inner.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    assert_eq!(text_of(&*s, v), "see [[sub/target]]\n");
    // Edited elsewhere while open (no pump: the session has not seen it).
    dir.write("sub/inner.md", b"see [[sub/target]] edited outside\n")
        .expect("outside rewrite");
    let report = s.rename(&vp("sub"), &vp("sub2")).expect("folder rename");
    assert!(
        report.edited.contains(&vp("sub/inner.md")),
        "the plan edits the inner note's link: {:?}",
        report.edited
    );
    assert_eq!(
        s.document(doc).expect("the document survives").path,
        vp("sub2/inner.md"),
        "the document follows its file into the renamed folder"
    );
    assert_eq!(
        text_of(&*s, v),
        "see [[sub2/target]] edited outside\n",
        "the reloaded text is the on-disk rewrite with the link rewritten"
    );
    assert!(
        !s.document(doc).expect("doc").dirty,
        "the reload is clean, buffer and disk agree"
    );
    assert_eq!(
        String::from_utf8(dir.read("sub2/inner.md").expect("read")).expect("utf-8"),
        "see [[sub2/target]] edited outside\n"
    );
    assert!(
        dir.read("sub/inner.md").is_err() && dir.read("sub2/target.md").is_ok(),
        "the folder moved on disk"
    );
    assert_eq!(
        s.open_document(&vp("sub2/inner.md")),
        Ok(doc),
        "the new path finds the same document"
    );
}

#[test]
fn req_vlt_7_a_rename_takes_a_snapshot_first_and_applies_as_one_operation() {
    let mut e = env();
    let dir = git_vault(&[("old.md", "# Old\n"), ("ref.md", "see [[old]]\n")]);
    // An uncommitted change, so that there is something for the snapshot to hold.
    dir.write("ref.md", b"see [[old]] today\n").expect("write");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    s.rename(&vp("old.md"), &vp("new.md")).expect("rename");
    let snapshots = s.snapshots().expect("snapshots");
    assert_eq!(snapshots.len(), 1, "one snapshot, taken before the rename");
    assert_eq!(
        snapshots[0].trigger,
        SnapshotTrigger::BeforeBulk("rename".to_string())
    );
    let before = s
        .file_at(&snapshots[0].commit, &vp("ref.md"))
        .expect("file_at")
        .expect("the file was in the snapshot");
    assert_eq!(
        String::from_utf8_lossy(&before),
        "see [[old]] today\n",
        "the snapshot holds the text before the rename"
    );
    assert_eq!(
        dir.read("ref.md").expect("read"),
        b"see [[new]] today\n",
        "and the disk holds the text after it"
    );
}

#[test]
fn req_vlt_7_the_preview_writes_nothing() {
    let mut e = env();
    let dir = rename_vault();
    let w = open(&mut e, &dir);
    let before = tree_digest(dir.path()).expect("digest");
    let plan = sess(&mut *e.ws, w.session)
        .plan_rename(&vp("old.md"), &vp("new.md"))
        .expect("plan");
    assert!(plan.edits.iter().any(|edit| edit.path == vp("ref.md")));
    assert_eq!(tree_digest(dir.path()).expect("digest"), before);
}

#[test]
fn req_vlt_7_a_rename_that_would_edit_an_unsaved_note_is_refused_and_does_nothing() {
    let mut e = env();
    let dir = rename_vault();
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("ref.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "draft ");
    let before = tree_digest(dir.path()).expect("digest");
    assert_eq!(
        s.rename(&vp("old.md"), &vp("new.md")),
        Err(WorkspaceError::DirtyDocuments(vec![vp("ref.md")]))
    );
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "nothing was done"
    );
    assert!(
        s.document(doc).expect("doc").dirty,
        "and the user's edit is intact"
    );
}

#[test]
fn req_win_8_restore_replaces_the_buffer_in_one_undoable_step_after_a_snapshot() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let first = CommitId(git(dir.path(), &["rev-parse", "HEAD"]));
    dir.write("a.md", b"two\n").expect("write");
    git(dir.path(), &["commit", "-q", "-am", "second"]);
    dir.write("a.md", b"three\n").expect("write");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    s.restore(v, &first).expect("restore");
    assert_eq!(text_of(&*s, v), "one\n");
    assert!(
        s.document(doc).expect("doc").dirty,
        "restoring edits the buffer; the user saves"
    );
    assert_eq!(
        dir.read("a.md").expect("read"),
        b"three\n",
        "the file is untouched until then"
    );
    let snapshots = s.snapshots().expect("snapshots");
    assert_eq!(
        snapshots.len(),
        1,
        "the text before the restore was snapshotted"
    );
    assert_eq!(
        snapshots[0].trigger,
        SnapshotTrigger::BeforeBulk("restore".to_string())
    );
    assert!(s.undo(v).expect("undo").is_some());
    assert_eq!(
        text_of(&*s, v),
        "three\n",
        "one undo brings the old text back"
    );
    assert!(
        events(&*s)
            .iter()
            .any(|ev| matches!(ev, SessionEvent::BulkApplied(BulkKind::Restore { .. })))
    );
}

// ---- REQ-OFF-1 / D185, D186: unsafe Git configuration never blocks note editing ------------------

#[test]
fn req_off_1_an_unsafe_git_repository_still_opens_for_editing_and_reports_the_refusal() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    git(
        dir.path(),
        &["config", "filter.marker.clean", "program-that-must-not-run"],
    );
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(!s.has_vcs(), "the unsafe repository is not used");
    assert!(events(&*s).into_iter().any(|event| {
        matches!(
            event,
            SessionEvent::VcsRefused(VcsError::OfflinePolicyRefusal(message))
                if message.contains("filter.marker.clean")
        )
    }));
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "edited ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(dir.read("a.md").expect("read"), b"edited one\n");
}

#[test]
fn req_off_1_a_repository_that_becomes_unsafe_reports_once_and_keeps_editing() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "draft ");
    assert!(s.run_due_snapshots(0).expect("not due").is_empty());
    git(
        dir.path(),
        &["config", "filter.marker.clean", "program-that-must-not-run"],
    );
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    assert!(matches!(
        s.run_due_snapshots(30_001),
        Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
    ));
    assert!(!s.has_vcs(), "the unsafe service is disabled");
    assert_eq!(
        events(&*s)
            .into_iter()
            .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
            .count(),
        1
    );
    assert!(s.run_due_snapshots(60_002).expect("no retry").is_empty());
    insert(s, view, 0, "still editable ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
}

#[test]
fn req_off_1_bulk_operation_refusals_are_reported_once_and_keep_editing() {
    for operation in ["rename", "restore", "image batch"] {
        let mut e = env();
        let dir = git_vault(&[("a.md", "one\n")]);
        let commit = CommitId(git(dir.path(), &["rev-parse", "HEAD"]));
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        let doc = s.open_document(&vp("a.md")).expect("open note");
        let view = s.attach_view(w.window, doc).expect("view");
        git(
            dir.path(),
            &["config", "filter.marker.clean", "program-that-must-not-run"],
        );
        dir.write(".gitattributes", b"*.md filter=marker\n")
            .expect("attributes");
        let refused = match operation {
            "rename" => matches!(
                s.rename(&vp("a.md"), &vp("b.md")),
                Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
            ),
            "restore" => matches!(
                s.restore(view, &commit),
                Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
            ),
            "image batch" => matches!(
                s.image_batch(&regolith_markdown_media::BatchOp::Convert(
                    regolith_markdown_media::RasterFormat::Png
                )),
                Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
            ),
            other => panic!("unknown operation {other}"),
        };
        assert!(refused, "{operation} reports the typed refusal");
        assert!(!s.has_vcs(), "{operation} disables the unsafe service");
        assert_eq!(
            events(&*s)
                .into_iter()
                .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
                .count(),
            1,
            "{operation} emits one shared refusal"
        );
        insert(s, view, 0, "still editable ");
        assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    }
}

#[test]
fn req_off_1_history_and_preview_refusals_are_reported_once_and_keep_editing() {
    for operation in ["history", "preview"] {
        let mut e = env();
        let dir = git_vault(&[("a.md", "one\n")]);
        let commit = CommitId(git(dir.path(), &["rev-parse", "HEAD"]));
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        let doc = s.open_document(&vp("a.md")).expect("open note");
        let view = s.attach_view(w.window, doc).expect("view");
        insert(s, view, 0, "draft ");
        assert!(s.has_vcs(), "the repository starts safe");
        make_git_unsafe(&dir);

        let refused = match operation {
            "history" => matches!(
                s.note_history(&vp("a.md")),
                Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
            ),
            "preview" => matches!(
                s.file_at(&commit, &vp("a.md")),
                Err(WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_)))
            ),
            other => panic!("unknown operation {other}"),
        };
        assert!(refused, "{operation} returns the typed policy refusal");
        assert!(!s.has_vcs(), "{operation} disables Git");
        let refused_events = |s: &dyn Session| {
            events(s)
                .into_iter()
                .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
                .collect::<Vec<_>>()
        };
        let first = refused_events(&*s);
        assert_eq!(first.len(), 1, "{operation} emits exactly one VcsRefused");
        assert!(matches!(
            &first[0],
            SessionEvent::VcsRefused(VcsError::OfflinePolicyRefusal(message))
                if message.contains("filter.marker.clean")
        ));

        // A disabled service has the same empty/false behavior as a vault without Git. Retrying neither
        // returns another refusal nor publishes another event.
        match operation {
            "history" => assert_eq!(s.note_history(&vp("a.md")), Ok(vec![])),
            "preview" => assert_eq!(s.file_at(&commit, &vp("a.md")), Ok(None)),
            other => panic!("unknown operation {other}"),
        }
        assert_eq!(s.snapshots(), Ok(vec![]));
        assert_eq!(refused_events(&*s), first, "a retry emits nothing");
        assert_local_editing_survives(s, view, doc, &dir);
        assert_eq!(refused_events(&*s), first, "local writes emit no VCS event");
    }
}

#[test]
fn req_off_1_non_policy_history_errors_are_typed_and_do_not_disable_git() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(s.has_vcs());
    let error = s
        .file_at(&CommitId("0".repeat(40)), &vp("a.md"))
        .expect_err("an unknown commit is an error");
    assert!(matches!(error, WorkspaceError::Vcs(_)), "{error:?}");
    assert!(
        s.has_vcs(),
        "an ordinary Git error does not disable the service"
    );
    assert!(
        !events(&*s)
            .iter()
            .any(|event| matches!(event, SessionEvent::VcsRefused(_)))
    );
    assert!(s.snapshots().expect("Git still works").is_empty());
}

#[test]
fn req_off_1_layout_and_recovery_exclusions_refuse_once_without_blocking_local_writes() {
    for operation in ["layout", "recovery"] {
        let mut e = env();
        let dir = git_vault(&[("a.md", "one\n")]);
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        let doc = s.open_document(&vp("a.md")).expect("open note");
        let view = s.attach_view(w.window, doc).expect("view");
        insert(s, view, 0, "draft ");
        let layout = sample_layout();
        make_git_unsafe(&dir);

        let result = match operation {
            "layout" => s.save_layout(&layout),
            "recovery" => s.flush_recovery().map(|_| ()),
            other => panic!("unknown operation {other}"),
        };
        assert_eq!(result, Ok(()), "{operation} still writes local state");
        assert!(!s.has_vcs(), "{operation} disables Git after the refusal");
        let refused_events = |s: &dyn Session| {
            events(s)
                .into_iter()
                .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
                .collect::<Vec<_>>()
        };
        let first = refused_events(&*s);
        assert_eq!(first.len(), 1, "{operation} emits exactly one VcsRefused");
        assert!(matches!(
            &first[0],
            SessionEvent::VcsRefused(VcsError::OfflinePolicyRefusal(message))
                if message.contains("filter.marker.clean")
        ));

        let retried = match operation {
            "layout" => s.save_layout(&layout),
            "recovery" => s.flush_recovery().map(|_| ()),
            other => panic!("unknown operation {other}"),
        };
        assert_eq!(retried, Ok(()), "{operation} can be retried locally");
        assert_eq!(refused_events(&*s), first, "a retry emits nothing");
        match operation {
            "layout" => {
                assert_eq!(s.load_layout(), Ok(Some(layout)));
                assert!(dir.read(".regolith/state.toml").is_ok());
            }
            "recovery" => {
                let pending = s.pending_recovery().expect("pending recovery");
                assert_eq!(pending.len(), 1);
                assert_eq!(pending[0].path, vp("a.md"));
                assert_eq!(pending[0].bytes, b"draft one\n");
            }
            other => panic!("unknown operation {other}"),
        }
        assert_local_editing_survives(s, view, doc, &dir);
        assert_eq!(refused_events(&*s), first, "local writes emit no VCS event");
    }
}

/// REQ-GIT-6 / REQ-BUF-3: a historical blob that is not UTF-8 must never be transcoded into a note.
#[test]
fn req_off_1_restore_refuses_non_utf8_bytes_without_changing_the_note() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "clean\n")]);
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Test User"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    std::fs::write(dir.path().join("a.md"), b"bad \xff\n").expect("binary version");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "binary"]);
    std::fs::write(dir.path().join("a.md"), b"clean\n").expect("text version");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "text"]);
    answer_yes(&dir);

    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let history = s.note_history(&vp("a.md")).expect("history");
    assert_eq!(history.len(), 2);
    let binary = history.last().expect("older checkpoint").commit.clone();
    assert_eq!(
        s.file_at(&binary, &vp("a.md")),
        Ok(Some(b"bad \xff\n".to_vec()))
    );
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");

    assert_eq!(
        s.restore(view, &binary),
        Err(WorkspaceError::Open(OpenError::NotUtf8 { valid_up_to: 4 }))
    );
    assert_eq!(text_of(&*s, view), "clean\n", "the buffer is untouched");
    assert_eq!(
        dir.read("a.md").expect("disk"),
        b"clean\n",
        "the file is untouched"
    );
}

/// REQ-OFF-1 / D186: after Git is disabled, Restore reports the stored policy refusal instead of a
/// misleading "not in a repository", and does not publish the same refusal again.
#[test]
fn req_off_1_restore_after_refusal_reports_the_real_reason() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let commit = CommitId(git(dir.path(), &["rev-parse", "HEAD"]));
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    make_git_unsafe(&dir);

    let first = s.file_at(&commit, &vp("a.md")).expect_err("refusal");
    assert!(matches!(
        first,
        WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_))
    ));
    let published = events(&*s)
        .into_iter()
        .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
        .count();
    assert_eq!(published, 1, "the refusal is published once");

    let again = s.restore(view, &commit).expect_err("stored refusal");
    match again {
        WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(message)) => {
            assert!(message.contains("filter.marker.clean"), "{message}")
        }
        other => panic!("the real reason must survive: {other:?}"),
    }
    assert_eq!(
        events(&*s)
            .into_iter()
            .filter(|event| matches!(event, SessionEvent::VcsRefused(_)))
            .count(),
        published,
        "a disabled service does not republish"
    );
    assert_eq!(text_of(&*s, view), "one\n", "nothing was restored");
}

/// REQ-OFF-1 / D186: ordinary Git failures are published as diagnostics instead of silently
/// becoming no Git at all, while local editing and state writes still succeed.
#[test]
fn req_off_1_ordinary_vcs_failures_are_diagnosed_without_blocking_local_state() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    std::fs::write(dir.path().join(".git/config"), b"[broken\n").expect("invalid config");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(!s.has_vcs());
    assert!(
        events(&*s)
            .iter()
            .any(|event| matches!(event, SessionEvent::VcsFailed(VcsError::Git(_)))),
        "a broken repository must be diagnosed at open"
    );

    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "draft ");
    let _ = s.run_due_snapshots(29_999).expect("not due yet");
    std::fs::write(dir.path().join(".git/config"), b"[broken\n").expect("invalid config");
    assert!(
        matches!(
            s.run_due_snapshots(30_001),
            Err(WorkspaceError::Vcs(VcsError::Git(_)))
        ),
        "a failed snapshot is an error"
    );
    assert!(
        events(&*s)
            .iter()
            .any(|event| matches!(event, SessionEvent::VcsFailed(VcsError::Git(_))))
    );
    assert!(s.has_vcs(), "an ordinary failure does not disable Git");

    let mut e2 = env();
    let dir2 = git_vault(&[("a.md", "one\n")]);
    let w2 = open(&mut e2, &dir2);
    let s2 = sess(&mut *e2.ws, w2.session);
    let doc2 = s2.open_document(&vp("a.md")).expect("open note");
    let view2 = s2.attach_view(w2.window, doc2).expect("view");
    insert(s2, view2, 0, "draft ");
    std::fs::remove_file(dir2.path().join(".git/info/exclude")).expect("remove exclude file");
    std::fs::create_dir(dir2.path().join(".git/info/exclude")).expect("exclude directory");
    assert_eq!(
        s2.save_layout(&sample_layout()),
        Ok(()),
        "layout still writes"
    );
    assert_eq!(
        s2.flush_recovery().map(|_| ()),
        Ok(()),
        "recovery still writes"
    );
    assert!(
        events(&*s2)
            .iter()
            .any(|event| matches!(event, SessionEvent::VcsFailed(VcsError::Io(_))))
    );
}

/// REQ-OFF-1 / D186: a refusal raised by the final snapshot before a session is dropped remains
/// observable at the workspace level, although closing the window still succeeds.
#[test]
fn req_off_1_last_window_release_keeps_the_policy_diagnostic() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    make_git_unsafe(&dir);
    assert_eq!(
        e.ws.close_window(w.window, None),
        Ok(WindowClosed::Closed {
            session_released: true
        })
    );
    match e.ws.last_vcs_error() {
        Some(VcsError::OfflinePolicyRefusal(message)) => {
            assert!(message.contains("filter.marker.clean"), "{message}")
        }
        other => panic!("the release refusal must be kept: {other:?}"),
    }
}

// ---- REQ-WIN-9 and AC-WIN-4: git triggers are per vault -----------------------------------------

#[test]
fn req_win_9_moving_between_windows_takes_no_snapshot_until_all_lose_focus() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    dir.write("a.md", b"edited\n").expect("write");
    let w1 = open(&mut e, &dir);
    let w2 = e.ws.new_window(w1.session).expect("window");
    let w3 = e.ws.new_window(w1.session).expect("window");
    let s = sess(&mut *e.ws, w1.session);
    // Scripted focus: 1, then 2, then 3, then back to 1. The old window loses focus a moment before
    // the new one gains it, so for 50 ms no window has focus (less than the 500 ms debounce).
    s.window_focus_changed(w1.window, true, 0);
    assert!(s.run_due_snapshots(100).expect("run").is_empty());
    for (from, to, t) in [
        (w1.window, w2, 1_000),
        (w2, w3, 2_000),
        (w3, w1.window, 3_000),
    ] {
        s.window_focus_changed(from, false, t);
        assert!(
            s.run_due_snapshots(t + 20).expect("run").is_empty(),
            "inside the debounce time"
        );
        s.window_focus_changed(to, true, t + 50);
        assert!(
            s.run_due_snapshots(t + 600).expect("run").is_empty(),
            "a handover between windows is not a blur"
        );
    }
    assert!(
        s.snapshots().expect("snapshots").is_empty(),
        "AC-WIN-4: no snapshot yet"
    );
    s.window_focus_changed(w1.window, false, 10_000);
    assert!(
        s.run_due_snapshots(10_100).expect("run").is_empty(),
        "debounced: 500 ms have not passed"
    );
    assert_eq!(
        s.run_due_snapshots(10_600).expect("run"),
        vec![SnapshotTrigger::FocusLost]
    );
    assert!(
        s.run_due_snapshots(11_000).expect("run").is_empty(),
        "it fires once per occasion"
    );
    assert_eq!(s.snapshots().expect("snapshots").len(), 1);
}

#[test]
fn req_win_9_a_vault_outside_git_takes_no_snapshots_and_says_nothing() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(!s.has_vcs());
    assert_eq!(s.snapshots(), Ok(vec![]));
    assert_eq!(s.note_history(&vp("a.md")), Ok(vec![]));
    assert_eq!(s.file_at(&CommitId("0".repeat(40)), &vp("a.md")), Ok(None));
    assert_eq!(s.ensure_excluded(&["**/.regolith/state.toml"]), Ok(false));
    s.window_focus_changed(w.window, true, 0);
    s.window_focus_changed(w.window, false, 100);
    assert_eq!(s.run_due_snapshots(10_000), Ok(vec![]));
}

// ---- D268: version history ---------------------------------------------------------------------

/// D268: an automatic save is throttled to one every `save_throttle_ms`; the first save waits for
/// the throttle from open, so a burst of typing does not make a commit per keystroke.
#[test]
fn req_git_2_automatic_saves_are_throttled() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "edited ");
    assert!(
        s.run_due_snapshots(29_999).expect("not due").is_empty(),
        "one save per 30 s, and none has run yet"
    );
    assert_eq!(
        s.run_due_snapshots(30_001).expect("due"),
        vec![SnapshotTrigger::Idle]
    );
    insert(s, view, 0, "again ");
    assert!(
        s.run_due_snapshots(45_000).expect("throttled").is_empty(),
        "fifteen seconds after the save is too soon"
    );
    assert_eq!(
        s.run_due_snapshots(60_002).expect("due again"),
        vec![SnapshotTrigger::Idle]
    );
}

/// D268: the version timer is reset by every edit, not set once when the first change is seen.
#[test]
fn req_git_5_the_version_timer_restarts_on_every_edit() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "first ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert!(s.run_due_versions(0).expect("armed").is_empty());
    assert!(
        s.run_due_versions(599_999).expect("not yet").is_empty(),
        "less than ten minutes since the last edit"
    );
    insert(s, view, 0, "second ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert!(
        s.run_due_versions(600_000).expect("timer reset").is_empty(),
        "the new edit restarts the ten minutes"
    );
    assert!(s.run_due_versions(1_199_999).expect("not yet").is_empty());
    assert_eq!(
        s.run_due_versions(1_200_000).expect("due"),
        vec![regolith_markdown_workspace::VersionTrigger::Idle]
    );
    let log = git(dir.path(), &["log", "-1", "--format=%s"]);
    assert!(log.starts_with("Version — "), "{log}");
}

/// D268: closing the last window leaves a version, so a short session is still in history.
#[test]
fn req_git_5_closing_the_last_window_leaves_a_version() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let doc = sess(&mut *e.ws, w.session)
        .open_document(&vp("a.md"))
        .expect("open note");
    let view = sess(&mut *e.ws, w.session)
        .attach_view(w.window, doc)
        .expect("view");
    insert(sess(&mut *e.ws, w.session), view, 0, "edited ");
    assert_eq!(sess(&mut *e.ws, w.session).save(doc), Ok(SaveResult::Saved));
    assert_eq!(
        e.ws.close_window(w.window, None),
        Ok(WindowClosed::Closed {
            session_released: true
        })
    );
    let subject = git(dir.path(), &["log", "-1", "--format=%s"]);
    assert!(subject.starts_with("Version — "), "{subject}");
    assert!(git(dir.path(), &["log", "-1", "--format=%B"]).contains("Regolith-Snapshot:"));
}

/// D268: work staged outside the application is never swept into a version, and nothing to say
/// means no commit rather than an error.
#[test]
fn req_git_5_a_version_skips_staged_work_and_an_unchanged_tree() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n"), ("b.md", "two\n")]);
    let head_before = git(dir.path(), &["rev-parse", "HEAD"]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    // Nothing changed: Pin has nothing to commit and says so.
    assert!(s.pin_version(None).is_err());
    // Stage one note outside the app, then edit another.
    dir.write("a.md", b"staged\n").expect("write");
    git(dir.path(), &["add", "a.md"]);
    dir.write("b.md", b"edited\n").expect("write");
    assert!(s.pin_version(None).is_err(), "the index is not clean");
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head_before,
        "no version was made"
    );
    assert!(
        events(&*s).iter().any(
            |event| matches!(event, SessionEvent::HistoryNotice(text) if text.contains("staged"))
        ),
        "the skip is explained"
    );
    git(dir.path(), &["reset", "-q"]);
    let made = s.pin_version(Some("pinned")).expect("a version now");
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), made.0);
}

/// D4: a pin refused for staged work names the staged cause, not the note — while the notice
/// the timer paths rely on is still emitted exactly as before.
#[test]
fn req_git_5_pin_reports_the_staged_cause_instead_of_blaming_the_note() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n"), ("b.md", "two\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    dir.write("a.md", b"staged\n").expect("write");
    git(dir.path(), &["add", "a.md"]);
    dir.write("b.md", b"edited\n").expect("write");

    let refusal = s.pin_version(None).expect_err("the index is not clean");
    let text = format!("{refusal:?}");
    assert!(
        text.contains("staged"),
        "the refusal names the cause: {text}"
    );
    assert!(
        !text.contains("no change since the last version"),
        "the refusal must not blame the note: {text}"
    );
    assert!(
        events(&*s).iter().any(
            |event| matches!(event, SessionEvent::HistoryNotice(text) if text.contains("staged"))
        ),
        "the existing notice still stands"
    );
}

/// D4: turning history on over a repository whose first version is refused (here: staged
/// work in the adopted repository) does not announce "Version history is on." over the
/// refusal notice in the same batch. History itself is on; the first version is not made.
#[test]
fn req_git_1_enabling_history_does_not_mask_a_refused_first_version() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let options = SessionOptions {
        history: HistoryOptions {
            enabled: false,
            ..HistoryOptions::default()
        },
        ..SessionOptions::default()
    };
    let w =
        e.ws.open_vault(dir.path(), &options)
            .expect("open with history off");
    dir.write("a.md", b"staged\n").expect("write");
    git(dir.path(), &["add", "a.md"]);
    let s = sess(&mut *e.ws, w.session);
    assert!(!s.has_vcs(), "history off: no service yet");

    s.enable_history().expect("history itself turns on");
    assert!(s.has_vcs(), "the adopted repository is in use");
    assert_eq!(
        s.history_state(),
        regolith_markdown_workspace::HistoryState::On
    );
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head,
        "the refused first version made no commit"
    );
    let all_events = events(&*s);
    let notices: Vec<String> = all_events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::HistoryNotice(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        notices.iter().any(|text| text.contains("staged")),
        "the refusal notice stands: {notices:?}"
    );
    assert!(
        !notices
            .iter()
            .any(|text| text.as_str() == "Version history is on."),
        "no success announcement masks the refusal: {notices:?}"
    );
}

// ---- a save takes a version with it --------------------------------------------------------------

/// A manual save plus `sync_history(true)` leaves one version, and that version holds the file the
/// save wrote.
#[test]
fn req_his_7_a_manual_save_takes_a_version_when_sync_is_on() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "edited ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    let commit = s
        .sync_history(true)
        .expect("the sync runs")
        .expect("a save takes a version with it");
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), commit.0);
    let spec = format!("{}:a.md", commit.0);
    assert_eq!(
        git(dir.path(), &["show", spec.as_str()]),
        "edited one",
        "the version holds the saved file"
    );
    assert!(
        events(&*s).iter().any(|event| matches!(
            event,
            SessionEvent::VersionCreated {
                trigger: VersionTrigger::Save,
                ..
            }
        )),
        "the event names the save system"
    );
}

/// `history.sync_saves = false` leaves saving exactly as it was: no version follows a save.
#[test]
fn req_his_7_the_sync_setting_off_leaves_saving_alone() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let head_before = git(dir.path(), &["rev-parse", "HEAD"]);
    let options = SessionOptions {
        history: HistoryOptions {
            sync_saves: false,
            ..HistoryOptions::default()
        },
        ..SessionOptions::default()
    };
    let w =
        e.ws.open_vault(dir.path(), &options)
            .expect("open the vault");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "edited ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(s.sync_history(true), Ok(None));
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head_before,
        "no version was made"
    );
    assert!(
        !events(&*s)
            .iter()
            .any(|event| matches!(event, SessionEvent::VersionCreated { .. })),
        "nothing claims a version"
    );
}

/// Two timed syncs inside `save_throttle_ms` share one version; the next one past the window takes
/// another. The clock drives the window, as the workspace clock does in the application.
#[test]
fn req_his_7_timed_syncs_are_coalesced() {
    let mut e = env();
    let clock = e.clock.clone();
    let dir = git_vault(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    let base = git(dir.path(), &["rev-parse", "HEAD"]);

    // 09:30:00: the first timed sync commits.
    insert(s, view, 0, "first ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    let first = s
        .sync_history(false)
        .expect("the sync runs")
        .expect("the first timed sync commits");
    assert_ne!(first.0, base);

    // Ten seconds later a save is inside the window: no second commit.
    *clock.0.lock().expect("clock lock") = dt_s(2026, 10, 15, 9, 30, 10);
    insert(s, view, 0, "second ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(
        s.sync_history(false),
        Ok(None),
        "inside save_throttle_ms nothing is committed"
    );
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), first.0);

    // Past the window the next timed save commits again.
    *clock.0.lock().expect("clock lock") = dt_s(2026, 10, 15, 9, 30, 31);
    insert(s, view, 0, "third ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    let third = s
        .sync_history(false)
        .expect("the sync runs")
        .expect("past the window it commits");
    assert_ne!(third.0, first.0);
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), third.0);
    assert_eq!(git(dir.path(), &["rev-list", "--count", "HEAD"]), "3");
}

/// Work staged outside the application is refused by the ordinary version path, with the notice
/// that path already publishes; the save itself is unaffected.
#[test]
fn req_his_7_a_dirty_index_is_refused_with_the_existing_notice() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n"), ("b.md", "two\n")]);
    let head_before = git(dir.path(), &["rev-parse", "HEAD"]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    // A change staged outside the app, then a save inside it.
    dir.write("b.md", b"staged\n").expect("write");
    git(dir.path(), &["add", "b.md"]);
    insert(s, view, 0, "edited ");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(
        s.sync_history(true),
        Ok(None),
        "a version must not sweep up work staged outside the app"
    );
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD"]),
        head_before,
        "no version was made"
    );
    assert!(
        events(&*s).iter().any(|event| matches!(
            event,
            SessionEvent::HistoryNotice(text) if text.contains("staged")
        )),
        "the existing notice explains the skip"
    );
}

/// D268 §6: a vault with no repository asks once; **Not now** is remembered; turning it on creates
/// the repository inside the vault and makes a first version with an unborn HEAD.
#[test]
fn req_git_1_the_ask_is_remembered_and_turning_on_creates_the_vaults_own_repository() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "one\n")]);
    let w = open(&mut e, &dir);
    {
        let s = sess(&mut *e.ws, w.session);
        assert_eq!(
            s.history_state(),
            regolith_markdown_workspace::HistoryState::NeedsAsk
        );
        assert!(!s.has_vcs());
        s.decline_history().expect("decline");
        // D269: the other no-service branch — history is on in the options but no repository
        // exists yet, so the refusal points at the pane instead of blaming the note.
        let refusal = s
            .pin_version(None)
            .expect_err("declined, so nothing can be pinned");
        assert!(
            format!("{refusal:?}").contains("Version history is not running for this vault"),
            "{refusal:?}"
        );
        assert_eq!(
            s.history_state(),
            regolith_markdown_workspace::HistoryState::Declined
        );
    }
    assert_eq!(
        dir.read(".regolith/history.toml").expect("history file"),
        b"asked = true\ndeclined = true\nlast_thinned_secs = 0\n"
    );
    // A fresh workspace over the same folder does not ask again.
    let mut e2 = env();
    let w2 = open(&mut e2, &dir);
    let s2 = sess(&mut *e2.ws, w2.session);
    assert_eq!(
        s2.history_state(),
        regolith_markdown_workspace::HistoryState::Declined
    );
    s2.enable_history().expect("turn on");
    assert_eq!(
        s2.history_state(),
        regolith_markdown_workspace::HistoryState::On
    );
    assert!(
        dir.path().join(".git").is_dir(),
        "the repository is at the root"
    );
    assert!(
        s2.has_vcs(),
        "the session uses the repository it just created"
    );
    assert!(
        !git(dir.path(), &["status", "--porcelain"]).contains("a.md"),
        "the first version tracked the note"
    );
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Version — vault created"
    );
}

/// Owner, 2026-12-22 (D360): a repository that was there before Regolith gets no commit until the person says yes. The
/// question is asked once, and no is remembered.
#[test]
fn req_git_1_a_repository_that_was_there_is_used_only_after_a_yes() {
    use regolith_markdown_workspace::HistoryState;
    let mut e = env();
    let dir = unanswered_git_vault(&[("a.md", "one\n")]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    dir.write("a.md", b"two\n")
        .expect("a change of the person's own");
    {
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        assert!(!s.has_vcs());
        assert_eq!(s.history_state(), HistoryState::NeedsAsk);
        assert!(s.pin_version(None).is_err(), "nothing can be pinned yet");
        s.decline_history().expect("not now");
        assert_eq!(s.history_state(), HistoryState::Declined);
    }
    let mut e2 = env();
    let w2 = open(&mut e2, &dir);
    let s2 = sess(&mut *e2.ws, w2.session);
    assert_eq!(s2.history_state(), HistoryState::Declined, "asked once");
    assert!(!s2.has_vcs());
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);

    s2.enable_history().expect("yes");
    assert_eq!(s2.history_state(), HistoryState::On);
    assert_eq!(
        git(dir.path(), &["rev-parse", "HEAD~1"]),
        head,
        "the first version follows the person's own commits"
    );
    assert_ne!(
        git(dir.path(), &["log", "-1", "--format=%s"]),
        "Version — vault created",
        "the vault was there before"
    );
    let mut e3 = env();
    let w3 = open(&mut e3, &dir);
    let s3 = sess(&mut *e3.ws, w3.session);
    assert_eq!(s3.history_state(), HistoryState::On, "yes is remembered");
}

/// D360: a second launch with version history switched on is not an answer either.
#[test]
fn req_git_1_a_second_launch_does_not_answer_for_a_repository_that_was_there() {
    use regolith_markdown_workspace::HistoryState;
    let mut e = env();
    let dir = unanswered_git_vault(&[("a.md", "one\n")]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let off = SessionOptions {
        history: HistoryOptions {
            enabled: false,
            ..HistoryOptions::default()
        },
        ..SessionOptions::default()
    };
    let w = open_with(&mut e, &dir, &off);
    assert_eq!(
        sess(&mut *e.ws, w.session).history_state(),
        HistoryState::Off
    );
    dir.write("a.md", b"two\n").expect("write");
    let again = open(&mut e, &dir);
    assert!(!again.created_session);
    let s = sess(&mut *e.ws, w.session);
    assert_eq!(s.history_state(), HistoryState::NeedsAsk);
    assert!(!s.has_vcs());
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
}

/// D268 §6.4: switching Version history off detaches the service and never deletes `.git`.
#[test]
fn req_git_1_switching_history_off_leaves_the_repository_alone() {
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(s.has_vcs());
    let mut options = SessionOptions::default().history;
    options.enabled = false;
    s.set_history_options(options).expect("off");
    assert!(!s.has_vcs());
    assert_eq!(
        s.history_state(),
        regolith_markdown_workspace::HistoryState::Off
    );
    // D269: Pin has no service to write to, and the refusal names the cause rather than claiming
    // nothing changed since a version that does not exist.
    let refusal = s.pin_version(None).expect_err("nothing can be pinned");
    assert!(
        format!("{refusal:?}").contains("Version history is off for this vault"),
        "{refusal:?}"
    );
    assert!(dir.path().join(".git").is_dir());
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let view = s.attach_view(w.window, doc).expect("view");
    insert(s, view, 0, "edited ");
    assert!(s.run_due_snapshots(600_000).expect("no service").is_empty());
    assert!(s.run_due_versions(600_000).expect("no service").is_empty());
}

// ---- REQ-VLT-5: external changes meet the document model ---------------------------------------

const FIVE: &str = "one\ntwo\nthree\nfour\nfive\n";

#[test]
fn req_vlt_5_a_clean_buffer_reloads_silently_when_the_file_changes() {
    let mut e = env();
    let dir = vault_with(&[("a.md", FIVE)]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    dir.write("a.md", b"changed outside\n").expect("write");
    pump_until(s, "the clean buffer reloads", |s| {
        s.editor(doc).map(|ed| ed.text()) == Some("changed outside\n".to_string())
    });
    assert!(!s.document(doc).expect("doc").dirty);
    assert_eq!(text_of(&*s, v), "changed outside\n");
    assert!(events(&*s).contains(&SessionEvent::DocumentReloaded(doc)));
}

#[test]
fn req_vlt_5_a_dirty_buffer_with_an_external_change_is_three_way_merged() {
    let mut e = env();
    let dir = vault_with(&[("a.md", FIVE)]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "my ");
    dir.write("a.md", "one\ntwo\nthree\nfour\nFIVE\n".as_bytes())
        .expect("write");
    assert_eq!(s.save(doc), Ok(SaveResult::SavedAfterMerge));
    let expected = "my one\ntwo\nthree\nfour\nFIVE\n";
    assert_eq!(text_of(&*s, v), expected, "both changes are in the buffer");
    assert_eq!(
        dir.read("a.md").expect("read"),
        expected.as_bytes(),
        "and on disk"
    );
    assert!(!s.document(doc).expect("doc").dirty);
    assert!(events(&*s).contains(&SessionEvent::DocumentMerged(doc)));
}

#[test]
fn req_vlt_5_a_conflict_waits_for_the_user_and_each_choice_does_what_it_says() {
    for choice in ["reload", "overwrite", "copy"] {
        let mut e = env();
        let dir = vault_with(&[("a.md", FIVE)]);
        let w = open(&mut e, &dir);
        let s = sess(&mut *e.ws, w.session);
        let doc = s.open_document(&vp("a.md")).expect("open");
        let v = s.attach_view(w.window, doc).expect("view");
        s.set_view_selections(v, vec![Selection::caret(4)]);
        insert(s, v, 4, "MINE ");
        dir.write("a.md", "one\nTHEIRS\nthree\nfour\nfive\n".as_bytes())
            .expect("write");
        assert_eq!(s.save(doc), Ok(SaveResult::Conflict), "{choice}");
        assert_eq!(
            dir.read("a.md").expect("read"),
            b"one\nTHEIRS\nthree\nfour\nfive\n",
            "a conflict writes nothing"
        );
        assert!(s.document(doc).expect("doc").in_conflict);
        let sides = s.conflict(doc).expect("the sides");
        assert_eq!(
            (sides.base.as_str(), sides.mine.as_str()),
            (FIVE, "one\nMINE two\nthree\nfour\nfive\n")
        );
        assert_eq!(sides.theirs, "one\nTHEIRS\nthree\nfour\nfive\n");
        let choice_value = match choice {
            "reload" => ConflictChoice::Reload,
            "overwrite" => ConflictChoice::Overwrite,
            _ => ConflictChoice::SaveCopy(vp("a (my version).md")),
        };
        s.resolve_conflict(doc, choice_value).expect("resolve");
        assert!(!s.document(doc).expect("doc").in_conflict);
        match choice {
            "reload" => {
                assert_eq!(text_of(&*s, v), sides.theirs);
                assert!(!s.document(doc).expect("doc").dirty);
            }
            "overwrite" => assert_eq!(dir.read("a.md").expect("read"), sides.mine.as_bytes()),
            _ => {
                assert_eq!(
                    dir.read("a (my version).md").expect("read"),
                    sides.mine.as_bytes()
                );
                assert_eq!(
                    text_of(&*s, v),
                    sides.theirs,
                    "[A] the buffer then shows the disk version"
                );
            }
        }
    }
}

#[test]
fn req_vlt_5_saving_a_clean_document_writes_nothing() {
    let mut e = env();
    let dir = vault_with(&[("a.md", FIVE)]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let before = tree_digest(dir.path()).expect("digest");
    assert_eq!(s.save(doc), Ok(SaveResult::Unchanged));
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "INV-NOWRITE: not even the modification time changes"
    );
}

#[test]
fn req_vlt_5_three_way_merge_follows_the_line_rules() {
    let base = "a\nb\nc\nd\ne\n";
    let clean = |m: Merge3, expected: &str| assert_eq!(m, Merge3::Clean(expected.to_string()));
    clean(
        merge3(base, "A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n"),
        "A\nb\nc\nd\nE\n",
    );
    clean(
        merge3(base, "a\nX\nc\nd\ne\n", "a\nX\nc\nd\ne\n"),
        "a\nX\nc\nd\ne\n",
    );
    clean(merge3(base, base, "a\nb\nC\nd\ne\n"), "a\nb\nC\nd\ne\n");
    clean(merge3(base, "a\nb\nC\nd\ne\n", base), "a\nb\nC\nd\ne\n");
    clean(
        merge3(base, "b\nc\nd\ne\n", "a\nb\nc\nd\nE\n"),
        "b\nc\nd\nE\n",
    );
    clean(
        merge3(base, "a\nb\nnew\nc\nd\ne\n", "a\nb\nc\nd\nE\n"),
        "a\nb\nnew\nc\nd\nE\n",
    );
    clean(merge3(base, "a\nb\nd\ne\n", "a\nb\nd\ne\n"), "a\nb\nd\ne\n");
    clean(merge3(base, base, base), base);
    clean(
        merge3(
            "a\r\nb\r\nc\r\nd\r\ne\r\n",
            "A\r\nb\r\nc\r\nd\r\ne\r\n",
            "a\r\nb\r\nc\r\nd\r\nE\r\n",
        ),
        "A\r\nb\r\nc\r\nd\r\nE\r\n",
    );
    clean(
        merge3("a\nb\nc\nd\ne", "A\nb\nc\nd\ne", "a\nb\nc\nd\nE"),
        "A\nb\nc\nd\nE",
    );
    let conflict = |m: Merge3| assert_eq!(m, Merge3::Conflict { regions: 1 });
    conflict(merge3(base, "a\nb\nX\nd\ne\n", "a\nb\nY\nd\ne\n"));
    conflict(merge3(base, "a\nB\nc\nd\ne\n", "a\nb\nC\nd\ne\n"));
    conflict(merge3("a\nb\n", "a\nx\nb\n", "a\ny\nb\n"));
    conflict(merge3(base, "a\nb\nd\ne\n", "a\nb\nC\nd\ne\n"));
}

// ---- REQ-DAILY and AC-DAILY-1 --------------------------------------------------------------------

fn open_with(e: &mut Env, dir: &TempDir, options: &SessionOptions) -> OpenedWindow {
    e.ws.open_vault(dir.path(), options)
        .expect("open the vault")
}

#[test]
fn req_daily_1_opening_todays_note_writes_nothing_until_the_user_types() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let before = tree_digest(dir.path()).expect("digest");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let note = s
        .open_daily_note(w.window, None)
        .expect("open today's note");
    assert_eq!(note.path, vp("2026-10-15.md"), "the clock says 2026-10-15");
    let info = s.document(note.doc).expect("doc");
    assert!(
        info.unsaved_new && !info.dirty,
        "a new note exists first as an unsaved buffer"
    );
    assert_eq!(
        s.close_view(note.view, None),
        Ok(ViewClosed::Closed {
            document_released: true
        }),
        "untouched: no prompt"
    );
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "AC-DAILY-1: the tree is identical"
    );
    // Typing creates it.
    let again = sess(&mut *e.ws, w.session)
        .open_daily_note(w.window, None)
        .expect("open again");
    let s = sess(&mut *e.ws, w.session);
    insert(s, again.view, 0, "- first thought\n");
    assert_eq!(
        dir.read("2026-10-15.md")
            .expect("the first edit created the file"),
        b"- first thought\n"
    );
    assert!(!s.document(again.doc).expect("doc").unsaved_new);
}

#[test]
fn req_note_11_opening_a_monthly_note_writes_nothing_and_is_idempotent() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let before = tree_digest(dir.path()).expect("digest");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let note = s
        .open_monthly_note(w.window, None)
        .expect("open this month");
    assert_eq!(
        note.path,
        vp("Monthly/2026-10.md"),
        "the clock says 2026-10"
    );
    assert!(
        s.document(note.doc).expect("doc").unsaved_new,
        "a new monthly note is an unsaved buffer"
    );
    let again = sess(&mut *e.ws, w.session)
        .open_monthly_note(w.window, None)
        .expect("open again");
    assert_eq!((note.doc, note.view), (again.doc, again.view));
    assert_eq!(
        tree_digest(dir.path()).expect("digest"),
        before,
        "INV-NOWRITE: opening a dated note writes nothing"
    );
    // Typing creates it; the next month gets a different document.
    insert(sess(&mut *e.ws, w.session), again.view, 0, "- month\n");
    assert_eq!(
        dir.read("Monthly/2026-10.md").expect("the edit created it"),
        b"- month\n"
    );
    *e.clock.0.lock().expect("lock") = dt(2026, 11, 1, 9, 30);
    let next = sess(&mut *e.ws, w.session)
        .open_monthly_note(w.window, None)
        .expect("open next month");
    assert_eq!(next.path, vp("Monthly/2026-11.md"));
    assert_ne!(next.doc, note.doc);
}

#[test]
fn req_daily_3_opening_a_vault_never_creates_a_daily_note() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let before = dir.list().expect("list");
    let options = SessionOptions {
        daily: DailySettings {
            folder: "Daily".to_string(),
            format: "YYYY/MM/YYYY-MM-DD".to_string(),
        },
        ..SessionOptions::default()
    };
    let _w = open_with(&mut e, &dir, &options);
    assert_eq!(
        dir.list().expect("list"),
        before,
        "INV-NOWRITE: no daily note, no folder"
    );
}

#[test]
fn req_daily_3_invoking_the_command_twice_opens_the_same_note_and_midnight_moves_on() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    *e.clock.0.lock().expect("lock") = dt(2026, 10, 15, 23, 59);
    let s = sess(&mut *e.ws, w.session);
    let first = s.open_daily_note(w.window, None).expect("open");
    let second = s.open_daily_note(w.window, None).expect("open");
    assert_eq!(
        (first.doc, first.view),
        (second.doc, second.view),
        "the same note, the same tab"
    );
    *e.clock.0.lock().expect("lock") = dt(2026, 10, 16, 0, 1);
    let third = sess(&mut *e.ws, w.session)
        .open_daily_note(w.window, None)
        .expect("open");
    assert_eq!(
        third.path,
        vp("2026-10-16.md"),
        "today is asked for each time and never cached (REQ-DAILY-2)"
    );
    assert_ne!(third.doc, first.doc);
}

#[test]
fn req_daily_3_a_new_daily_note_is_prefilled_from_the_template() {
    let mut e = env();
    let dir = vault_with(&[(
        "Templates/daily.md",
        "# {{title}}\nYear {{date:YYYY}}, {{time}}\n",
    )]);
    let options = SessionOptions {
        daily: DailySettings {
            folder: "Daily".to_string(),
            format: "YYYY-MM-DD".to_string(),
        },
        daily_template: Some(vp("Templates/daily.md")),
        ..SessionOptions::default()
    };
    let w = open_with(&mut e, &dir, &options);
    let s = sess(&mut *e.ws, w.session);
    let note = s.open_daily_note(w.window, None).expect("open");
    assert_eq!(note.path, vp("Daily/2026-10-15.md"));
    assert_eq!(
        text_of(&*s, note.view),
        "# 2026-10-15\nYear 2026, 09:30\n",
        "[A] the title of a daily note is its file name"
    );
    assert!(
        !s.document(note.doc).expect("doc").dirty,
        "template text is not an edit"
    );
    assert!(
        dir.read("Daily/2026-10-15.md").is_err(),
        "and nothing is written for it (REQ-DAILY-3)"
    );
}

/// D9-unsaved-new: a dated note buffer created from its template, whose path another
/// device/app creates before the first edit, goes through the ordinary merge flow against
/// the template base instead of a hard already-exists error stranding the buffer. The two
/// sides edit different regions here, so the three-way merge is clean and the save lands.
#[test]
fn req_daily_3_an_external_creation_of_a_new_daily_note_merges_instead_of_stranding_the_buffer() {
    let mut e = env();
    let dir = vault_with(&[("Templates/daily.md", "# {{title}}\nYear {{date:YYYY}}\n")]);
    let options = SessionOptions {
        daily: DailySettings {
            folder: "Daily".to_string(),
            format: "YYYY-MM-DD".to_string(),
        },
        daily_template: Some(vp("Templates/daily.md")),
        ..SessionOptions::default()
    };
    let w = open_with(&mut e, &dir, &options);
    let note = sess(&mut *e.ws, w.session)
        .open_daily_note(w.window, None)
        .expect("open");
    assert_eq!(note.path, vp("Daily/2026-10-15.md"));
    // Another device creates today's note from the same template, plus its own line.
    dir.write(
        "Daily/2026-10-15.md",
        b"# 2026-10-15\nYear 2026\n- from another device\n",
    )
    .expect("external creation");

    // The user edits their own buffer at the top; the first edit saves, through the merge.
    let s = sess(&mut *e.ws, w.session);
    insert(s, note.view, 0, "- mine\n");
    let merged = "- mine\n# 2026-10-15\nYear 2026\n- from another device\n";
    assert_eq!(
        dir.read("Daily/2026-10-15.md").expect("the merged file"),
        merged.as_bytes(),
        "both sides survive the clean merge"
    );
    assert_eq!(
        text_of(&*s, note.view),
        merged,
        "the buffer shows the merge"
    );
    let info = s.document(note.doc).expect("doc");
    assert!(!info.unsaved_new, "the note is saved now, not stranded new");
    assert!(!info.dirty);
    assert!(
        s.conflict(note.doc).is_none(),
        "a clean merge is no conflict"
    );
    assert!(
        events(&*s).iter().any(|event| matches!(
            event,
            SessionEvent::DocumentMerged(doc) if *doc == note.doc
        )),
        "the merge is announced like an ordinary one"
    );
}

#[test]
fn req_daily_1_folders_changed_in_an_open_vault_are_used_at_once() {
    let mut e = env();
    let dir = vault_with(&[("Forms/Day.md", "# {{title}}\n"), ("Forms/Other.md", "x\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let daily = DailySettings {
        folder: "Journal".to_string(),
        format: "YYYY/YYYY-MM-DD".to_string(),
    };
    s.set_folders(daily.clone(), Some(vp("Forms/Day.md")), "Forms")
        .expect("allowed");
    assert_eq!(s.template_folder(), "Forms");
    assert_eq!(
        s.templates().expect("templates"),
        vec![vp("Forms/Day.md"), vp("Forms/Other.md")]
    );
    let note = s.open_daily_note(w.window, None).expect("today's note");
    let path = s.document(note.doc).expect("document").path;
    assert!(path.as_str().starts_with("Journal/2"), "{path:?}");
    s.save(note.doc)
        .expect("a folder that does not exist yet is made");
    // A refused folder changes nothing.
    assert!(s.set_folders(daily, None, ".obsidian/templates").is_err());
    assert_eq!(s.template_folder(), "Forms");
}

#[test]
fn req_daily_2_previous_and_next_cross_gaps_in_the_dates() {
    let mut e = env();
    let dir = vault_with(&[
        ("2026-10-01.md", "x\n"),
        ("2026-10-05.md", "x\n"),
        ("2026-10-09.md", "x\n"),
        ("2026-10-3-not-daily.md", "x\n"),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let next = s
        .open_neighbour_daily_note(w.window, date(2026, 10, 5), DayDirection::Next)
        .expect("next")
        .expect("a later note");
    assert_eq!(next.path, vp("2026-10-09.md"));
    let prev = s
        .open_neighbour_daily_note(w.window, date(2026, 10, 5), DayDirection::Previous)
        .expect("previous")
        .expect("an earlier note");
    assert_eq!(prev.path, vp("2026-10-01.md"));
    assert_eq!(
        s.open_neighbour_daily_note(w.window, date(2026, 10, 9), DayDirection::Next),
        Ok(None)
    );
}

// ---- REQ-TPL ---------------------------------------------------------------------------------------

#[test]
fn req_tpl_folder_1_templates_folder_is_found_without_setting() {
    // D260 (SURF-1): with the default setting and no note in `.regolith/templates`, the vault's own
    // `Templates/` is the template folder; its notes are template paths, other notes are not.
    let mut e = env();
    let dir = vault_with(&[
        ("Templates/Daily.md", "# {{date}}\n- [ ] plan\n"),
        ("Templates/Meeting.md", "# Meeting\n"),
        ("Templates/readme.txt", "not a template\n"),
        ("notes/a.md", "- [ ] real\n"),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert_eq!(s.template_folder(), "Templates");
    assert_eq!(
        s.templates(),
        Ok(vec![vp("Templates/Daily.md"), vp("Templates/Meeting.md")])
    );
    assert!(s.is_template_path(&vp("Templates/Daily.md")));
    assert!(!s.is_template_path(&vp("notes/a.md")));
    assert!(!s.is_template_path(&vp("TemplatesX/a.md")));
    // An empty default folder still gives way to `Templates/`.
    let dir2 = vault_with(&[
        (".regolith/templates/readme.txt", "x\n"),
        ("Templates/t.md", "t\n"),
    ]);
    let mut e2 = env();
    let w2 = open(&mut e2, &dir2);
    assert_eq!(sess(&mut *e2.ws, w2.session).template_folder(), "Templates");
}

#[test]
fn req_tpl_1_the_template_folder_is_a_setting_and_obsidian_is_never_read() {
    let mut e = env();
    let dir = vault_with(&[
        (".regolith/templates/b.md", "b\n"),
        (".regolith/templates/a.md", "a\n"),
        (".regolith/templates/readme.txt", "not a template\n"),
        ("Templates/meeting.md", "m\n"),
        (".obsidian/templates/secret.md", "s\n"),
    ]);
    let w = open(&mut e, &dir);
    assert_eq!(
        sess(&mut *e.ws, w.session).templates(),
        Ok(vec![
            vp(".regolith/templates/a.md"),
            vp(".regolith/templates/b.md")
        ])
    );
    let other = SessionOptions {
        template_folder: "Templates".to_string(),
        ..SessionOptions::default()
    };
    let mut e2 = env();
    let w2 = open_with(&mut e2, &dir, &other);
    assert_eq!(
        sess(&mut *e2.ws, w2.session).templates(),
        Ok(vec![vp("Templates/meeting.md")])
    );
    let forbidden = SessionOptions {
        template_folder: ".obsidian/templates".to_string(),
        ..SessionOptions::default()
    };
    let mut e3 = env();
    assert!(
        matches!(
            e3.ws.open_vault(dir.path(), &forbidden),
            Err(WorkspaceError::InvalidSetting(_))
        ),
        "[A]"
    );
    let missing = SessionOptions {
        template_folder: "Nowhere".to_string(),
        ..SessionOptions::default()
    };
    let mut e4 = env();
    let w4 = open_with(&mut e4, &dir, &missing);
    assert_eq!(
        sess(&mut *e4.ws, w4.session).templates(),
        Ok(vec![]),
        "a missing folder is an empty list"
    );
}

/// W1 (residuals I): every escaping template-folder spelling refuses the vault open at
/// acceptance level — absolute, `..` components anywhere, and a first component of
/// `.obsidian` reached through `..` — with `InvalidSetting`, and the refusal creates no
/// session (a later default open is still the first, creating one). The predicate itself
/// is unit-pinned in `workspace_impl.rs`; this pins the open-path enforcement.
#[test]
fn req_tpl_5_an_escaping_template_folder_refuses_the_vault_open() {
    let dir = vault_with(&[("a.md", "alpha\n")]);
    for folder in ["../outside", "/abs", "Templates/../.obsidian", "a/../../b"] {
        let mut e = env();
        let options = SessionOptions {
            template_folder: folder.to_string(),
            ..SessionOptions::default()
        };
        assert!(
            matches!(
                e.ws.open_vault(dir.path(), &options),
                Err(WorkspaceError::InvalidSetting(_))
            ),
            "{folder:?} must refuse the open"
        );
        let opened = open(&mut e, &dir);
        assert!(
            opened.created_session,
            "{folder:?}: the refusal created no session to join"
        );
    }
}

#[test]
fn req_tpl_3_inserting_a_template_is_one_undoable_transaction() {
    let mut e = env();
    let dir = vault_with(&[
        ("note.md", "Hello\n"),
        (
            ".regolith/templates/stamp.md",
            "Written {{date}} at {{time}} for {{title}}\n",
        ),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("note.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    s.set_view_selections(v, vec![Selection::caret(6)]);
    s.insert_template(v, &vp(".regolith/templates/stamp.md"))
        .expect("insert");
    assert_eq!(
        text_of(&*s, v),
        "Hello\nWritten 2026-10-15 at 09:30 for note\n",
        "variables expanded once, at insertion"
    );
    assert!(s.undo(v).expect("undo").is_some());
    assert_eq!(
        text_of(&*s, v),
        "Hello\n",
        "one undo removes the whole insertion"
    );
}

#[test]
fn req_tpl_4_a_template_with_frontmatter_adds_only_the_missing_keys() {
    let mut e = env();
    let dir = vault_with(&[
        ("note.md", "---\ntitle: Mine\n---\nBody\n"),
        (
            ".regolith/templates/t.md",
            "---\ntitle: Template\ntags: x\n---\nFrom template\n",
        ),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("note.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    s.set_view_selections(v, vec![Selection::caret(25)]);
    s.insert_template(v, &vp(".regolith/templates/t.md"))
        .expect("insert");
    let text = text_of(&*s, v);
    assert!(
        text.contains("title: Mine") && !text.contains("title: Template"),
        "existing keys win: {text:?}"
    );
    assert!(
        text.contains("tags: x") && text.contains("From template") && text.starts_with("---\n"),
        "{text:?}"
    );
    assert_eq!(
        text.matches("---\n").count(),
        2,
        "one frontmatter block, not two: {text:?}"
    );
    s.undo(v).expect("undo");
    assert_eq!(text_of(&*s, v), "---\ntitle: Mine\n---\nBody\n");
}

#[test]
fn req_tpl_3_a_new_note_from_a_template_is_written_with_the_expanded_text() {
    let mut e = env();
    let dir = vault_with(&[(
        ".regolith/templates/plan.md",
        "# {{title}}\nStarted {{date}}\n",
    )]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let note = s
        .new_note_from_template(w.window, &vp("Plan.md"), &vp(".regolith/templates/plan.md"))
        .expect("new note");
    assert_eq!(note.path, vp("Plan.md"));
    assert_eq!(
        dir.read("Plan.md").expect("read"),
        b"# Plan\nStarted 2026-10-15\n"
    );
    assert_eq!(text_of(&*s, note.view), "# Plan\nStarted 2026-10-15\n");
    let again =
        s.new_note_from_template(w.window, &vp("Plan.md"), &vp(".regolith/templates/plan.md"));
    assert!(
        matches!(
            again,
            Err(WorkspaceError::Vault(VaultError::AlreadyExists(_)))
        ),
        "[A] an existing note is never overwritten"
    );
}

// ---- REQ-IMG-2: a batch run through the session (D89) ----------------------------------------------

#[test]
fn req_img_2_a_batch_run_equals_its_dry_run_and_links_follow_extension_changes() {
    use regolith_markdown_media::{
        BatchItem, BatchOp, Raster, RasterFormat, encode_png, plan_batch,
    };
    let mut e = env();
    // A PNG and a note that embeds it. The vault is a repository, so the batch takes a snapshot first.
    let png = encode_png(&Raster::from_fn(8, 6, |x, y| {
        [x as u8 * 30, y as u8 * 40, 90, 255]
    }));
    let dir = git_vault(&[("ref.md", "see ![[pic.png]] here\n")]);
    dir.write("pic.png", &png).expect("write the image");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let op = BatchOp::Convert(RasterFormat::WebP);
    // The dry run: the same plan the session builds from the vault's files.
    let existing: Vec<String> = vec!["pic.png".to_string(), "ref.md".to_string()];
    let items: Vec<BatchItem> = existing
        .iter()
        .map(|p| BatchItem { path: p.clone() })
        .collect();
    let plan = plan_batch(&items, &existing, &op);
    let planned: Vec<(String, String)> = plan
        .steps
        .iter()
        .map(|st| {
            (
                st.path.clone(),
                st.new_path.clone().expect("a conversion renames the file"),
            )
        })
        .collect();
    let report = s.image_batch(&op).expect("the batch runs");
    assert!(
        report.failed.is_empty(),
        "no step fails: {:?}",
        report.failed
    );
    assert_eq!(
        report.converted, planned,
        "the run does exactly what the dry run listed"
    );
    assert!(
        dir.path().join("pic.webp").exists(),
        "the converted file exists"
    );
    assert!(!dir.path().join("pic.png").exists(), "the old file is gone");
    assert_eq!(
        dir.read("ref.md").expect("read"),
        b"see ![[pic.webp]] here\n",
        "the link follows the extension change"
    );
    let snapshots = s.snapshots().expect("snapshots");
    assert_eq!(snapshots.len(), 1, "one snapshot, taken before the batch");
    assert_eq!(
        snapshots[0].trigger,
        SnapshotTrigger::BeforeBulk("image batch".to_string())
    );
    let before = s
        .file_at(&snapshots[0].commit, &vp("pic.png"))
        .expect("file_at")
        .expect("the PNG was in the snapshot");
    assert_eq!(before, png, "the snapshot holds the PNG exactly as it was");
}

#[test]
fn req_img_4_replacing_an_image_takes_a_snapshot_before_it_overwrites() {
    let mut e = env();
    let dir = git_vault(&[("pic.png", "old pixels\n")]);
    // An uncommitted change, so there is something for the snapshot to hold.
    dir.write("pic.png", b"old pixels v2\n").expect("write");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    s.replace_image(&vp("pic.png"), b"new pixels\n")
        .expect("the replace runs");
    let snapshots = s.snapshots().expect("snapshots");
    assert_eq!(snapshots.len(), 1, "one snapshot, taken before the replace");
    assert_eq!(
        snapshots[0].trigger,
        SnapshotTrigger::BeforeBulk("image replace".to_string())
    );
    let before = s
        .file_at(&snapshots[0].commit, &vp("pic.png"))
        .expect("file_at")
        .expect("the image was in the snapshot");
    assert_eq!(
        before, b"old pixels v2\n",
        "the snapshot holds the pixels before the replace"
    );
    assert_eq!(
        dir.read("pic.png").expect("read"),
        b"new pixels\n",
        "and the disk holds the new pixels"
    );
}

// ---- REQ-VLT-8, AC-VLT-1: opening, indexing and browsing leave the vault unchanged (0.2.27) -----------
/// A digest of the vault's own files: paths, sizes, modification times and bytes. The derived folder
/// `.regolith` is left out, because the index writes its cache there by design (REQ-WIN-6).
fn user_tree_digest(root: &Path) -> u64 {
    fn gather(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path
                .strip_prefix(root)
                .ok()
                .and_then(|p| p.components().next())
                .is_some_and(|c| c.as_os_str() == ".regolith")
            {
                continue;
            }
            if path.is_dir() {
                gather(&path, root, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    gather(root, root, &mut files);
    files.sort();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for path in &files {
        feed(
            path.strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .as_bytes(),
        );
        let meta = std::fs::metadata(path).expect("metadata");
        feed(&meta.len().to_be_bytes());
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        feed(&mtime.to_be_bytes());
        feed(&std::fs::read(path).expect("read"));
    }
    hash
}

#[test]
fn req_vlt_8_opening_indexing_and_browsing_leave_the_vault_tree_unchanged() {
    let dir = vault_with(&[
        ("a.md", "# Alpha\n\nSee [[b]].\n"),
        ("b.md", "Bravo\n"),
        ("folder/c.md", "Charlie #tag\n"),
    ]);
    let before = user_tree_digest(dir.path());
    let mut e = env();
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let names: Vec<String> = s
        .index()
        .notes()
        .iter()
        .map(|n| n.path.as_str().to_string())
        .collect();
    assert!(
        names.iter().any(|n| n == "a.md") && names.iter().any(|n| n == "folder/c.md"),
        "the index sees the notes: {names:?}"
    );
    assert_eq!(
        user_tree_digest(dir.path()),
        before,
        "the vault's own files are not changed by opening or indexing"
    );
}

#[test]
fn req_win_1_a_window_lists_reads_and_resolves_through_the_session() {
    // D101: the window holds no vault of its own, so the session answers the file list, a raw read and a link.
    let mut e = env();
    let dir = vault_with(&[
        ("a.md", "see [[b]]\n"),
        ("b.md", "bee\n"),
        ("doc.pdf", "%PDF-1.4 not really"),
    ]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let listed: Vec<String> = s
        .list_files()
        .expect("list")
        .iter()
        .map(|f| f.path.as_str().to_string())
        .collect();
    assert!(
        listed.contains(&"a.md".to_string()) && listed.contains(&"doc.pdf".to_string()),
        "{listed:?}"
    );
    let file = s.read_file(&vp("doc.pdf")).expect("raw read");
    assert_eq!(file.bytes, b"%PDF-1.4 not really".to_vec());
    assert!(matches!(
        s.read_file(&vp("missing.md")),
        Err(WorkspaceError::Vault(VaultError::NotFound(_)))
    ));
    assert_eq!(
        s.resolve_link(&vp("a.md"), "b"),
        regolith_markdown_vault_core::Resolution::Resolved(vp("b.md"))
    );
    assert_eq!(
        s.resolve_link(&vp("a.md"), "nothing here"),
        regolith_markdown_vault_core::Resolution::Unresolved
    );
}

#[cfg(unix)]
#[test]
fn req_win_4b_no_lock_file_is_written_into_a_directory_other_users_can_open() {
    use std::os::unix::fs::PermissionsExt;
    let runtime = TempDir::new("runtime-open").expect("temp dir");
    std::fs::set_permissions(runtime.path(), std::fs::Permissions::from_mode(0o755))
        .expect("chmod");
    let options = InstanceOptions {
        runtime_dir: runtime.path().to_path_buf(),
        user: "alice".to_string(),
    };
    let request = LaunchRequest {
        vault: None,
        new_window: false,
        note: None,
        loose: false,
        files: Vec::new(),
        test_vault: false,
    };
    match acquire_instance(&options, &request) {
        Err(WorkspaceError::Ipc(why)) => assert!(why.contains("open to other users"), "{why}"),
        Err(other) => panic!("a different error: {other:?}"),
        Ok(_) => panic!("a lock file was written into a directory other users can open"),
    }
    assert!(
        std::fs::read_dir(runtime.path())
            .expect("dir")
            .next()
            .is_none(),
        "nothing was written"
    );
    let mode = std::fs::metadata(runtime.path())
        .expect("dir")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755, "the directory is not ours to change");
}

#[cfg(unix)]
#[test]
fn req_win_4c_the_lock_file_is_readable_by_its_user_alone_and_its_secret_is_random() {
    use std::os::unix::fs::PermissionsExt;
    let mut secrets = Vec::new();
    let mut alive = Vec::new();
    for user in ["alice", "bob"] {
        let runtime = TempDir::new("runtime-private").expect("temp dir");
        make_private(runtime.path());
        let options = InstanceOptions {
            runtime_dir: runtime.path().to_path_buf(),
            user: user.to_string(),
        };
        let request = LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        };
        let primary = match acquire_instance(&options, &request).expect("acquire") {
            Instance::Primary(p) => p,
            Instance::Forwarded => panic!("nothing was running, so this launch is the instance"),
        };
        let file = runtime.path().join(format!("{}.lock", endpoint_name(user)));
        let mode = std::fs::metadata(&file)
            .expect("lock file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the lock file of {user} is mode {mode:o}");
        let text = std::fs::read_to_string(&file).expect("read");
        let secret = text
            .lines()
            .nth(1)
            .expect("the secret is on the second line")
            .to_string();
        assert_eq!(secret.len(), 32, "128 bits as hex: {secret}");
        assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()), "{secret}");
        secrets.push(secret);
        alive.push((primary, runtime));
    }
    assert_ne!(secrets[0], secrets[1], "a new secret for every instance");
    drop(alive);
}

#[test]
fn req_task_5_a_session_lists_the_saved_view_files_by_name_and_none_when_there_are_none() {
    // REQ-TASK-5: saved views are TOML files in `.regolith/views/`. The session hands their texts to the window.
    let mut e = env();
    let bare = vault_with(&[("a.md", "x\n")]);
    let w = open(&mut e, &bare);
    assert!(
        sess(&mut *e.ws, w.session)
            .saved_view_files()
            .expect("no folder is fine")
            .is_empty(),
        "a vault with no views folder has no views"
    );
    let dir = vault_with(&[
        ("a.md", "x\n"),
        (".regolith/views/week.toml", "limit = 5\n"),
        (".regolith/views/today.toml", "limit = 3\n"),
        (".regolith/views/notes.txt", "not a view\n"),
    ]);
    let w = open(&mut e, &dir);
    let files = sess(&mut *e.ws, w.session)
        .saved_view_files()
        .expect("read the views");
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["today", "week"], "name order, .toml only");
    assert_eq!(files[0].text, "limit = 3\n");
}

// ---- REQ-WIN-10: measurement only, no budget (D152, D176) -------------------------------------------------------

/// Resident set size in KiB on Linux; `None` elsewhere (no dependency, no budget).
fn rss_kib() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
}

#[test]
fn req_win_10_window_and_session_counts_and_open_time_are_measured_without_a_budget() {
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let first = open(&mut e, &dir);
    let start = Instant::now();
    for count in 1..=5 {
        if count > 1 {
            e.ws.new_window(first.session).expect("another window");
        }
        let s = e.ws.stats();
        println!(
            "REQ-WIN-10 measured: windows={count}, sessions={}, watchers={}, indexes={}, elapsed={:.3}ms, rss={}; no threshold is asserted",
            s.sessions,
            s.watchers,
            s.indexes,
            start.elapsed().as_secs_f64() * 1.0e3,
            rss_kib()
                .map(|k| format!("{k} KiB"))
                .unwrap_or_else(|| "n/a (not Linux)".into())
        );
        assert_eq!(s.windows, count, "the count matches the windows opened");
        assert!(s.sessions == 1 && s.watchers >= 1 && s.indexes >= 1);
    }
    let end = e.ws.stats();
    assert_eq!(
        (end.sessions, end.windows, end.watchers, end.indexes),
        (1, 5, 1, 1)
    );
    assert!(start.elapsed().as_nanos() > 0);
}

#[test]
fn req_off_1_workspace_refuses_non_local_roots_on_every_open_path() {
    let mut e = env();
    let safe = vault_with(&[("a.md", "alpha\n")]);
    let first = open(&mut e, &safe);
    let bad = Path::new("//server/share/repo");
    let before = e.ws.stats();
    let recent = e.ws.recent_vaults();

    match e.ws.open_vault(bad, &SessionOptions::default()) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("open_vault must refuse a network root: {other:?}"),
    }
    match e
        .ws
        .open_vault_in_window(first.window, bad, &SessionOptions::default())
    {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("open_vault_in_window must refuse a network root: {other:?}"),
    }
    match e.ws.handle_launch(
        &LaunchRequest {
            vault: Some(bad.to_path_buf()),
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
        &HistoryOptions::default(),
    ) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("handle_launch must refuse a network root: {other:?}"),
    }
    match e.ws.forget_recent(bad) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("forget_recent must not canonicalize a network root: {other:?}"),
    }
    assert_eq!(e.ws.stats(), before, "no session or window changes");
    assert_eq!(e.ws.recent_vaults(), recent, "no recent-vault changes");
}

#[cfg(unix)]
#[test]
fn req_off_1_unix_workspace_refuses_a_double_slash_root_even_when_it_names_the_open_fixture() {
    let mut e = env();
    let safe = vault_with(&[("a.md", "alpha\n")]);
    let first = open(&mut e, &safe);
    let before = tree_digest(safe.path()).expect("digest");
    let recent = e.ws.recent_vaults();
    let stats = e.ws.stats();
    let absolute = safe.path().to_str().expect("UTF-8 fixture");
    let misleading = PathBuf::from(format!("//{absolute}"));
    assert!(
        misleading.exists(),
        "the local fixture is reachable through // on Unix"
    );
    match e.ws.open_vault(&misleading, &SessionOptions::default()) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("a UNC-like spelling must be refused before canonicalization: {other:?}"),
    }
    assert_eq!(e.ws.stats(), stats);
    assert_eq!(e.ws.recent_vaults(), recent);
    assert_eq!(tree_digest(safe.path()).expect("digest"), before);
    assert_eq!(e.ws.session_of(first.window), Some(first.session));
}

#[test]
fn req_off_1_launch_without_a_root_refuses_a_non_local_recent_vault() {
    let state = TempDir::new("ws-state-nonlocal-recent").expect("temp dir");
    let bad = PathBuf::from("//server/share/repo");
    std::fs::write(
        state.path().join("recent.txt"),
        format!("{}\n", bad.display()),
    )
    .expect("persisted recent list");
    let cache = TempDir::new("ws-cache-nonlocal-recent").expect("temp dir");
    let options = WorkspaceOptions {
        state_dir: state.path().to_path_buf(),
        cache_dir: cache.path().to_path_buf(),
        transient_vaults_dir: None,
        clock: Arc::new(TestClock(Mutex::new(dt(2026, 10, 15, 9, 30)))),
        device: "test".to_string(),
    };
    let mut ws = new_workspace(options).expect("workspace");
    match ws.handle_launch(
        &LaunchRequest {
            vault: None,
            new_window: false,
            note: None,
            loose: false,
            files: Vec::new(),
            test_vault: false,
        },
        &HistoryOptions::default(),
    ) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("a non-local recent root must be refused: {other:?}"),
    }
    assert_eq!(ws.stats().sessions, 0);
    assert_eq!(ws.stats().windows, 0);
    assert_eq!(ws.recent_vaults(), vec![bad]);
}

#[cfg(windows)]
#[test]
fn req_off_1_windows_workspace_refuses_a_reparse_root_before_scanning() {
    let mut e = env();
    let target = vault_with(&[("a.md", "alpha\n")]);
    let before = tree_digest(target.path()).expect("target digest");
    let junction = e.state.path().join("network-like-junction");
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(target.path())
        .status()
        .expect("create a directory junction");
    assert!(status.success(), "mklink /J must create the fixture");
    match e.ws.open_vault(&junction, &SessionOptions::default()) {
        Err(WorkspaceError::InvalidSetting(_)) => {}
        other => panic!("a reparse vault root must be refused: {other:?}"),
    }
    assert_eq!(e.ws.stats().sessions, 0);
    assert_eq!(e.ws.stats().windows, 0);
    assert!(e.ws.recent_vaults().is_empty());
    assert_eq!(tree_digest(target.path()).expect("target digest"), before);
    std::fs::remove_dir(&junction).expect("remove the junction itself");
}

// ---- D268 §9: compaction keeps git's grace period ---------------------------------------------

/// D268 §9: a thinning run that drops saves starts a detached `git gc --auto --quiet`, and never
/// `--prune=now`. The dropped commits are therefore still in the object store afterwards: git's
/// default two-week grace protects them, and with it the user's own rebased-away work. The unit
/// test `gc_uses_auto_and_never_prunes_now` pins the arguments; this test proves the end-to-end
/// effect on a real repository.
#[test]
fn req_git_4_compaction_keeps_the_grace_period() {
    let mut e = env();
    let dir = git_vault(&[("n.md", "start\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("n.md")).expect("open note");
    let view = s.attach_view(w.window, doc).expect("view");
    for i in 0..5 {
        insert(s, view, 0, &format!("save {i} "));
        assert_eq!(s.save(doc), Ok(SaveResult::Saved));
        assert_eq!(
            s.run_due_snapshots(30_001 + i * 30_000).expect("a save"),
            vec![SnapshotTrigger::Idle]
        );
    }
    let before: Vec<String> = s
        .snapshots()
        .expect("the save chain")
        .iter()
        .map(|snapshot| snapshot.commit.0.clone())
        .collect();
    assert_eq!(before.len(), 5, "five automatic saves");

    // 2027-01-15: every save is long past the 30-day daily window, so this run drops some.
    s.run_history_maintenance(1_800_005_400_000)
        .expect("maintenance");
    let after: Vec<String> = s
        .snapshots()
        .expect("the thinned chain")
        .iter()
        .map(|snapshot| snapshot.commit.0.clone())
        .collect();

    let maintenance = s
        .events_after(EventSeq(0))
        .into_iter()
        .find_map(|(_, event)| match event {
            SessionEvent::HistoryMaintenance {
                kept,
                dropped,
                protected,
                compacted,
                ..
            } => Some((kept, dropped, protected, compacted)),
            _ => None,
        })
        .expect("the maintenance event");
    assert_eq!(maintenance.0, after.len(), "the event counts what is kept");
    assert_eq!(
        maintenance.1,
        before.len() - maintenance.0,
        "the event counts the drop"
    );
    assert!(maintenance.1 > 0, "the run dropped at least one save");
    assert!(
        maintenance.3,
        "a run that dropped saves starts the detached compaction"
    );

    // The kept save is rewritten (its parent changed), so its id is new; the saves after the kept
    // ones in the newest-first chain are the dropped ones. Every one still resolves: `--prune=now`
    // would have removed it, git's default grace keeps it.
    let dropped: Vec<&String> = before.iter().skip(maintenance.0).collect();
    assert_eq!(dropped.len(), maintenance.1);
    for id in dropped {
        assert_eq!(
            git(dir.path(), &["cat-file", "-e", id]),
            "",
            "a dropped save stays readable inside git's grace period"
        );
    }
}

/// D268 §7: the Repository choice is stored as `history.repository`. "Don't use git" neither
/// adopts nor creates a repository, and switching to it on an open vault detaches without deleting
/// the `.git` that is there.
#[test]
fn req_git_1_repository_choice_none_never_uses_or_creates_a_repository() {
    let mut e = env();
    let dir = git_vault(&[("n.md", "one\n")]);
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    assert!(s.has_vcs(), "the default adopts the vault's own repository");

    let mut options = SessionOptions::default().history;
    options.repository = RepositoryChoice::None;
    s.set_history_options(options).expect("don't use git");
    assert!(!s.has_vcs(), "the open session stops using the repository");
    assert!(dir.path().join(".git").is_dir(), "the repository is kept");
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
    // Turn on does not override the explicit refusal.
    s.enable_history().expect("the refusal is not an error");
    assert!(!s.has_vcs());

    // A fresh session reads the choice before it looks for a repository at all.
    let mut e2 = env();
    let mut refused = SessionOptions::default();
    refused.history.repository = RepositoryChoice::None;
    let w2 = e2
        .ws
        .open_vault(dir.path(), &refused)
        .expect("open the vault");
    let s2 = sess(&mut *e2.ws, w2.session);
    assert!(!s2.has_vcs(), "a present .git is not adopted");
    assert_eq!(
        s2.history_state(),
        regolith_markdown_workspace::HistoryState::Off
    );

    // A vault with no repository gains none while the choice is None.
    let bare = vault_with(&[("a.md", "a\n")]);
    let w3 = e2
        .ws
        .open_vault(bare.path(), &refused)
        .expect("open the bare vault");
    let s3 = sess(&mut *e2.ws, w3.session);
    s3.enable_history().expect("no repository is created");
    assert!(!bare.path().join(".git").exists());
}

// ---- REQ-OCR (Media-8): extracted text through the production FsSource --------------------------

use regolith_markdown_extract::{
    Backends, ExtractError, ExtractOptions, Extractor, FileSource, ImageDecoder, OcrEngine,
    OcrImage, PdfReader, new_extractor,
};
use regolith_markdown_workspace::{ExtractFinished, ExtractSettings, FsSource};

/// A fake OCR engine: the image's bytes are the text it "recognizes", and it counts its calls.
struct FakeOcr {
    calls: Arc<AtomicUsize>,
}

impl OcrEngine for FakeOcr {
    fn name(&self) -> String {
        "fake-ocr".to_string()
    }
    fn languages(&self) -> Vec<String> {
        vec!["en".to_string()]
    }
    fn recognize(&self, image: &OcrImage, _languages: &[String]) -> Result<String, ExtractError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(String::from_utf8_lossy(&image.gray).to_string())
    }
}

/// A fake PDF reader: a PDF is `PDF:` followed by pages separated by `|`, and a page starting
/// with `SCAN:` has no text layer and renders to an image holding the rest as its text.
struct FakePdf;

fn fake_pages(pdf: &[u8]) -> Result<Vec<&[u8]>, ExtractError> {
    match pdf.strip_prefix(b"PDF:") {
        Some(body) => Ok(body.split(|b| *b == b'|').collect()),
        None => Err(ExtractError::Unsupported("not a PDF".to_string())),
    }
}

impl PdfReader for FakePdf {
    fn name(&self) -> String {
        "fake-pdf".to_string()
    }
    fn text_layer(&self, pdf: &[u8]) -> Result<Vec<String>, ExtractError> {
        Ok(fake_pages(pdf)?
            .into_iter()
            .map(|p| {
                if p.starts_with(b"SCAN:") {
                    String::new()
                } else {
                    String::from_utf8_lossy(p).to_string()
                }
            })
            .collect())
    }
    fn render_page(&self, pdf: &[u8], page: usize, _dpi: u32) -> Result<OcrImage, ExtractError> {
        let all = fake_pages(pdf)?;
        let text = all
            .get(page)
            .and_then(|p| p.strip_prefix(b"SCAN:"))
            .ok_or_else(|| ExtractError::Unsupported("no such scanned page".to_string()))?;
        Ok(OcrImage {
            width: text.len() as u32,
            height: 1,
            gray: text.to_vec(),
        })
    }
}

/// A fake image decoder: the file's bytes are the image, and `BROKEN` is damaged.
struct FakeImages;

impl ImageDecoder for FakeImages {
    fn decode(&self, bytes: &[u8]) -> Result<OcrImage, ExtractError> {
        if bytes == b"BROKEN" {
            return Err(ExtractError::Unsupported("damaged image".to_string()));
        }
        Ok(OcrImage {
            width: bytes.len() as u32,
            height: 1,
            gray: bytes.to_vec(),
        })
    }
}

/// Reads vault files from disk, like the production root file source.
struct DiskFiles {
    root: PathBuf,
}

impl FileSource for DiskFiles {
    fn read(
        &self,
        path: &regolith_markdown_vault_core::VaultPath,
    ) -> Result<Vec<u8>, ExtractError> {
        std::fs::read(self.root.join(path.as_str())).map_err(|e| ExtractError::Io(e.to_string()))
    }
}

/// A production `FsSource` over `root` carrying a fake-backed queue, with the fake engine's
/// call count. The queue is the real one; only its backends are fake.
fn fake_source(root: PathBuf, options: ExtractOptions) -> (FsSource, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let backends = Backends {
        ocr: Arc::new(FakeOcr {
            calls: calls.clone(),
        }),
        pdf: Arc::new(FakePdf),
        images: Arc::new(FakeImages),
        files: Arc::new(DiskFiles { root: root.clone() }),
    };
    let extractor = new_extractor(options, backends).expect("extractor");
    (FsSource::new(root, Vec::new(), Some(extractor)), calls)
}

fn fake_index(source: FsSource) -> Box<dyn regolith_markdown_index::Index> {
    open_index(Box::new(source), &IndexOptions { cache_dir: None }).expect("open the index")
}

/// The worker handles a test's `FsSource` produced: its finished list and its queue.
struct FakeExtract {
    finished: Arc<Mutex<Vec<ExtractFinished>>>,
    extractor: Arc<Mutex<Box<dyn Extractor>>>,
}

impl FakeExtract {
    fn of(source: &FsSource) -> FakeExtract {
        FakeExtract {
            finished: source.finished.clone(),
            extractor: source.extractor.clone().expect("the fake extractor"),
        }
    }
}

/// Drive the extract worker to idle over `index` (D352): extraction is enqueue-only now,
/// so after a reconcile the test drains finished jobs and reconciles again on each batch
/// of `Done` (the session pump's job, done by hand here), stopping when the queue is
/// empty and its finished count is stable across a check — the worker records a finish
/// just after the queue counts it, so stability across a drain is the idle signal.
fn settle_extract(index: &mut dyn regolith_markdown_index::Index, extract: &FakeExtract) {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut last_count: Option<usize> = None;
    loop {
        let drained: Vec<ExtractFinished> = extract.finished.lock().unwrap().drain(..).collect();
        if !drained.is_empty() {
            index.reconcile().expect("settle reconcile");
            last_count = None;
            continue;
        }
        let (queued, count) = {
            let extractor = extract.extractor.lock().unwrap();
            let progress = extractor.progress();
            (
                progress.queued,
                progress.done
                    + progress.from_cache
                    + progress.skipped
                    + progress.failed
                    + progress.cancelled,
            )
        };
        if queued == 0 && last_count == Some(count) {
            break;
        }
        last_count = Some(count);
        assert!(Instant::now() < deadline, "the extract worker settled");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The paths a search for `term` hits in the extracted field.
fn extracted_hits(index: &dyn regolith_markdown_index::Index, term: &str) -> Vec<String> {
    index
        .search(&parse_query(term), &SearchOptions::default())
        .expect("search")
        .into_iter()
        .filter(|h| h.fields.contains(&Field::Extracted))
        .map(|h| h.path)
        .collect()
}

#[test]
fn req_ocr_1_extracted_text_from_a_pdf_is_found_by_search() {
    let dir = vault_with(&[("paper.pdf", "PDF:a quixotic entanglement study")]);
    let (source, _calls) = fake_source(dir.path().to_path_buf(), ExtractOptions::default());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "quixotic"), ["paper.pdf"]);
}

#[test]
fn req_ocr_3_ocr_off_by_default_indexes_pdf_text_layer_but_not_images() {
    let dir = vault_with(&[
        ("paper.pdf", "PDF:the quixotic layer"),
        ("scan.png", "the zeppelin words"),
    ]);
    let (source, calls) = fake_source(dir.path().to_path_buf(), ExtractOptions::default());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "quixotic"), ["paper.pdf"]);
    assert!(
        extracted_hits(&*index, "zeppelin").is_empty(),
        "an image needs OCR, and OCR is off"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the engine never ran");
}

#[test]
fn req_ocr_3_ocr_enabled_indexes_image_text() {
    let options = ExtractOptions {
        ocr_enabled: true,
        languages: vec!["en".to_string()],
        ..ExtractOptions::default()
    };
    let dir = vault_with(&[("scan.png", "the zeppelin words")]);
    let (source, calls) = fake_source(dir.path().to_path_buf(), options);
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "zeppelin"), ["scan.png"]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn req_ocr_4_damaged_pdf_does_not_fail_reconcile_or_open() {
    let dir = vault_with(&[
        ("bad.pdf", "this is not a pdf at all"),
        ("good.pdf", "PDF:the salvageable quixotic page"),
        ("note.md", "# Note\n\nordinary searchable prose\n"),
    ]);
    // Through the production source: reconcile carries on past the damaged PDF.
    let (source, _calls) = fake_source(dir.path().to_path_buf(), ExtractOptions::default());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index
        .reconcile()
        .expect("a damaged PDF does not fail reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "quixotic"), ["good.pdf"]);
    // Through a whole session: vault open carries on too. The real adapters fail the same
    // per-file way, and `extracted_text` never errors, whether or not PDFium is present.
    let mut e = env();
    let opened = open(&mut e, &dir);
    let hits = sess(&mut *e.ws, opened.session)
        .index()
        .search(&parse_query("searchable"), &SearchOptions::default())
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "note.md");
}

#[test]
fn req_ocr_1_changed_pdf_is_reindexed_with_new_extracted_text() {
    let dir = vault_with(&[("paper.pdf", "PDF:the old quixotic draft")]);
    let (source, _calls) = fake_source(dir.path().to_path_buf(), ExtractOptions::default());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("first reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "quixotic"), ["paper.pdf"]);
    dir.write(
        "paper.pdf",
        b"PDF:the brand new zeppelin draft, longer than before",
    )
    .expect("rewrite the pdf");
    index.reconcile().expect("second reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "zeppelin"), ["paper.pdf"]);
    assert!(
        extracted_hits(&*index, "quixotic").is_empty(),
        "the old text is gone"
    );
}

#[test]
fn req_ocr_1_extracted_text_is_served_from_cache_without_engine_calls_on_reopen() {
    let dir = vault_with(&[("scan.png", "the cacheable zeppelin words")]);
    let cache = TempDir::new("extract-cache").expect("temp dir");
    let options = ExtractOptions {
        ocr_enabled: true,
        languages: vec!["en".to_string()],
        cache_dir: Some(cache.path().to_path_buf()),
        ..ExtractOptions::default()
    };
    let (source, calls) = fake_source(dir.path().to_path_buf(), options.clone());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("first reconcile");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "zeppelin"), ["scan.png"]);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the first index ran the engine once"
    );
    // A fresh source and queue over the same cache directory (a reopen): the cached text
    // is served and the new engine is never called.
    let (source, calls) = fake_source(dir.path().to_path_buf(), options);
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("reconcile after reopen");
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "zeppelin"), ["scan.png"]);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "served from the cache, no engine call"
    );
}

#[test]
fn req_ocr_3_session_opens_with_ocr_settings_but_no_models() {
    let dir = vault_with(&[
        ("note.md", "# Note\n\nordinary searchable prose\n"),
        ("scan.png", "the zeppelin words"),
        ("paper.pdf", "not really a pdf"),
    ]);
    let options = SessionOptions {
        extract: ExtractSettings {
            ocr_enabled: true,
            languages: vec!["en".to_string()],
            detection_model: None,
            recognition_model: None,
            cache_max_bytes: 0,
        },
        ..SessionOptions::default()
    };
    let mut e = env();
    let opened = open_with(&mut e, &dir, &options);
    let session = sess(&mut *e.ws, opened.session);
    let hits = session
        .index()
        .search(&parse_query("searchable"), &SearchOptions::default())
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "note.md");
    assert!(
        extracted_hits(session.index(), "zeppelin").is_empty(),
        "no models, no OCR text"
    );
}

#[test]
fn req_ocr_5_worker_extraction_is_picked_up_by_a_later_reconcile() {
    // D352: the bridge is enqueue-only — the worker records the finish, and only a
    // later reconcile sees the text. The finish must be recorded without any further
    // reconcile, and once recorded it must not re-trigger: a settled source stays
    // settled (the per-path fingerprint guard), however often the index asks again.
    let dir = vault_with(&[("paper.pdf", "PDF:a quixotic entanglement study")]);
    let (source, calls) = fake_source(dir.path().to_path_buf(), ExtractOptions::default());
    let extract = FakeExtract::of(&source);
    let mut index = fake_index(source);
    index.reconcile().expect("reconcile");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let recorded = extract
            .finished
            .lock()
            .unwrap()
            .iter()
            .any(|f| matches!(f, ExtractFinished::Done(p) if p == "paper.pdf"));
        if recorded {
            break;
        }
        assert!(Instant::now() < deadline, "the worker recorded the finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    settle_extract(&mut *index, &extract);
    assert_eq!(extracted_hits(&*index, "quixotic"), ["paper.pdf"]);
    // Settled stays settled: another reconcile enqueues nothing new. Assert on the
    // queue's own counters, not on the finished list — `settle_extract` drains that
    // list itself, so an emptiness check there would pass even if the fingerprint
    // guard broke and the job quietly re-ran.
    let progress_done = {
        let extractor = extract.extractor.lock().unwrap();
        let progress = extractor.progress();
        (
            progress.done,
            progress.from_cache,
            progress.skipped,
            progress.failed,
        )
    };
    let calls_done = calls.load(Ordering::SeqCst);
    index.reconcile().expect("reconcile again");
    std::thread::sleep(Duration::from_millis(200));
    let progress_after = {
        let extractor = extract.extractor.lock().unwrap();
        let progress = extractor.progress();
        (
            progress.done,
            progress.from_cache,
            progress.skipped,
            progress.failed,
        )
    };
    assert_eq!(
        progress_after, progress_done,
        "no extraction job re-ran after settling"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        calls_done,
        "the engine was not called again after settling"
    );
    assert_eq!(extracted_hits(&*index, "quixotic"), ["paper.pdf"]);
}

#[test]
fn req_ocr_5_a_failed_extraction_surfaces_as_one_operation_failed_event() {
    // D352: a damaged PDF fails per-file in the worker; the session pump drains that
    // failure as exactly one `OperationFailed{operation: "extract"}` event (the
    // synchronous path discarded it), and the fingerprint guard keeps it at one —
    // the job is not retried until the file itself changes.
    // Without PDFium the adapter reports the backend unavailable and never runs the
    // PDF job, so there is no failure event to observe; report NOT RUN instead.
    if let Err(reason) = regolith_markdown_pdf_core::PdfiumBackend::new() {
        println!("REQ-OCR-5 damaged PDF extraction skipped: {reason}");
        return;
    }
    let dir = vault_with(&[
        ("bad.pdf", "this is not a pdf at all"),
        ("note.md", "# Note\n\nordinary searchable prose\n"),
    ]);
    let mut e = env();
    let opened = open(&mut e, &dir);
    let failures = |s: &dyn Session| -> usize {
        events(s)
            .iter()
            .filter(|ev| {
                matches!(ev, SessionEvent::OperationFailed { operation: "extract", message } if message.starts_with("bad.pdf"))
            })
            .count()
    };
    let session = sess(&mut *e.ws, opened.session);
    pump_until(session, "the extract failure surfaces", |s| {
        failures(s) == 1
    });
    let session = sess(&mut *e.ws, opened.session);
    for _ in 0..10 {
        session.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(
        failures(sess(&mut *e.ws, opened.session)),
        1,
        "the failure is reported once, not per pump"
    );
    // Phase 2 (D352 review m5/m6): a real change retries — exactly once more. The
    // rewrite is the same size with the mtime restored, so the (size, mtime)
    // fingerprint alone would call it unchanged; the watcher's `pump_paths`
    // invalidation is what forces the re-read and the second failure event. (The
    // session's index handle cannot reconcile directly — `Session::index` returns
    // `&dyn Index` — so the retry is driven through `pump_paths`, as the app does.)
    let bad = dir.path().join("bad.pdf");
    let modified = std::fs::metadata(&bad)
        .expect("the bad pdf exists")
        .modified()
        .expect("its mtime");
    dir.write("bad.pdf", b"this is not a pdx at all")
        .expect("rewrite the bad pdf at the same size");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&bad)
        .expect("open the bad pdf to restore its mtime");
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .expect("restore the original mtime");
    drop(file);
    sess(&mut *e.ws, opened.session).pump_paths(&[("bad.pdf".to_string(), false)]);
    let session = sess(&mut *e.ws, opened.session);
    pump_until(session, "the changed file is retried once", |s| {
        failures(s) == 2
    });
    assert_eq!(
        failures(sess(&mut *e.ws, opened.session)),
        2,
        "a changed file is retried and reported a second time"
    );
}

#[test]
fn req_ocr_1_real_pdfium_adapter_reads_a_text_layer() {
    // The one test that exercises the real PDF reader adapter: it needs the PDFium library,
    // and without it the adapter reports per-file failures, so this reports NOT RUN.
    if let Err(reason) = regolith_markdown_pdf_core::PdfiumBackend::new() {
        println!("REQ-OCR-1 real PDFium adapter skipped: {reason}");
        return;
    }
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pdf-corpus/hello_world.pdf");
    let bytes = std::fs::read(&fixture).expect("read the hello_world fixture");
    let dir = TempDir::new("vault").expect("temp dir");
    dir.write("hello_world.pdf", &bytes)
        .expect("copy the fixture into the vault");
    let mut e = env();
    let opened = open(&mut e, &dir);
    // D352: extraction is asynchronous now — the worker finishes after vault open and
    // the session pump's reconcile indexes the text. Poll the pump until it lands
    // (the accepted first-search-miss window, bounded).
    let session = sess(&mut *e.ws, opened.session);
    pump_until(session, "the fixture's text layer is indexed", |s| {
        extracted_hits(s.index(), "goodbye") == ["hello_world.pdf"]
    });
    let hits = extracted_hits(sess(&mut *e.ws, opened.session).index(), "goodbye");
    assert_eq!(
        hits,
        ["hello_world.pdf"],
        "the fixture's text layer is indexed"
    );
}

#[test]
fn req_ocr_2_extract_cache_is_pruned_to_the_cap_at_open() {
    // Media 2: opening a vault prunes its extract cache to the session cap, oldest first.
    // Owner, 2026-12-22 (D360) and 2026-12-24: the cache is in the application cache folder and
    // not in the vault.
    let dir = vault_with(&[("note.md", "# Note\n\nordinary searchable prose\n")]);
    let mut e = env();
    let root = std::fs::canonicalize(dir.path()).expect("canonical path");
    let cache_dir = regolith_markdown_workspace::extract_cache_dir(e.cache.path(), &root);
    assert!(!cache_dir.starts_with(&root));
    std::fs::create_dir_all(&cache_dir).expect("cache dir");
    for (i, name) in ["a.txt", "b.txt", "c.txt"].iter().enumerate() {
        let path = cache_dir.join(name);
        std::fs::write(&path, vec![b'x'; 100]).expect("seed cache entry");
        let modified = std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_secs(1_700_000_000 + i as u64 * 100);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open entry");
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .expect("set mtime");
    }
    let options = SessionOptions {
        extract: ExtractSettings {
            cache_max_bytes: 150,
            ..ExtractSettings::default()
        },
        ..SessionOptions::default()
    };
    let opened = open_with(&mut e, &dir, &options);
    let _session = sess(&mut *e.ws, opened.session);
    assert!(
        !cache_dir.join("a.txt").exists(),
        "the oldest entry is evicted at open"
    );
    assert!(
        !cache_dir.join("b.txt").exists(),
        "eviction continues until within the cap"
    );
    assert!(
        cache_dir.join("c.txt").exists(),
        "the newest entry survives"
    );
}

#[test]
fn req_vlt_11_events_are_pruned_only_behind_the_slowest_live_window() {
    // Vault D8 (owner option A): the session drops events only once every live window has
    // been recorded as passing them; a lagging window keeps its events, and a window that
    // never advances keeps the history append-only.
    let mut e = env();
    let dir = vault_with(&[("a.md", "alpha\n")]);
    let w = open(&mut e, &dir);
    let w2 = e.ws.new_window(w.session).expect("second window");
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v1 = s.attach_view(w.window, doc).expect("view");
    insert(s, v1, 0, "X");
    let all = s.events_after(EventSeq(0));
    assert!(!all.is_empty(), "the edit produced events");
    let last = all.last().expect("a last event").0;
    let version = s.editor(doc).expect("editor").version();
    // The second window was seeded when it opened, before this edit: its position is the
    // floor, below every event the edit produced.
    s.advance_event_cursor(w.window, last);
    let retained = s.events_after(EventSeq(0));
    assert!(
        retained
            .iter()
            .any(|(_, ev)| *ev == SessionEvent::DocumentChanged { doc, version }),
        "the lagging window's unconsumed edit event is retained"
    );
    // Advancing the slowest window too drops everything through the edit.
    s.advance_event_cursor(w2, last);
    assert!(
        s.events_after(EventSeq(0)).is_empty(),
        "consumed events are pruned"
    );
    // A stale, smaller advance never resurrects or lowers anything.
    s.advance_event_cursor(w.window, EventSeq(0));
    assert!(s.events_after(EventSeq(0)).is_empty());
    // New events after the prune are retained from their own sequence on.
    insert(s, v1, 0, "Y");
    let fresh = s.events_after(EventSeq(0));
    assert!(!fresh.is_empty(), "post-prune events are retained");
    assert!(
        fresh.iter().all(|(seq, _)| *seq > last),
        "only events after the pruned prefix remain"
    );
    // An unknown window records nothing and cannot prune the fresh events.
    s.advance_event_cursor(WindowId(999_999), last);
    assert_eq!(
        s.events_after(EventSeq(0)).len(),
        fresh.len(),
        "unknown-window advances are ignored"
    );
}

#[test]
fn req_vlt_11_the_retained_vcs_refusal_survives_event_pruning() {
    // Vault D8: a window adopting the session reads the retained refusal state, not the
    // (prunable) VcsRefused event history.
    let mut e = env();
    let dir = git_vault(&[("a.md", "one\n")]);
    git(
        dir.path(),
        &["config", "filter.marker.clean", "program-that-must-not-run"],
    );
    dir.write(".gitattributes", b"*.md filter=marker\n")
        .expect("attributes");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let reason = s.vcs_disabled_reason().expect("the refusal is retained");
    assert!(
        matches!(&reason, VcsError::OfflinePolicyRefusal(message) if message.contains("filter.marker.clean")),
        "{reason:?}"
    );
    let last = s
        .events_after(EventSeq(0))
        .last()
        .map(|(seq, _)| *seq)
        .expect("the refusal event was emitted");
    s.advance_event_cursor(w.window, last);
    assert!(
        s.events_after(EventSeq(0)).is_empty(),
        "the sole window consumed the whole stream"
    );
    assert_eq!(
        s.vcs_disabled_reason(),
        Some(reason),
        "the retained refusal state survives pruning"
    );
}

#[test]
fn req_vlt_5_a_file_that_is_half_written_is_not_merged_as_a_deletion() {
    let mut e = env();
    let before = "first\n\nmiddle\n\nlast\n";
    let dir = vault_with(&[("a.md", before)]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s.open_document(&vp("a.md")).expect("open");
    let v = s.attach_view(w.window, doc).expect("view");
    insert(s, v, 0, "mine ");
    // Another program empties the file and writes the rest a moment later, as many do.
    let path = dir.path().join("a.md");
    let mut file = std::fs::File::create(&path).expect("truncate");
    file.write_all(b"first\n\nmid").expect("the first half");
    file.sync_all().expect("sync");
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        file.write_all(b"dle\n\nlast\n").expect("the second half");
    });
    let result = s.save(doc);
    writer.join().expect("writer");
    assert_eq!(result, Ok(SaveResult::SavedAfterMerge));
    assert_eq!(
        dir.read("a.md").expect("read"),
        format!("mine {before}").into_bytes()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn req_vlt_1_one_bad_file_does_not_keep_the_vault_from_opening() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let mut e = env();
    let dir = vault_with(&[("good.md", "readable words\n"), ("locked.md", "secret\n")]);
    let odd = std::ffi::OsStr::from_bytes(b"caf\xe9.md");
    std::fs::write(dir.path().join(odd), b"latin-1 name\n").expect("write");
    let locked = dir.path().join("locked.md");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("lock");
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let hits = s
        .index()
        .search(&parse_query("readable"), &SearchOptions::default())
        .expect("search");
    assert_eq!(hits.len(), 1);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).expect("unlock");
}

#[test]
fn req_win_base_document_opens_saves_and_recovers_like_a_note() {
    let mut e = env();
    let dir = vault_with(&[("Board.base", "views: []\n")]);
    let w = open(&mut e, &dir);
    let s = sess(&mut *e.ws, w.session);
    let doc = s
        .open_document(&vp("Board.base"))
        .expect("open base document");
    let view = s.attach_view(w.window, doc).expect("attach base view");
    insert(s, view, 0, "filters: 'price > 1'\n");
    assert_eq!(text_of(&*s, view), "filters: 'price > 1'\nviews: []\n");
    assert_eq!(s.save(doc), Ok(SaveResult::Saved));
    assert_eq!(
        dir.read("Board.base").expect("read base"),
        b"filters: 'price > 1'\nviews: []\n"
    );
    assert!(s.undo(view).expect("undo").is_some());
    assert_eq!(text_of(&*s, view), "views: []\n");
    assert!(s.redo(view).expect("redo").is_some());
    assert_eq!(text_of(&*s, view), "filters: 'price > 1'\nviews: []\n");
}
