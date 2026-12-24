//! The workspace: every open vault, every window, the recent-vault list (REQ-WIN-1, 4, 5, 10).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regolith_markdown_vcs::VcsError;

use crate::contract::*;
use crate::session::SessionImpl;

const RECENT_MAX: usize = 20;

pub(crate) struct WorkspaceImpl {
    options: WorkspaceOptions,
    sessions: BTreeMap<SessionId, SessionImpl>,
    windows: BTreeMap<WindowId, SessionId>,
    recent: Vec<RecentVault>,
    /// Last non-fatal VCS failure raised while releasing a session (REQ-OFF-1 / D186).
    last_vcs_error: Option<VcsError>,
    next_session: u64,
    next_window: u64,
}

fn recent_file(state_dir: &Path) -> PathBuf {
    state_dir.join("recent.txt")
}

/// `YYYY-MM-DDTHH:MM:SS`, the stamp in front of a `recent.txt` line (D251).
fn format_stamp(t: &regolith_markdown_vault_core::CivilDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.date.year, t.date.month, t.date.day, t.hour, t.minute, t.second
    )
}

/// The stamp at the start of a line, when the line has one: exactly 19 characters in the
/// [`format_stamp`] form with in-range fields. Anything else is not a stamp.
fn parse_stamp(s: &str) -> Option<regolith_markdown_vault_core::CivilDateTime> {
    let b = s.as_bytes();
    if b.len() != 19
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<&str> {
        let part = s.get(r)?;
        part.bytes().all(|c| c.is_ascii_digit()).then_some(part)
    };
    let year = digits(0..4)?.parse::<i32>().ok()?;
    let month = digits(5..7)?.parse::<u8>().ok()?;
    let day = digits(8..10)?.parse::<u8>().ok()?;
    let hour = digits(11..13)?.parse::<u8>().ok()?;
    let minute = digits(14..16)?.parse::<u8>().ok()?;
    let second = digits(17..19)?.parse::<u8>().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour >= 24
        || minute >= 60
        || second >= 60
    {
        return None;
    }
    Some(regolith_markdown_vault_core::CivilDateTime {
        date: regolith_markdown_vault_core::CivilDate { year, month, day },
        hour,
        minute,
        second,
    })
}

/// One `recent.txt` line: `<stamp>\t<path>`, or a bare path from before dates were kept (D251).
fn parse_recent_line(line: &str) -> RecentVault {
    if let (Some(stamp), Some(rest)) = (line.get(..19), line.get(19..))
        && let Some(path) = rest.strip_prefix('\t')
        && let Some(last_opened) = parse_stamp(stamp)
    {
        return RecentVault {
            root: PathBuf::from(path),
            last_opened: Some(last_opened),
        };
    }
    RecentVault {
        root: PathBuf::from(line),
        last_opened: None,
    }
}

pub(crate) fn create(options: WorkspaceOptions) -> Result<Box<dyn Workspace>, WorkspaceError> {
    let recent: Vec<RecentVault> = std::fs::read_to_string(recent_file(&options.state_dir))
        .map(|t| {
            t.lines()
                .filter(|l| !l.is_empty())
                .map(parse_recent_line)
                .collect()
        })
        .unwrap_or_default();
    Ok(Box::new(WorkspaceImpl {
        options,
        sessions: BTreeMap::new(),
        windows: BTreeMap::new(),
        recent,
        last_vcs_error: None,
        next_session: 1,
        next_window: 1,
    }))
}

pub(crate) fn check_template_folder(folder: &str) -> Result<(), WorkspaceError> {
    if forbidden_template_folder(folder) {
        return Err(WorkspaceError::InvalidSetting(
            "the template folder must be a vault-relative folder and may not be inside .obsidian"
                .to_string(),
        ));
    }
    Ok(())
}

fn forbidden_template_folder(folder: &str) -> bool {
    // The session joins this setting under the vault root, so it must stay a vault-relative
    // path: an absolute spelling or any `..` component would leave the vault (`Templates/../
    // .obsidian` included), and the first real component may not be `.obsidian` (REQ-TPL-1).
    // 0x5c is the Windows separator; on Unix a backslash is an ordinary name character.
    if Path::new(folder).is_absolute()
        || (cfg!(windows) && folder.as_bytes().first() == Some(&0x5c))
    {
        return true;
    }
    let mut first: Option<&str> = None;
    for part in folder.split(|c: char| c == '/' || (cfg!(windows) && u32::from(c) == 0x5c)) {
        if part == ".." {
            return true;
        }
        if first.is_none() && !part.is_empty() && part != "." {
            first = Some(part);
        }
    }
    first.is_some_and(|c| c.eq_ignore_ascii_case(".obsidian"))
}

/// Validate before canonicalization or any vault/index/Git I/O (REQ-OFF-1 / D186).
fn local_canonical_root(root: &Path) -> Result<PathBuf, WorkspaceError> {
    let anchored = regolith_markdown_vault_core::validate_vault_root(root)
        .map_err(|error| WorkspaceError::InvalidSetting(error.to_string()))?;
    regolith_markdown_vault_core::canonical_path(&anchored)
        .map_err(|error| WorkspaceError::Io(error.to_string()))
}

impl WorkspaceImpl {
    fn save_recent(&self) -> Result<(), WorkspaceError> {
        std::fs::create_dir_all(&self.options.state_dir)
            .map_err(|e| WorkspaceError::Io(e.to_string()))?;
        let text: String = self
            .recent
            .iter()
            .map(|r| match &r.last_opened {
                Some(t) => format!("{}\t{}\n", format_stamp(t), r.root.to_string_lossy()),
                None => format!("{}\n", r.root.to_string_lossy()),
            })
            .collect();
        let target = recent_file(&self.options.state_dir);
        let temp = self.options.state_dir.join("recent.txt.tmp");
        crate::session::write_synced_rename(&temp, &target, text.as_bytes())
            .map_err(|e| WorkspaceError::Io(e.to_string()))
    }

    fn is_transient(&self, root: &Path) -> bool {
        let Some(dir) = &self.options.transient_vaults_dir else {
            return false;
        };
        let canonical =
            |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        canonical(root).starts_with(canonical(dir))
    }

    fn touch_recent(&mut self, root: &Path) {
        // A temporary test-vault copy is deleted when its vault closes; it must never sit in the
        // recent list as a dangling or permanently recreated path (owner, 2026-12-24).
        if self.is_transient(root) {
            return;
        }
        self.recent.retain(|r| r.root != root);
        self.recent.insert(
            0,
            RecentVault {
                root: root.to_path_buf(),
                last_opened: Some(self.options.clock.now()),
            },
        );
        self.recent.truncate(RECENT_MAX);
        let _ = self.save_recent();
    }

    fn new_window_id(&mut self) -> WindowId {
        let id = WindowId(self.next_window);
        self.next_window += 1;
        id
    }

    fn release_if_empty(&mut self, sid: SessionId) -> bool {
        let empty = self
            .sessions
            .get(&sid)
            .is_some_and(|s| s.windows.is_empty());
        if empty
            && let Some(mut s) = self.sessions.remove(&sid)
            && let Some(WorkspaceError::Vcs(error)) = s.release()
        {
            self.last_vcs_error = Some(error);
        }
        empty
    }

    /// Open (or join) the vault at `root`, showing it in `window` when one is given.
    fn open_in(
        &mut self,
        root: &Path,
        options: &SessionOptions,
        window: Option<WindowId>,
    ) -> Result<OpenedWindow, WorkspaceError> {
        check_template_folder(&options.template_folder)?;
        let canonical = local_canonical_root(root)?;
        let existing = self
            .sessions
            .iter()
            .find(|(_, s)| s.root() == canonical.as_path())
            .map(|(id, _)| *id);
        let (sid, created) = match existing {
            Some(id) => {
                // Joining an open vault adopts the caller's global history preferences, as the
                // Settings handler does (`set_history_options`): without this, a re-open with
                // history off / "Don't use git" would keep a git service the user refused.
                self.apply_launch_history(id, &options.history);
                (id, false)
            }
            None => {
                let id = SessionId(self.next_session);
                self.next_session += 1;
                let session = SessionImpl::open(
                    id,
                    canonical.clone(),
                    options.clone(),
                    self.options.clock.clone(),
                    &self.options.cache_dir,
                    &vcs_options_for(&self.options),
                )?;
                self.sessions.insert(id, session);
                (id, true)
            }
        };
        let wid = match window {
            Some(w) => w,
            None => self.new_window_id(),
        };
        if let Some(s) = self.sessions.get_mut(&sid) {
            s.add_window(wid);
        }
        self.windows.insert(wid, sid);
        self.touch_recent(&canonical);
        Ok(OpenedWindow {
            session: sid,
            window: wid,
            created_session: created,
        })
    }

    /// Apply the caller's global Version history preferences to a session that is already open
    /// (Settings-handler semantics, except that a repository that was there still waits for a yes). An off→on application can create a
    /// repository through `enable_history`; such a failure is already published as a session
    /// event by the session's error path, and it must not block opening or focusing the vault —
    /// a primary open likewise opens the vault when git cannot be used (D186) — so the launch
    /// proceeds either way and the result is not propagated from here.
    fn apply_launch_history(&mut self, sid: SessionId, history: &HistoryOptions) {
        if let Some(session) = self.sessions.get_mut(&sid) {
            let _ = session.join_history_options(*history);
        }
    }

    fn session_of_view(&self, view: ViewId) -> Option<SessionId> {
        self.sessions
            .iter()
            .find(|(_, s)| s.has_view(view))
            .map(|(id, _)| *id)
    }
}

impl Workspace for WorkspaceImpl {
    fn open_vault(
        &mut self,
        root: &Path,
        options: &SessionOptions,
    ) -> Result<OpenedWindow, WorkspaceError> {
        self.open_in(root, options, None)
    }

    fn new_window(&mut self, session: SessionId) -> Result<WindowId, WorkspaceError> {
        if !self.sessions.contains_key(&session) {
            return Err(WorkspaceError::Unknown("no such session".to_string()));
        }
        let wid = self.new_window_id();
        if let Some(s) = self.sessions.get_mut(&session) {
            s.add_window(wid);
        }
        self.windows.insert(wid, session);
        Ok(wid)
    }

    fn open_vault_in_window(
        &mut self,
        window: WindowId,
        root: &Path,
        options: &SessionOptions,
    ) -> Result<OpenedWindow, WorkspaceError> {
        let old = *self
            .windows
            .get(&window)
            .ok_or_else(|| WorkspaceError::Unknown("no such window".to_string()))?;
        if let Some(s) = self.sessions.get(&old) {
            let dirty = s.dirty_paths_losing_last_view(window);
            if !dirty.is_empty() {
                return Err(WorkspaceError::DirtyDocuments(dirty));
            }
        }
        // Join the new vault first, so that a failure leaves the window where it was.
        let canonical = local_canonical_root(root)?;
        if self
            .sessions
            .get(&old)
            .is_some_and(|s| s.root() == canonical.as_path())
        {
            return Ok(OpenedWindow {
                session: old,
                window,
                created_session: false,
            });
        }
        let outcome = self.open_in(root, options, Some(window))?;
        if let Some(s) = self.sessions.get_mut(&old) {
            s.remove_window(window);
        }
        self.release_if_empty(old);
        Ok(outcome)
    }

    fn close_window(
        &mut self,
        window: WindowId,
        choice: Option<UnsavedChoice>,
    ) -> Result<WindowClosed, WorkspaceError> {
        let sid = *self
            .windows
            .get(&window)
            .ok_or_else(|| WorkspaceError::Unknown("no such window".to_string()))?;
        let session = self
            .sessions
            .get_mut(&sid)
            .ok_or_else(|| WorkspaceError::Unknown("no such session".to_string()))?;
        let pending = session.docs_losing_last_view(window);
        if !pending.is_empty() {
            match choice {
                None => return Ok(WindowClosed::NeedsDecision { documents: pending }),
                Some(UnsavedChoice::Save) => {
                    // One note that cannot be saved must not keep the others from being saved
                    // (D360). The first failure is returned and the window stays open.
                    let mut failed = None;
                    for d in &pending {
                        if let Err(error) = session.save_for_close(*d) {
                            failed.get_or_insert(error);
                        }
                    }
                    if let Some(error) = failed {
                        return Err(error);
                    }
                }
                Some(UnsavedChoice::Discard) => {
                    for d in &pending {
                        session.discard_doc_recovery(*d);
                    }
                }
            }
        }
        session.remove_window(window);
        self.windows.remove(&window);
        let released = self.release_if_empty(sid);
        Ok(WindowClosed::Closed {
            session_released: released,
        })
    }

    fn last_vcs_error(&self) -> Option<&VcsError> {
        self.last_vcs_error.as_ref()
    }

    fn move_tab_to_new_window(
        &mut self,
        view: ViewId,
    ) -> Result<(WindowId, ViewId), WorkspaceError> {
        let sid = self
            .session_of_view(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        let window = self.new_window(sid)?;
        let moved = self.move_tab_to_window(view, window)?;
        Ok((window, moved))
    }

    fn move_tab_to_window(
        &mut self,
        view: ViewId,
        window: WindowId,
    ) -> Result<ViewId, WorkspaceError> {
        let sid = self
            .session_of_view(view)
            .ok_or_else(|| WorkspaceError::Unknown("no such view".to_string()))?;
        if self.windows.get(&window) != Some(&sid) {
            return Err(WorkspaceError::Unknown(
                "the window shows another vault".to_string(),
            ));
        }
        self.sessions
            .get_mut(&sid)
            .ok_or_else(|| WorkspaceError::Unknown("no such session".to_string()))?
            .move_view(view, window)
    }

    fn handle_launch(
        &mut self,
        request: &LaunchRequest,
        history: &HistoryOptions,
    ) -> Result<LaunchOutcome, WorkspaceError> {
        // D279 / REQ-WIN-12: a loose file has no vault. Creating one would make a session, a watcher,
        // an index and a `.regolith` folder for it, so the workspace refuses and the window opens
        // the tab itself before it ever reaches here.
        if request.loose {
            return Err(WorkspaceError::InvalidSetting(
                "a loose file has no vault; open it as a tab in the running window".to_string(),
            ));
        }
        // Owner bug fix, 2026-12-24: the built-in test vault is embedded in the binary and copied
        // by the window before a request reaches the workspace. An unresolved request would try to
        // open a vault that does not exist, so refuse it instead of guessing at a path.
        if request.test_vault {
            return Err(WorkspaceError::InvalidSetting(
                "the built-in test vault must be copied before it reaches the workspace"
                    .to_string(),
            ));
        }
        let root = match &request.vault {
            Some(p) => p.clone(),
            None => self
                .recent
                .first()
                .map(|r| r.root.clone())
                .ok_or_else(|| WorkspaceError::Unknown("no vault to open".to_string()))?,
        };
        let canonical = local_canonical_root(&root)?;
        let existing = self
            .sessions
            .iter()
            .find(|(_, s)| s.root() == canonical.as_path())
            .map(|(id, _)| *id);
        match existing {
            Some(sid) if !request.new_window => {
                let window = self
                    .sessions
                    .get(&sid)
                    .and_then(SessionImpl::most_recent_window)
                    .ok_or_else(|| {
                        WorkspaceError::Unknown("the vault has no window".to_string())
                    })?;
                self.apply_launch_history(sid, history);
                Ok(LaunchOutcome {
                    session: sid,
                    window,
                    created_session: false,
                    focused_existing: true,
                })
            }
            Some(sid) => {
                let window = self.new_window(sid)?;
                self.apply_launch_history(sid, history);
                Ok(LaunchOutcome {
                    session: sid,
                    window,
                    created_session: false,
                    focused_existing: false,
                })
            }
            None => {
                // Created with the caller's global history preferences at open (not the
                // compiled-in defaults): a second launch into the running process must not
                // enable git against an explicit off / "Don't use git" choice.
                let options = SessionOptions {
                    history: *history,
                    ..SessionOptions::default()
                };
                let opened = self.open_in(&canonical, &options, None)?;
                Ok(LaunchOutcome {
                    session: opened.session,
                    window: opened.window,
                    created_session: true,
                    focused_existing: false,
                })
            }
        }
    }

    fn sessions(&self) -> Vec<SessionId> {
        self.sessions.keys().copied().collect()
    }

    fn session_of(&self, window: WindowId) -> Option<SessionId> {
        self.windows.get(&window).copied()
    }

    fn session(&self, id: SessionId) -> Option<&dyn Session> {
        self.sessions.get(&id).map(|s| s as &dyn Session)
    }

    fn session_mut(&mut self, id: SessionId) -> Option<&mut dyn Session> {
        self.sessions.get_mut(&id).map(|s| s as &mut dyn Session)
    }

    fn stats(&self) -> WorkspaceStats {
        WorkspaceStats {
            sessions: self.sessions.len(),
            windows: self.windows.len(),
            watchers: self.sessions.len(),
            indexes: self.sessions.len(),
        }
    }

    fn recent_vaults(&self) -> Vec<PathBuf> {
        self.recent.iter().map(|r| r.root.clone()).collect()
    }

    fn recent_vault_entries(&self) -> Vec<RecentVault> {
        self.recent.clone()
    }

    fn forget_recent(&mut self, root: &Path) -> Result<(), WorkspaceError> {
        let canonical = match local_canonical_root(root) {
            Ok(canonical) => canonical,
            Err(WorkspaceError::InvalidSetting(message)) => {
                return Err(WorkspaceError::InvalidSetting(message));
            }
            // A local vault that no longer exists can still be removed from the recent list by its
            // original spelling. A policy refusal above never falls back to raw filesystem access.
            Err(_) => root.to_path_buf(),
        };
        self.recent
            .retain(|r| r.root != canonical && r.root != root);
        self.save_recent()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_obsidian_folder_is_never_a_template_folder() {
        assert!(forbidden_template_folder(".obsidian/templates"));
        assert!(forbidden_template_folder("./.obsidian"));
        assert!(forbidden_template_folder("Templates/../.obsidian"));
        assert!(forbidden_template_folder("../outside"));
        assert!(forbidden_template_folder("a/../../b"));
        assert!(forbidden_template_folder("/abs"));
        assert!(!forbidden_template_folder(".regolith/templates"));
        assert!(!forbidden_template_folder("Templates"));
    }

    #[test]
    fn recent_lines_read_both_forms_and_reject_bad_stamps() {
        let dated = parse_recent_line("2026-10-15T09:30:05\t/home/u/notes");
        assert_eq!(dated.root, PathBuf::from("/home/u/notes"));
        let t = dated.last_opened.expect("a stamp");
        assert_eq!((t.date.year, t.date.month, t.date.day), (2026, 10, 15));
        assert_eq!((t.hour, t.minute, t.second), (9, 30, 5));
        assert_eq!(format_stamp(&t), "2026-10-15T09:30:05");
        let bare = parse_recent_line("/home/u/old vault");
        assert_eq!(bare.root, PathBuf::from("/home/u/old vault"));
        assert_eq!(bare.last_opened, None);
        // Out-of-range fields or a missing tab make the whole line a path.
        for line in [
            "2026-13-15T09:30:05\t/x",
            "2026-10-00T09:30:05\t/x",
            "2026-10-15T24:30:05\t/x",
            "2026-10-15T09:60:05\t/x",
            "2026-10-15T09:30:60\t/x",
            "2026-10-15T09:30:05 /x",
            "2026-1a-15T09:30:05\t/x",
        ] {
            let r = parse_recent_line(line);
            assert_eq!(r.last_opened, None, "{line}");
            assert_eq!(r.root, PathBuf::from(line), "{line}");
        }
    }
}
