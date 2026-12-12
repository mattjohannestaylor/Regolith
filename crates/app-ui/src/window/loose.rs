//! Editable one-off Markdown files outside every vault (D279, REQ-WIN-12).
//!
//! A loose tab owns its document: the window keeps a `TextBuffer` (byte-exact framing) and the
//! file's bytes as last read or written. There is no session, no index, no recent entry and no
//! `.regolith` folder; a save writes the file directly with a temporary file and a rename, and
//! refuses when the file changed on disk since it was read (no three-way merge for a loose file).

use super::*;

/// What one loose save did, for the status bar and the log.
enum LooseSave {
    /// Nothing to write: the buffer matches the file.
    Clean,
    /// The file was written; the name is for the status message.
    Saved(String),
    /// Nothing was written: the file changed on disk since it was read.
    ChangedOnDisk(String),
    /// Nothing was written: the write or the read failed.
    Failed(String, String),
}

impl RootView {
    /// Open one or more loose files, one tab each, in argument order (D279). The first file is
    /// focused and every other opens behind it. A path already shown in either pane is focused
    /// instead of opened twice.
    pub(super) fn open_loose_notes(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut first = None;
        for path in paths {
            let Some(path) = crate::oneoff::local_markdown_file(path) else {
                self.log
                    .event("loose", &format!("refused {}", path.display()));
                self.status = self.msgf(
                    "status.loose_failed",
                    &[
                        ("name", &path.display().to_string()),
                        ("reason", "it is not an existing local Markdown file"),
                    ],
                );
                continue;
            };
            let id = match self.focus_loose_path(&path, window, cx) {
                Some(id) => Some(id),
                None => self.open_loose_tab(path, window, cx),
            };
            if first.is_none() {
                first = id;
            }
        }
        if let Some(id) = first
            && self.tabs.active().map(|t| t.id) != Some(id)
        {
            self.switch_tab(id, window, cx);
        }
        if self.window_id.is_none() {
            // D279: a window with no vault keeps one placeholder tab behind the picker (D251). With
            // the picker gone it would show as a second, empty "Untitled" tab, so drop it.
            let idle: Vec<TabId> = self
                .tabs
                .tabs()
                .iter()
                .filter(|tab| tab.payload.open.is_none() && tab.payload.loose.is_none())
                .map(|tab| tab.id)
                .collect();
            for id in idle {
                if self.tabs.active().map(|t| t.id) != Some(id) {
                    self.tabs.take(id);
                }
            }
        }
        // The status line followed every file as it opened; point it at the tab left on screen.
        if let Some(path) = self.tab().loose.as_ref().map(|loose| loose.path.clone()) {
            self.status = crate::oneoff::title(&path);
        }
        cx.notify();
    }

    /// Focus the tab that already shows `path`, in either pane (D279). Returns its id.
    fn focus_loose_path(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let shows = |tab: &crate::tabs::Tab<NoteTab>| {
            tab.payload
                .loose
                .as_ref()
                .is_some_and(|loose| loose.path.as_path() == path)
        };
        if let Some(id) = self.tabs.tabs().iter().find(|t| shows(t)).map(|t| t.id) {
            self.switch_tab(id, window, cx);
            return Some(id);
        }
        let id = self
            .other
            .as_ref()
            .and_then(|other| other.tabs.tabs().iter().find(|t| shows(t)).map(|t| t.id));
        if let Some(id) = id {
            self.switch_pane(window, cx);
            self.switch_tab(id, window, cx);
            return Some(id);
        }
        None
    }

    /// Read `path` and open it as its own editable tab. Returns `None` when the file cannot be read
    /// or is not UTF-8; the message says why.
    fn open_loose_tab(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let base = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.log
                    .event("loose", &format!("cannot read {}: {error}", path.display()));
                self.status = self.msgf(
                    "status.loose_failed",
                    &[
                        ("name", &path.display().to_string()),
                        ("reason", &error.to_string()),
                    ],
                );
                return None;
            }
        };
        let buffer = match regolith_markdown_text_buffer::open(&base) {
            Ok(buffer) => buffer,
            Err(error) => {
                self.log.event(
                    "loose",
                    &format!("{} is not UTF-8: {error:?}", path.display()),
                );
                self.status = self.msgf(
                    "status.loose_failed",
                    &[
                        ("name", &path.display().to_string()),
                        ("reason", "it is not valid UTF-8 text"),
                    ],
                );
                return None;
            }
        };
        let text = buffer.text();
        let map = CrMap::from_session_text(&text);
        let editor_text = sync::editor_text(&text);
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        let id = self.tabs.open(NoteTab {
            open: None,
            editor: editor.clone(),
            scroll: ScrollHandle::new(),
            pdf: None,
            graph: None,
            history: None,
            trash: None,
            attachment: None,
            diagram: None,
            canvas: None,
            panel: None,
            foreign: None,
            loose: Some(LooseState {
                path: path.clone(),
                buffer,
                map,
                base,
            }),
            view: TabView::Loose,
            collapsed: BTreeSet::new(),
        });
        editor.update(cx, |ed, cx| {
            ed.set_text(editor_text, cx);
            // The load is not an edit of the buffer: nothing was typed.
            let _ = ed.take_edits();
        });
        self.log
            .event("loose", &format!("opened {}", path.display()));
        self.status = crate::oneoff::title(&path);
        self.after_tab_change(window, cx);
        Some(id)
    }

    /// The loose file shown by the tab whose editor is `source`, in either pane.
    pub(super) fn loose_of_editor(&self, source: &Entity<EditorState>) -> Option<&LooseState> {
        self.all_tabs()
            .find(|tab| tab.editor == *source)
            .and_then(|tab| tab.loose.as_ref())
    }

    /// The same tab, mutably.
    fn loose_of_editor_mut(&mut self, source: &Entity<EditorState>) -> Option<&mut LooseState> {
        if let Some(tab) = self
            .tabs
            .tabs_mut()
            .iter_mut()
            .find(|tab| tab.payload.editor == *source)
        {
            return tab.payload.loose.as_mut();
        }
        let other = self.other.as_mut()?;
        let tab = other
            .tabs
            .tabs_mut()
            .iter_mut()
            .find(|tab| tab.payload.editor == *source)?;
        tab.payload.loose.as_mut()
    }

    /// Give a loose tab's buffer the edits the editor queued (D279). This mirrors the session path:
    /// the same `edits_to_transaction` and `CrMap`, so a typed `\n` becomes the file's own line break
    /// and a save writes the same bytes the vault path would.
    pub(super) fn push_loose_edits(
        &mut self,
        source: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (edits, selection, keystroke) = source.update(cx, |ed, _| {
            (
                ed.take_edits(),
                ed.selection(),
                ed.last_edit_was_keystroke(),
            )
        });
        if edits.is_empty() {
            return true;
        }
        // A loose tab has no document version for the find tick to watch (D357 review): bump
        // the find state's own counter so its highlights refresh on the next tick.
        if let Some(state) = &mut self.note_find
            && state.editor.entity_id().as_u64() == source.entity_id().as_u64()
        {
            state.loose_version += 1;
        }
        let Some(map) = self.loose_of_editor(source).map(|loose| loose.map.clone()) else {
            return false;
        };
        let tx = match sync::edits_to_transaction(&edits, &map, Vec::new(), selection, keystroke) {
            Ok(tx) => tx,
            Err(error) => {
                self.log.event(
                    "error",
                    &format!("loose edits did not become a transaction: {error:?}"),
                );
                self.reload_loose(source, cx);
                return false;
            }
        };
        let rebuild = sync::map_needs_rebuild(&map, &tx);
        let applied = self
            .loose_of_editor_mut(source)
            .map(|loose| loose.buffer.apply(tx));
        match applied {
            Some(Ok(_)) => {}
            other => {
                self.log.event(
                    "error",
                    &format!(
                        "the loose buffer refused an edit: {:?}",
                        other.map(|result| result.map(|_| ()))
                    ),
                );
                self.reload_loose(source, cx);
                return false;
            }
        }
        if rebuild && let Some(loose) = self.loose_of_editor_mut(source) {
            loose.map = CrMap::from_session_text(&loose.buffer.text());
        }
        // The outline cache is keyed by a vault document's version; a loose tab has none.
        self.outline_cache = None;
        true
    }

    /// Load the loose buffer's text into its editor again. Used when a delta cannot be shown.
    fn reload_loose(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) {
        let Some(text) = self
            .loose_of_editor(source)
            .map(|loose| sync::editor_text(&loose.buffer.text()))
        else {
            return;
        };
        source.update(cx, |ed, cx| {
            ed.set_text(text, cx);
            let _ = ed.take_edits();
        });
        self.log
            .event("sync", "the loose editor loaded the buffer's text again");
    }

    /// Undo or redo a loose tab from its own buffer: the editor asked, and the history is not in a
    /// session because there is none (D279).
    pub(super) fn loose_undo_redo(
        &mut self,
        source: &Entity<EditorState>,
        redo: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.push_loose_edits(source, cx) {
            return;
        }
        let Some(old_map) = self.loose_of_editor(source).map(|loose| loose.map.clone()) else {
            return;
        };
        let applied = self.loose_of_editor_mut(source).and_then(|loose| {
            if redo {
                loose.buffer.redo()
            } else {
                loose.buffer.undo()
            }
        });
        let Some(applied) = applied else {
            return;
        };
        let Some(new_text) = self
            .loose_of_editor(source)
            .map(|loose| loose.buffer.text())
        else {
            return;
        };
        match sync::applied_to_editor_edits(&applied, &old_map, &new_text) {
            Ok(edits) => {
                source.update(cx, |ed, cx| {
                    for (range, replacement) in &edits {
                        ed.apply_external_edit(range.clone(), replacement, cx);
                    }
                });
                if let Some(loose) = self.loose_of_editor_mut(source) {
                    loose.map = CrMap::from_session_text(&loose.buffer.text());
                }
            }
            Err(error) => {
                self.log.event(
                    "sync",
                    &format!(
                        "a loose delta could not be shown ({error:?}); loading the text again"
                    ),
                );
                self.reload_loose(source, cx);
            }
        }
        self.outline_cache = None;
        self.refresh_outline(cx);
        cx.notify();
    }

    /// Save the active tab when it is a loose file. Returns whether the file is now clean.
    pub(super) fn save_loose_active(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(source) = self.tab().loose.as_ref().map(|_| self.editor()) else {
            return true;
        };
        if !self.push_loose_edits(&source, cx) {
            return false;
        }
        let Some(mut loose) = self.tab_mut().loose.take() else {
            return true;
        };
        let result = write_loose(&mut loose, &mut self.save_failures, &self.log);
        self.tab_mut().loose = Some(loose);
        self.apply_loose_save(result, cx)
    }

    /// Save one tab's loose file, when it has unsaved changes. Returns whether it is clean.
    pub(super) fn save_loose_tab(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self
            .tabs
            .get(id)
            .filter(|tab| tab.loose.is_some())
            .map(|tab| tab.editor.clone())
        else {
            return true;
        };
        if !self.push_loose_edits(&editor, cx) {
            return false;
        }
        let Some(mut loose) = self.tabs.get_mut(id).and_then(|tab| tab.loose.take()) else {
            return true;
        };
        let result = write_loose(&mut loose, &mut self.save_failures, &self.log);
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.loose = Some(loose);
        }
        self.apply_loose_save(result, cx)
    }

    /// Save every dirty loose tab in both panes, for the window-close hook (D279).
    pub(super) fn save_all_loose(&mut self, cx: &mut Context<Self>) {
        let editors: Vec<Entity<EditorState>> = self
            .all_tabs()
            .filter(|tab| tab.loose.is_some())
            .map(|tab| tab.editor.clone())
            .collect();
        for editor in editors {
            self.push_loose_edits(&editor, cx);
        }
        let ids: Vec<TabId> = self
            .tabs
            .tabs()
            .iter()
            .filter(|tab| tab.payload.loose.is_some())
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            let _ = self.save_loose_tab(id, cx);
        }
        let other_ids: Vec<TabId> = match self.other.as_ref() {
            Some(other) => other
                .tabs
                .tabs()
                .iter()
                .filter(|tab| tab.payload.loose.is_some())
                .map(|tab| tab.id)
                .collect(),
            None => Vec::new(),
        };
        for id in other_ids {
            let Some(mut loose) = self
                .other
                .as_mut()
                .and_then(|other| other.tabs.get_mut(id))
                .and_then(|tab| tab.loose.take())
            else {
                continue;
            };
            let result = write_loose(&mut loose, &mut self.save_failures, &self.log);
            if let Some(tab) = self.other.as_mut().and_then(|other| other.tabs.get_mut(id)) {
                tab.loose = Some(loose);
            }
            let _ = self.apply_loose_save(result, cx);
        }
    }

    /// Report one loose save in the status bar and the log. Returns whether the file is clean.
    fn apply_loose_save(&mut self, result: LooseSave, cx: &mut Context<Self>) -> bool {
        match result {
            LooseSave::Clean => true,
            LooseSave::Saved(name) => {
                self.log.event("save", &format!("loose saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
                cx.notify();
                true
            }
            LooseSave::ChangedOnDisk(name) => {
                self.log.event(
                    "save",
                    &format!("loose save refused {name}: the file changed on disk"),
                );
                self.status = self.msgf("status.conflict", &[("name", &name)]);
                cx.notify();
                false
            }
            LooseSave::Failed(name, reason) => {
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                false
            }
        }
    }
}

/// Write a loose buffer with a temporary file and a rename, refusing when the file changed on disk
/// since it was read. `base` is the bytes of the last read or write.
fn write_loose(
    loose: &mut LooseState,
    failures: &mut std::collections::HashMap<String, String>,
    log: &AppLog,
) -> LooseSave {
    let name = loose
        .path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| loose.path.display().to_string());
    let key = loose.path.display().to_string();
    if !loose.buffer.is_dirty() {
        return LooseSave::Clean;
    }
    let bytes = loose.buffer.to_bytes();
    match std::fs::read(&loose.path) {
        Ok(disk) if disk != loose.base => {
            let reason = "the file changed on disk; nothing was written".to_string();
            failures.insert(key, reason);
            return LooseSave::ChangedOnDisk(name);
        }
        Ok(_) => {}
        Err(error) => {
            let reason = format!("cannot read the file before saving: {error}");
            log.event("error", &format!("saving {name}: {reason}"));
            failures.insert(key, reason.clone());
            return LooseSave::Failed(name, reason);
        }
    }
    match write_atomically(&loose.path, &bytes) {
        Ok(()) => {
            loose.buffer.mark_saved();
            loose.base = bytes;
            failures.remove(&key);
            LooseSave::Saved(name)
        }
        Err(error) => {
            let reason = error.to_string();
            log.event("error", &format!("saving {name}: {reason}"));
            failures.insert(key, reason.clone());
            LooseSave::Failed(name, reason)
        }
    }
}

/// Write `bytes` beside `path` and rename the temporary file over it, so a failed write never leaves
/// half a note. The temporary file is hidden and removed when anything fails.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "note.md".to_string());
    let temporary = parent.join(format!(".{name}.regolith-tmp"));
    let result = std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}
