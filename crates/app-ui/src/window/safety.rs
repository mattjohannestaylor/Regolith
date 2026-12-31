//! Never losing the user's text (D360): the questions the window asks before something would be lost,
//! new notes for text that has no file yet, saving what other panes hold, and the text a crashed run
//! left behind.

use super::*;

/// What a prompt's button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PromptAction {
    /// Close the prompt; nothing else happens.
    Dismiss,
    /// Write every unsaved text to a new file beside its note, then leave.
    KeepCopies(Leaving),
    /// Leave and let the unsaved changes go.
    LeaveAnyway(Leaving),
    /// Put the text a crashed run left into new notes beside the originals.
    RestoreRecovered,
    /// Delete the text a crashed run left.
    DiscardRecovered,
    /// Keep trashed notes for this many seconds from now on, deleting the older ones.
    ShortenTrash(i64, String),
    /// Move this folder's files to the trash.
    TrashFolder(String),
    /// Delete a non-empty page of the open draw.io drawing after confirmation.
    DeleteDrawioPage(usize),
}

/// What is being closed when unsaved text stands in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leaving {
    Window,
    Vault,
}

impl Leaving {
    fn log_kind(self) -> &'static str {
        match self {
            Leaving::Window => "window",
            Leaving::Vault => "vault",
        }
    }
}

/// A question over the whole window. The first button is the safe one, and Enter presses it.
pub(super) struct PromptState {
    pub(super) title: String,
    pub(super) body: String,
    /// The notes it is about.
    pub(super) items: Vec<String>,
    pub(super) error: Option<String>,
    pub(super) buttons: Vec<(String, Variant, PromptAction)>,
    pub(super) focus: FocusHandle,
    pub(super) focus_pending: bool,
}

/// How often unsaved text is copied to the recovery folder.
const RECOVERY_EVERY: Duration = Duration::from_secs(5);

/// How many notes a prompt names before it only counts the rest.
const PROMPT_ITEMS: usize = 6;

/// The first free `Untitled.md`, `Untitled 2.md`, ... in `folder` (empty for the vault's top level).
/// File names are compared without case, as Windows does.
pub(super) fn untitled_path(folder: &str, taken: &[VaultPath]) -> Option<VaultPath> {
    untitled_path_with_extension(folder, "md", taken)
}

/// The first free `Untitled.<extension>`, `Untitled 2.<extension>`, ... in `folder` (empty for the
/// vault's top level). File names are compared without case, as Windows does, so every new file
/// type follows the same collision rule as a new note.
pub(super) fn untitled_path_with_extension(
    folder: &str,
    extension: &str,
    taken: &[VaultPath],
) -> Option<VaultPath> {
    let taken: HashSet<String> = taken.iter().map(|p| p.as_str().to_lowercase()).collect();
    let prefix = match folder {
        "" => String::new(),
        folder => format!("{folder}/"),
    };
    (1..=taken.len() + 1)
        .map(|n| match n {
            1 => format!("{prefix}Untitled.{extension}"),
            n => format!("{prefix}Untitled {n}.{extension}"),
        })
        .find(|name| !taken.contains(&name.to_lowercase()))
        .and_then(|name| VaultPath::new(&name).ok())
}

/// The operating system's text without its number: `Permission denied`.
fn os_reason(reason: &str) -> String {
    reason
        .split(" (os error ")
        .next()
        .unwrap_or(reason)
        .to_string()
}

/// A version-history error in words.
pub(super) fn vcs_reason(error: &VcsError) -> String {
    match error {
        VcsError::NotARepo => "this folder has no version history".to_string(),
        VcsError::GitBinaryMissing(why) | VcsError::Git(why) => why.clone(),
        VcsError::OfflinePolicyRefusal(_) => {
            "the repository's settings need the network, which Regolith does not use".to_string()
        }
        VcsError::Io(why) => os_reason(why),
        VcsError::Unresolved => "a merge or its conflicts are not finished".to_string(),
    }
}

impl RootView {
    // ---- notes without a file ----

    /// The folder a new note goes to: the open note's own, or the vault's top level.
    pub(super) fn new_note_folder(&self) -> String {
        self.open_ref()
            .and_then(|o| o.path.as_str().rsplit_once('/'))
            .map(|(folder, _)| folder.to_string())
            .unwrap_or_default()
    }

    /// Create an untitled note holding `text` in `folder`. The list on screen can be behind the disk,
    /// so a name that turns out to be taken is skipped.
    fn create_untitled(&mut self, folder: &str, text: &str) -> Result<OpenedNote, String> {
        let window = self
            .window_id
            .ok_or_else(|| self.msg("status.no_vault_open"))?;
        let mut taken = self.files.clone();
        for _ in 0..100 {
            let path = untitled_path(folder, &taken).ok_or_else(|| self.msg("rename.invalid"))?;
            match self.with_session(|s| s.new_note(window, &path, text)) {
                Some(Ok(opened)) => {
                    self.log
                        .event("note", &format!("created {}", path.as_str()));
                    self.refresh_files();
                    return Ok(opened);
                }
                Some(Err(WorkspaceError::Vault(VaultError::AlreadyExists(_)))) => taken.push(path),
                Some(Err(error)) => return Err(self.failure_text(&error)),
                None => return Err(self.msg("status.no_vault_open")),
            }
        }
        Err(self.msg("status.no_free_name"))
    }

    /// File → New note: a new file beside the open note, in its own tab, ready to type in.
    pub(super) fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.new_note_folder();
        self.new_note_in(&folder, window, cx);
    }

    pub(super) fn new_note_in(
        &mut self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.leave_active_tab(cx) {
            return;
        }
        match self.create_untitled(folder, "") {
            Ok(opened) => {
                self.stash_active_tab();
                self.add_tab(window, cx);
                self.show_opened(&opened, cx);
                let editor = self.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            }
            Err(reason) => self.report_failure("status.create_failed", "new note", &reason),
        }
        cx.notify();
    }

    /// Text typed into a tab that has no note becomes a note at once, so autosave, history and
    /// recovery all apply to it. Returns false when it could not be written; the text stays in the tab.
    pub(super) fn adopt_untitled(
        &mut self,
        source: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = source.read(cx).text().to_string();
        let empty_note = self
            .all_tabs()
            .any(|t| t.editor == *source && t.open.is_none() && t.view == TabView::Note);
        if !empty_note || text.is_empty() || self.window_id.is_none() {
            return false;
        }
        match self.create_untitled("", &text) {
            Ok(opened) => {
                let version = self
                    .with_session(|s| s.document(opened.doc).map(|d| d.version))
                    .flatten()
                    .unwrap_or_default();
                let name = opened.path.file_name().to_string();
                let note = OpenNote {
                    path: opened.path,
                    doc: opened.doc,
                    view: opened.view,
                    map: CrMap::default(),
                    version,
                };
                let other = self.other.as_mut().map(|o| o.tabs.tabs_mut());
                if let Some(tab) = self
                    .tabs
                    .tabs_mut()
                    .iter_mut()
                    .chain(other.into_iter().flatten())
                    .find(|t| t.payload.editor == *source)
                {
                    tab.payload.open = Some(note);
                }
                self.status = self.msgf("status.saved", &[("name", &name)]);
                cx.notify();
                true
            }
            Err(reason) => {
                self.report_failure("status.create_failed", "untitled note", &reason);
                cx.notify();
                false
            }
        }
    }

    /// Close every window of the application. Each one saves first, and one whose text cannot be saved
    /// stays open and asks, as when its close button is pressed.
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.log.event("command", "quit");
        let mine = window.window_handle();
        for other in cx.windows().into_iter().filter(|w| *w != mine) {
            cx.defer(move |cx| {
                let _ = other.update(cx, |root, window, cx| {
                    if let Ok(view) = root.downcast::<RootView>() {
                        view.update(cx, |view, cx| view.leave_window(window, cx));
                    }
                });
            });
        }
        self.leave_window(window, cx);
    }

    fn leave_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_and_release(Leaving::Window, cx) {
            window.remove_window();
        }
    }

    /// A failure in words. The debug form goes to the log only (U43).
    pub(super) fn failure_text(&self, error: &WorkspaceError) -> String {
        match error {
            WorkspaceError::Vault(VaultError::NotFound(path)) => {
                self.msgf("failure.not_found", &[("name", path.as_str())])
            }
            WorkspaceError::Vault(VaultError::AlreadyExists(path)) => {
                self.msgf("failure.exists", &[("name", path.as_str())])
            }
            WorkspaceError::Vault(VaultError::Io(reason)) | WorkspaceError::Io(reason) => {
                os_reason(reason)
            }
            WorkspaceError::Vault(VaultError::InvalidPath(path)) => {
                self.msgf("failure.path", &[("name", path)])
            }
            WorkspaceError::DirtyDocuments(paths) => {
                let names: Vec<&str> = paths.iter().map(|p| p.as_str()).collect();
                self.msgf("failure.dirty", &[("name", &names.join(", "))])
            }
            WorkspaceError::Vcs(error) => vcs_reason(error),
            WorkspaceError::Open(_) => self.msg("failure.not_utf8"),
            WorkspaceError::Unknown(reason)
            | WorkspaceError::InvalidSetting(reason)
            | WorkspaceError::Layout(reason)
            | WorkspaceError::Ipc(reason) => os_reason(reason),
            WorkspaceError::Editor(_) => self.msg("failure.edit"),
        }
    }

    /// What went wrong in a session call that did not succeed: no session, or its error.
    pub(super) fn call_failure<T>(&self, result: &Option<Result<T, WorkspaceError>>) -> String {
        match result {
            Some(Err(error)) => self.failure_text(error),
            _ => self.msg("status.no_vault_open"),
        }
    }

    pub(super) fn report_failure(&mut self, message: &str, what: &str, reason: &str) {
        self.log.event("error", &format!("{what}: {reason}"));
        self.status = self.msgf(message, &[("reason", reason)]);
    }

    // ---- saving what is not in front ----

    /// Save every note that has unsaved changes, whichever pane or tab holds it. The active tab's own
    /// save reports itself; here only a failure is said.
    pub(super) fn save_other_documents(&mut self, cx: &mut Context<Self>) {
        let active = self.open_ref().map(|o| o.doc);
        let dirty = self
            .with_session(|s| s.dirty_documents())
            .unwrap_or_default();
        for doc in dirty.into_iter().filter(|d| Some(*d) != active) {
            let Some(path) = self
                .with_session(|s| s.document(doc).map(|d| d.path))
                .flatten()
            else {
                continue;
            };
            match self.with_session(|s| s.save(doc)) {
                Some(Ok(SaveResult::Conflict)) => {
                    if crate::basetab::is_base_path(path.as_str()) {
                        self.mark_base_save_failed(&path, "the base file changed on disk");
                    }
                    self.status = self.msgf("status.conflict", &[("name", path.file_name())]);
                }
                Some(Ok(_)) => {
                    self.save_failures.remove(path.as_str());
                    if crate::basetab::is_base_path(path.as_str())
                        && let Some(text) = self
                            .with_session(|s| s.editor(doc).map(|e| e.text()))
                            .flatten()
                    {
                        self.mark_base_saved_at(&path, &text);
                    }
                    self.log.event(
                        "save",
                        &format!("saved {} in the background", path.as_str()),
                    );
                }
                Some(Err(error)) => {
                    let reason = self.failure_text(&error);
                    self.save_failures
                        .insert(path.as_str().to_string(), reason.clone());
                    if crate::basetab::is_base_path(path.as_str()) {
                        self.mark_base_save_failed(&path, &reason);
                    }
                    self.log
                        .event("error", &format!("saving {}: {error:?}", path.as_str()));
                    self.status = self.msgf(
                        "status.save_failed",
                        &[("name", path.file_name()), ("reason", &reason)],
                    );
                }
                None => {
                    if crate::basetab::is_base_path(path.as_str()) {
                        self.mark_base_save_failed(&path, "no vault is open");
                    }
                }
            }
        }
        cx.notify();
    }

    /// Copy unsaved text to the recovery folder now and then (REQ-VLT-6), so a crash or a power cut
    /// costs seconds even with autosave off. Runs on the UI tick; it does nothing without new edits.
    pub(super) fn tick_recovery(&mut self, cx: &mut Context<Self>) {
        if self.recovery_seq == self.edit_seq || self.recovery_at.elapsed() < RECOVERY_EVERY {
            return;
        }
        self.recovery_at = Instant::now();
        self.recovery_seq = self.edit_seq;
        let mut copies = match self.with_session(|s| s.stage_recovery()) {
            Some(Ok(copies)) if !copies.is_empty() => copies,
            Some(Err(error)) => {
                self.log
                    .event("error", &format!("recovery copy failed: {error:?}"));
                return;
            }
            _ => return,
        };
        // A disk can take a second for one synced write, and this runs while the user types.
        let written = cx.background_executor().spawn(async move {
            copies
                .iter_mut()
                .filter_map(|copy| copy.work.take())
                .map(|(stager, bytes)| stager.write(bytes))
                .collect::<Vec<_>>()
                .into_iter()
                .zip(copies)
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let written = written.await;
            let _ = this.update(cx, |this, _| this.keep_recovery(written));
        })
        .detach();
    }

    fn keep_recovery(
        &mut self,
        written: Vec<(
            Result<regolith_markdown_vault_core::Staged, regolith_markdown_vault_core::VaultError>,
            regolith_markdown_workspace::RecoveryCopy,
        )>,
    ) {
        let mut kept = 0;
        for (staged, copy) in written {
            let done = match staged {
                Ok(staged) => self.with_session(|s| s.keep_recovery(copy, staged)),
                Err(error) => Some(Err(regolith_markdown_workspace::WorkspaceError::Vault(
                    error,
                ))),
            };
            match done {
                Some(Ok(true)) => kept += 1,
                Some(Err(error)) => {
                    // Tried again with the next tick, not only after the next edit.
                    self.recovery_seq = self.edit_seq.wrapping_sub(1);
                    self.log
                        .event("error", &format!("recovery copy failed: {error:?}"));
                }
                Some(Ok(false)) | None => {}
            }
        }
        if kept > 0 {
            self.log
                .event("recovery", &format!("kept a copy of {kept} unsaved notes"));
        }
    }

    // ---- leaving ----

    /// Save everything and release the window's session. Returns false, with a prompt on screen, when
    /// some text could not be saved; the window and its session are then untouched.
    pub(super) fn save_and_release(&mut self, leaving: Leaving, cx: &mut Context<Self>) -> bool {
        self.remember_folds(cx);
        let editors: Vec<Entity<EditorState>> = self.all_tabs().map(|t| t.editor.clone()).collect();
        for editor in editors {
            self.push_editor_edits(&editor, cx);
        }
        // Loose files and boards have no session document, so the window writes them (D279, §17 C2).
        self.save_all_loose(cx);
        self.save_all_canvas(cx);
        self.save_all_drawio(cx);
        self.sync_all_excalidraw_sources(cx);
        self.save_all_inline_diagrams(cx);
        self.remember_canvas_viewports();
        if leaving == Leaving::Window {
            self.save_layout(true);
        }
        let mut unsaved = self.unsaved_beside_session();
        let Some(id) = self.window_id else {
            if unsaved.is_empty() {
                return true;
            }
            self.ask_about_unsaved(leaving, unsaved, cx);
            return false;
        };
        if unsaved.is_empty() {
            let root = self.vault_root.clone();
            let closed = self
                .ws
                .borrow_mut()
                .close_window(id, Some(UnsavedChoice::Save));
            self.log
                .event(leaving.log_kind(), &format!("closed: {closed:?}"));
            if closed.is_ok() {
                self.windows.borrow_mut().remove(&id);
                if matches!(
                    closed,
                    Ok(WindowClosed::Closed {
                        session_released: true
                    })
                ) {
                    release_fixture_copy(&root, &self.ws, &self.log);
                }
                return true;
            }
        } else {
            self.save_other_documents(cx);
        }
        unsaved.extend(self.unsaved_documents().into_iter().map(|(_, path)| path));
        self.ask_about_unsaved(leaving, unsaved, cx);
        false
    }

    /// Session documents that still have unsaved changes.
    fn unsaved_documents(&self) -> Vec<(DocumentId, String)> {
        self.with_session(|s| {
            s.dirty_documents()
                .into_iter()
                .filter_map(|d| s.document(d).map(|i| (d, i.path.as_str().to_string())))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Loose files, boards and note tabs without a file that still hold unsaved text.
    fn unsaved_beside_session(&self) -> Vec<String> {
        self.all_tabs()
            .filter(|t| {
                (t.open.is_none() && self.tab_dirty(t))
                    || self.diagram_of(t).is_some_and(DiagramState::unsaved)
                    || t.view == TabView::Drawio && self.tab_dirty(t)
                    || (t.view == TabView::ImageEditor
                        && self.image_editor.as_ref().is_some_and(|e| e.unsaved()))
            })
            .map(|t| self.tab_payload_name(t))
            .collect()
    }

    fn ask_about_unsaved(&mut self, leaving: Leaving, items: Vec<String>, cx: &mut Context<Self>) {
        self.log.event(
            "prompt",
            &format!("unsaved text stops the close: {}", items.join(", ")),
        );
        self.prompt = Some(PromptState {
            title: self.msg("unsaved.title"),
            body: self.msg("unsaved.body"),
            items,
            error: None,
            buttons: vec![
                (
                    self.msg("unsaved.copies"),
                    Variant::Primary,
                    PromptAction::KeepCopies(leaving),
                ),
                (
                    self.msg("unsaved.discard"),
                    Variant::Danger,
                    PromptAction::LeaveAnyway(leaving),
                ),
                (
                    self.msg("unsaved.cancel"),
                    Variant::Secondary,
                    PromptAction::Dismiss,
                ),
            ],
            focus: cx.focus_handle(),
            focus_pending: true,
        });
        cx.notify();
    }

    /// Write every unsaved text to a new file beside its own.
    fn copy_unsaved(&mut self) -> Result<Vec<String>, String> {
        let label = self.msg("unsaved.copy_label");
        let mut written = Vec::new();
        for (doc, path) in self.unsaved_documents() {
            let path = VaultPath::new(&path).map_err(|e| format!("{e:?}"))?;
            let copy = self.with_session(|s| {
                let bytes = s.editor(doc).map(|e| e.to_bytes()).unwrap_or_default();
                s.save_text_beside(&path, &label, &bytes)
            });
            match copy {
                Some(Ok(copy)) => written.push(copy.as_str().to_string()),
                Some(Err(error)) => return Err(self.failure_text(&error)),
                None => return Err(self.msg("status.no_vault_open")),
            }
        }
        // The board in front is on the window, the others on their tabs.
        let mut boards: Vec<(VaultPath, String)> = Vec::new();
        let mut loose: Vec<(PathBuf, String)> = Vec::new();
        for state in self
            .canvas
            .iter()
            .chain(self.all_tabs().filter_map(|t| t.canvas.as_ref()))
            .filter(|c| c.is_dirty())
        {
            if let Some(path) = &state.path {
                boards.push((path.clone(), state.doc.to_json_string()));
            }
        }
        for state in self.all_tabs().filter_map(|t| t.loose.as_ref()) {
            if state.buffer.is_dirty() {
                loose.push((state.path.clone(), state.buffer.text()));
            }
        }
        for (path, text) in boards {
            match self.with_session(|s| s.save_text_beside(&path, &label, text.as_bytes())) {
                Some(Ok(copy)) => written.push(copy.as_str().to_string()),
                Some(Err(error)) => return Err(self.failure_text(&error)),
                None => return Err(self.msg("status.no_vault_open")),
            }
        }
        let drawings: Vec<(Option<String>, &'static str, String)> = self
            .all_tabs()
            .filter_map(|t| self.diagram_of(t))
            .filter(|d| d.inline.is_none() && d.unsaved())
            .map(|d| (d.path.clone(), d.extension(), d.source.clone()))
            .collect();
        for (path, extension, source) in drawings {
            let file = path.unwrap_or_else(|| "diagram".to_string());
            let at = self.vault_root.join(&file);
            let dir = at.parent().unwrap_or(&self.vault_root);
            let stem = at
                .file_stem()
                .map_or("diagram".into(), |s| s.to_string_lossy());
            let copy = crate::durable::write_beside(
                dir,
                &format!("{stem} ({label})"),
                extension,
                source.as_bytes(),
            )
            .map_err(|e| e.to_string())?;
            written.push(copy.display().to_string());
        }
        let drawios: Vec<(VaultPath, Vec<u8>)> = self
            .all_tabs()
            .filter(|t| t.view == TabView::Drawio)
            .filter_map(|t| {
                let state = if self
                    .tabs
                    .active()
                    .is_some_and(|active| std::ptr::eq(&active.payload, t))
                {
                    self.drawio.as_ref()
                } else {
                    t.drawio.as_ref()
                }?;
                if !state.is_dirty() {
                    return None;
                }
                let path = state.path.clone()?;
                let bytes = state.serialize().ok()?;
                Some((path, bytes))
            })
            .collect();
        for (path, bytes) in drawios {
            match self.with_session(|s| s.save_text_beside(&path, &label, &bytes)) {
                Some(Ok(copy)) => written.push(copy.as_str().to_string()),
                Some(Err(error)) => return Err(self.failure_text(&error)),
                None => return Err(self.msg("status.no_vault_open")),
            }
        }
        let image_open = self.all_tabs().any(|t| t.view == TabView::ImageEditor);
        if let Some(editor) = self
            .image_editor
            .as_mut()
            .filter(|e| image_open && e.unsaved())
        {
            let copy = crate::durable::write_beside(
                &super::media::folder_of_image(&self.vault_root, &editor.path),
                &format!("{}-edited", editor.path.stem()),
                "png",
                &encode_png(editor.session.current()),
            )
            .map_err(|e| e.to_string())?;
            editor.saved_revision = editor.session.revision();
            written.push(copy.display().to_string());
        }
        for (path, text) in loose {
            written.push(copy_beside(&path, &label, text.as_bytes()).map_err(|e| e.to_string())?);
        }
        Ok(written)
    }

    // ---- the text of a run that crashed ----

    /// Ask about text an earlier run left, once the vault is open (REQ-VLT-6).
    pub(super) fn offer_recovery(&mut self, cx: &mut Context<Self>) {
        let left = match self.with_session(|s| s.left_behind()) {
            Some(Ok(left)) => left,
            Some(Err(error)) => {
                self.log
                    .event("error", &format!("recovery list failed: {error:?}"));
                return;
            }
            None => return,
        };
        if left.is_empty() {
            return;
        }
        self.log.event(
            "recovery",
            &format!(
                "{} notes have text from a run that did not end well",
                left.len()
            ),
        );
        self.prompt = Some(PromptState {
            title: self.msg("recovery.title"),
            body: self.msg("recovery.body"),
            items: left.iter().map(|e| e.path.as_str().to_string()).collect(),
            error: None,
            buttons: vec![
                (
                    self.msg("recovery.restore"),
                    Variant::Primary,
                    PromptAction::RestoreRecovered,
                ),
                (
                    self.msg("recovery.discard"),
                    Variant::Danger,
                    PromptAction::DiscardRecovered,
                ),
                (
                    self.msg("recovery.later"),
                    Variant::Secondary,
                    PromptAction::Dismiss,
                ),
            ],
            focus: cx.focus_handle(),
            focus_pending: true,
        });
        cx.notify();
    }

    fn settle_recovered(&mut self, restore: bool) -> Result<usize, String> {
        let label = self.msg("recovery.copy_label");
        let outcome = self.with_session(|s| -> Result<usize, WorkspaceError> {
            let left = s.left_behind()?;
            for entry in &left {
                if restore {
                    s.save_text_beside(&entry.path, &label, &entry.bytes)?;
                }
                // Only after its text is safe.
                s.discard_recovery(entry.id)?;
            }
            Ok(left.len())
        });
        match outcome {
            Some(Ok(count)) => Ok(count),
            Some(Err(error)) => Err(self.failure_text(&error)),
            None => Err(self.msg("status.no_vault_open")),
        }
    }

    // ---- the trash ----

    /// Change how long trashed notes are kept. When that would delete some now, ask first (D19).
    pub(super) fn choose_trash_retention(
        &mut self,
        secs: i64,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let expired = crate::trash::expired_count(&self.vault_root, now_secs(), secs);
        if expired == 0 || secs >= crate::themepref::trash_ttl_secs() {
            self.set_trash_retention(secs, &label);
            cx.notify();
            return;
        }
        self.log.event(
            "prompt",
            &format!("a shorter retention would delete {expired} trashed notes"),
        );
        self.prompt = Some(PromptState {
            title: self.msg("trash.shorten_title"),
            body: self.msgf(
                "trash.shorten_body",
                &[("count", &expired.to_string()), ("interval", &label)],
            ),
            items: Vec::new(),
            error: None,
            buttons: vec![
                (
                    self.msg("trash.shorten_keep"),
                    Variant::Primary,
                    PromptAction::Dismiss,
                ),
                (
                    self.msg("trash.shorten_delete"),
                    Variant::Danger,
                    PromptAction::ShortenTrash(secs, label),
                ),
            ],
            focus: cx.focus_handle(),
            focus_pending: true,
        });
        cx.notify();
    }

    fn set_trash_retention(&mut self, secs: i64, label: &str) {
        if let Err(reason) = crate::themepref::set_trash_ttl_secs(secs) {
            self.report_failure("status.setting_failed", "trash retention", &reason);
            return;
        }
        self.status = self.msgf("settings.trash_updated", &[("interval", label)]);
        self.log
            .event("settings", &format!("trash retention {label}"));
        match crate::trash::purge_expired(&self.vault_root, now_secs(), secs) {
            Ok(removed) if !removed.is_empty() => {
                self.log
                    .event("trash", &format!("timer purged {} notes", removed.len()));
                self.refresh_trash_state();
            }
            Ok(_) => {}
            Err(e) => self.log.event("error", &format!("trash purge failed: {e}")),
        }
    }

    // ---- the prompt itself ----

    /// Press a prompt button. `leave` runs when the window itself must now close.
    pub(super) fn run_prompt(
        &mut self,
        action: PromptAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.log.event("prompt", &format!("chose {action:?}"));
        let failed = match action {
            PromptAction::Dismiss => None,
            PromptAction::KeepCopies(leaving) => match self.copy_unsaved() {
                Ok(written) => {
                    self.log
                        .event("save", &format!("kept copies: {}", written.join(", ")));
                    self.leave_now(leaving, window, cx);
                    None
                }
                Err(reason) => Some(reason),
            },
            PromptAction::LeaveAnyway(leaving) => {
                self.leave_now(leaving, window, cx);
                None
            }
            PromptAction::RestoreRecovered => match self.settle_recovered(true) {
                Ok(count) => {
                    self.refresh_files();
                    self.status = self.msgf("recovery.restored", &[("count", &count.to_string())]);
                    None
                }
                Err(reason) => Some(reason),
            },
            PromptAction::DiscardRecovered => self.settle_recovered(false).err(),
            PromptAction::ShortenTrash(secs, label) => {
                self.set_trash_retention(secs, &label);
                None
            }
            PromptAction::TrashFolder(folder) => self.trash_folder(&folder, window, cx).err(),
            PromptAction::DeleteDrawioPage(page) => {
                self.drawio_delete_page_confirmed(page, cx);
                None
            }
        };
        match failed {
            // The question stays until the text is safe or the user lets it go.
            Some(reason) => {
                self.log.event("error", &format!("prompt: {reason}"));
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.error = Some(reason);
                }
            }
            None => self.dismiss_prompt(),
        }
        cx.notify();
    }

    /// Take the prompt down and give the keyboard back to the page.
    pub(super) fn dismiss_prompt(&mut self) {
        if self.prompt.take().is_some() {
            self.note_find_refocus = true;
        }
    }

    /// Release the session without saving and close the window or the vault.
    fn leave_now(&mut self, leaving: Leaving, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.vault_root.clone();
        if let Some(id) = self.window_id {
            let closed = self
                .ws
                .borrow_mut()
                .close_window(id, Some(UnsavedChoice::Discard));
            self.log
                .event(leaving.log_kind(), &format!("closed: {closed:?}"));
            self.windows.borrow_mut().remove(&id);
            if matches!(
                closed,
                Ok(WindowClosed::Closed {
                    session_released: true
                })
            ) {
                release_fixture_copy(&root, &self.ws, &self.log);
            }
        }
        match leaving {
            Leaving::Window => window.remove_window(),
            Leaving::Vault => self.show_closed_vault(window, cx),
        }
    }

    /// The prompt over the window: a dimmed page and a card with the question, the notes it is about
    /// and its buttons. A click beside the card does nothing, because no answer is not an answer.
    pub(super) fn prompt_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let state = self.prompt.as_ref()?;
        let more = state.items.len().saturating_sub(PROMPT_ITEMS);
        let title = state.title.clone();
        let focus = state.focus.clone();
        let items = state.items.iter().take(PROMPT_ITEMS).cloned();
        let list = (!state.items.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(self.metrics.space(1))
                .px(self.metrics.space(3))
                .py(self.metrics.space(2))
                .border_1()
                .border_color(rgb(p.border_subtle))
                .bg(rgb(p.background))
                .children(items.map(|name| {
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name)
                }))
                .children((more > 0).then(|| {
                    div()
                        .text_color(rgb(p.muted))
                        .child(self.msgf("prompt.more", &[("count", &more.to_string())]))
                }))
        });
        let body = state.body.clone();
        let error = state.error.clone();
        let buttons: Vec<(String, Variant, PromptAction)> = state.buttons.clone();
        let buttons: Vec<AnyElement> = buttons
            .into_iter()
            .enumerate()
            .map(|(i, (label, variant, action))| {
                self.button(
                    ("prompt-button", i),
                    Content::Label(label),
                    variant,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, window, cx| this.run_prompt(action.clone(), window, cx)),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("prompt-scrim")
                .occlude()
                .capture_any_mouse_down(cx.listener(|this, ev, _, _| this.note_press(ev)))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .p(self.metrics.space(4))
                .bg(with_alpha(p.background, 0.7))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("prompt-card")
                        .role(Role::Dialog)
                        .aria_label(title.clone())
                        .track_focus(&focus)
                        .w_full()
                        .max_w(px(520. * self.metrics.ui_scale))
                        .p(self.metrics.space(5))
                        .flex()
                        .flex_col()
                        .gap(self.metrics.space(3))
                        .border_1()
                        .rounded(self.metrics.radius())
                        .border_color(rgb(p.border_strong))
                        .bg(rgb(p.surface))
                        .text_color(rgb(p.text))
                        .child(
                            div()
                                .text_size(TypeRole::SectionTitle.size(&self.metrics))
                                .font_weight(TypeRole::SectionTitle.weight(&self.metrics))
                                .child(title),
                        )
                        .child(div().text_color(rgb(p.muted)).child(body))
                        .children(list)
                        .children(error.map(|e| div().text_color(rgb(p.error)).child(e)))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_end()
                                .gap(self.metrics.space(2))
                                .children(buttons),
                        ),
                )
                .into_any_element(),
        )
    }
}

/// Seconds since the Unix epoch.
pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Write `bytes` to a new file beside `path`, outside any vault. Never overwrites.
fn copy_beside(path: &Path, label: &str, bytes: &[u8]) -> std::io::Result<String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 1..1000 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let copy = path.with_file_name(format!("{stem} ({label}{suffix}){ext}"));
        match crate::durable::write_new(&copy, bytes) {
            Ok(()) => return Ok(copy.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::TempDir;

    #[test]
    fn an_untitled_note_takes_the_first_free_name() {
        let taken: Vec<VaultPath> = ["untitled.md", "a/Untitled.md", "Untitled 2.md"]
            .iter()
            .map(|p| VaultPath::new(p).unwrap())
            .collect();
        let name = |folder| untitled_path(folder, &taken).unwrap().as_str().to_string();
        assert_eq!(name(""), "Untitled 3.md", "case does not make a name free");
        assert_eq!(name("a"), "a/Untitled 2.md");
        assert_eq!(name("b"), "b/Untitled.md");

        // Standalone creation uses its own extension, inside the folder menu's clicked folder
        // when one was given (Mermaid new files are `.mermaid`, not the compatibility `.mmd`).
        assert_eq!(
            untitled_path_with_extension("", "mermaid", &[])
                .unwrap()
                .as_str(),
            "Untitled.mermaid"
        );
        assert_eq!(
            untitled_path_with_extension("notes", "mermaid", &[])
                .unwrap()
                .as_str(),
            "notes/Untitled.mermaid"
        );
        assert_eq!(
            untitled_path_with_extension("notes", "txt", &taken)
                .unwrap()
                .as_str(),
            "notes/Untitled.txt",
            "a folder target only collides with files in that folder"
        );
        let nested = [VaultPath::new("notes/Untitled.txt").unwrap()];
        assert_eq!(
            untitled_path_with_extension("notes", "txt", &nested)
                .unwrap()
                .as_str(),
            "notes/Untitled 2.txt"
        );
    }

    #[test]
    fn a_copy_beside_a_loose_file_never_overwrites() {
        let dir = TempDir::new("copy_beside").expect("temp dir");
        dir.write("n.txt", b"original").expect("write");
        let path = dir.path().join("n.txt");
        copy_beside(&path, "unsaved copy", b"one").expect("first");
        copy_beside(&path, "unsaved copy", b"two").expect("second");
        assert_eq!(dir.read("n (unsaved copy).txt").expect("read"), b"one");
        assert_eq!(dir.read("n (unsaved copy 2).txt").expect("read"), b"two");
        assert_eq!(dir.read("n.txt").expect("read"), b"original");
    }
}
