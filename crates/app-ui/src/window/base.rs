//! The native `.base` pane: opening, evaluation, rendered/source modes, toolbar actions,
//! table/card/list/kanban surfaces, verified note-property edits and export.
//!
//! The pure model lives in `crate::basetab` and `regolith-markdown-base`; this module owns the
//! GPUI side and the session writes. A base file shares the session document path with notes,
//! so source editing, save, autosave, recovery and conflict handling are the same code.

use super::*;
use crate::basetab::{
    BaseExternalState, BaseMode, BaseTab, apply_property_bool_edit, apply_property_edit,
    base_embed_markdown, collision_free_base_name, collision_free_note_name, is_base_path,
    kanban_move_note, new_note_properties_for_view, note_text_with_properties, result_status,
};
use regolith_markdown_base::{
    BaseData, BaseSnapshot, CssColor, EditAction, EditScalar, EvalContext, FilterTarget, ImageFit,
    IndexBaseData, ListMarkers, MemoryData, RowHeight, Value, ViewSurface, ViewType,
};

fn eval_context(this_path: Option<&str>) -> EvalContext {
    let now_ms = (epoch_ms() as i64).max(0);
    let mut ctx = EvalContext::zoned(now_ms, jiff::tz::TimeZone::system());
    ctx.this_path = this_path.map(str::to_string);
    ctx.random_seed = 6840143426475650817;
    ctx
}

/// Apply the current disk state to one Base tab: adopt a clean change, keep local edits and mark
/// the conflict when dirty, or mark the file deleted. Returns true when the source was adopted.
fn apply_base_disk_state(state: &mut BaseTab, disk: &Option<Result<String, String>>) -> bool {
    match disk {
        None => {
            state.mark_external_deleted();
            false
        }
        Some(Ok(text)) => match state.external_state(Some(text.as_str())) {
            BaseExternalState::Same => false,
            BaseExternalState::Changed | BaseExternalState::Deleted => {
                state.apply_external_change(text)
            }
        },
        Some(Err(reason)) => {
            state.mark_save_failed(reason.clone());
            false
        }
    }
}

/// Bring one Base tab in line with a document the session just reloaded from disk. A clean
/// document adopts the text; a tab whose local edits were discarded by Reload is marked saved.
fn apply_base_reloaded_text(state: &mut BaseTab, text: &str) {
    if state.external_state(Some(text)) == BaseExternalState::Same {
        return;
    }
    if !state.apply_external_change(text) {
        state.mark_saved(text);
    }
}

impl RootView {
    /// The snapshot the base evaluator reads (taken once, outside any evaluation).
    fn base_snapshot(&self) -> Option<MemoryData> {
        self.with_session(|s| {
            let snap: BaseSnapshot = IndexBaseData::new(s.index()).snapshot();
            MemoryData::new(snap.version, snap.files)
        })
    }

    pub(super) fn base_eval_now(&mut self) {
        let Some(mut state) = self.base.take() else {
            return;
        };
        let data = self.base_snapshot().unwrap_or_default();
        let this = state.path.as_ref().map(|p| p.as_str().to_string());
        let ctx = eval_context(this.as_deref());
        let result = state.evaluate(&data, &ctx);
        let status = result_status(&result);
        let error = state.error.clone();
        let kind = state.surface_kind().unwrap_or("none").to_string();
        let view_name = state
            .selected_view_def()
            .map(|v| v.name)
            .unwrap_or_else(|| result.view_name.clone());
        if let Some(error) = error {
            self.log
                .event("base", &format!("evaluation error: {error}"));
            self.status = error;
        } else {
            self.status = status;
        }
        self.log.event(
            "base",
            &format!(
                "evaluated view {view_name} ({kind}): {} row(s)",
                result.visible_count
            ),
        );
        self.base = Some(state);
    }

    /// Current base tab for a payload (active base is on the window, others in the tab).
    pub(super) fn base_of<'a>(&'a self, tab: &'a NoteTab) -> Option<&'a BaseTab> {
        match self.tabs.active() {
            Some(active) if std::ptr::eq(&active.payload, tab) => self.base.as_ref(),
            _ => tab.base.as_ref(),
        }
    }

    /// The active base state, if any.
    pub(super) fn active_base(&self) -> Option<&BaseTab> {
        self.base.as_ref()
    }

    pub(super) fn active_base_mut(&mut self) -> Option<&mut BaseTab> {
        self.base.as_mut()
    }

    /// Open a `.base` file from the tree, a link, an attachment route or a command.
    pub(super) fn open_base(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_base_path(path.as_str()) {
            self.open_attachment(path, window, cx);
            return;
        }
        let active_id = self.tabs.active().map(|t| t.id);
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == TabView::Base
                    && (if Some(tab.id) == active_id {
                        self.base.as_ref()
                    } else {
                        tab.payload.base.as_ref()
                    })
                    .and_then(|state| state.path.as_ref())
                    .is_some_and(|p| p == path)
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            if Some(id) != active_id {
                self.switch_tab(id, window, cx);
            }
            self.log
                .event("base", &format!("focused existing base {}", path.as_str()));
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        let Some(window_id) = self.window_id else {
            self.log.event("base", "not opened: no vault is open");
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return;
        };
        let name = path.file_name().to_string();
        let opened = self.with_session(|s| {
            let doc = s.open_document(path)?;
            let view = s.attach_view(window_id, doc)?;
            let text = s.editor(doc).map(|e| e.text()).unwrap_or_default();
            let version = s.document(doc).map(|d| d.version).unwrap_or_default();
            Ok::<_, WorkspaceError>((doc, view, text, version))
        });
        let (doc, view, text, version) = match opened {
            Some(Ok(opened)) => opened,
            Some(Err(error)) => {
                let reason = self.failure_text(&error);
                self.log.event(
                    "error",
                    &format!("opening base {}: {error:?}", path.as_str()),
                );
                self.status = self.msgf(
                    "status.open_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                return;
            }
            None => {
                self.log.event("base", "not opened: no vault is open");
                self.status = self.msg("status.no_vault_open");
                cx.notify();
                return;
            }
        };
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        self.tabs.open(NoteTab {
            open: Some(OpenNote {
                path: path.clone(),
                doc,
                view,
                map: CrMap::default(),
                version,
            }),
            editor,
            scroll: ScrollHandle::new(),
            pdf: None,
            graph: None,
            history: None,
            trash: None,
            attachment: None,
            diagram: None,
            drawio: None,
            base: None,
            diagram_source_input: None,
            diagram_property_input: None,
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            trail: Default::default(),
            view: TabView::Base,
            collapsed: BTreeSet::new(),
        });
        self.base = Some(BaseTab::open(path.clone(), &text));
        self.base_search_input = None;
        self.base_cell_input = None;
        self.base_cell_edit = None;
        self.reload_view(view, cx);
        self.base_eval_now();
        self.refresh_outline(cx);
        self.collapsed.clear();
        self.log.event("base", &format!("opened {}", path.as_str()));
        if let Some(state) = self.base.as_ref() {
            self.status = self.msgf("base.opened", &[("name", &name)]);
            let kind = state.surface_kind().unwrap_or("none").to_string();
            self.log.event("base", &format!("surface {kind}"));
        }
        self.focus.focus(window, cx);
        if !self.restoring {
            self.save_layout_soon(cx);
        }
        cx.notify();
    }

    /// Closes the active Base tab (Bases → Close base). The command is reachable from the palette
    /// on any tab, so the handler checks the surface first, as the PDF, diagram and canvas Close
    /// rows do. The tab's Base state is stashed and dropped by the normal tab close path.
    pub(super) fn base_close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Base, "close base") {
            return;
        }
        self.close_active_tab(window, cx);
    }

    /// Edit-menu Copy/Paste on a base table: copy the selected row as TSV, or paste TSV cells
    /// into editable note properties starting at the selection.
    pub(super) fn base_edit_action(
        &mut self,
        action: super::fileops::EditAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            super::fileops::EditAction::Copy => {
                let text = self
                    .active_base()
                    .and_then(|state| state.copy_selected_row_tsv());
                match text {
                    Some(text) => {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        self.log
                            .event("base", "copied the selected row to the clipboard");
                        self.status = self.msg("base.copied");
                    }
                    None => {
                        self.log
                            .event("base", "copy refused: no table cell is selected");
                        self.status = self.msg("base.select_cell_first");
                    }
                }
                cx.notify();
            }
            super::fileops::EditAction::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let targets = self
                    .active_base()
                    .map(|state| state.paste_tsv_targets(&text))
                    .unwrap_or_default();
                if targets.is_empty() {
                    self.log
                        .event("base", "paste refused: no table cell is selected");
                    self.status = self.msg("base.select_cell_first");
                    cx.notify();
                    return;
                }
                let mut changed = 0usize;
                let mut skipped = 0usize;
                for target in targets {
                    if target.editable {
                        self.base_edit_note_property(
                            &target.path,
                            &target.property,
                            &target.value,
                            false,
                            cx,
                        );
                        changed += 1;
                    } else {
                        skipped += 1;
                    }
                }
                self.log.event(
                    "base",
                    &format!("pasted {changed} cell(s), skipped {skipped} read-only cell(s)"),
                );
                self.status = format!("Pasted {changed} cell(s) ({skipped} read-only skipped)");
                cx.notify();
            }
            _ => {}
        }
    }

    /// Save the active base through the shared session document path.
    pub(super) fn save_base(&mut self, cx: &mut Context<Self>) {
        self.log.event("base", "save requested");
        if self.base.is_none() {
            self.status = self.msg("base.none_open");
            cx.notify();
            return;
        }
        self.save(cx);
    }

    /// Keep the pure BaseTab source mirroring the session/editor (source edits and undo/redo).
    pub(super) fn sync_base_from_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Base {
            return;
        }
        let changed = self
            .base
            .as_mut()
            .is_some_and(|state| state.sync_source_from_editor(text));
        if changed {
            self.log.event("base", "source changed");
            self.base_eval_now();
            self.schedule_autosave(cx);
        }
    }

    /// Record a failed save on every Base tab bound to `path` (active or stashed, both panes).
    pub(super) fn mark_base_save_failed(&mut self, path: &VaultPath, reason: &str) {
        if let Some(state) = self.base.as_mut()
            && state.path.as_ref() == Some(path)
        {
            state.mark_save_failed(reason.to_string());
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.base.as_mut()
                && state.path.as_ref() == Some(path)
            {
                state.mark_save_failed(reason.to_string());
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.base.as_mut()
                    && state.path.as_ref() == Some(path)
                {
                    state.mark_save_failed(reason.to_string());
                }
            }
        }
    }

    /// Record a successful save on every Base tab bound to `path`.
    pub(super) fn mark_base_saved_at(&mut self, path: &VaultPath, written: &str) {
        if let Some(state) = self.base.as_mut()
            && state.path.as_ref() == Some(path)
        {
            state.mark_saved(written);
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.base.as_mut()
                && state.path.as_ref() == Some(path)
            {
                state.mark_saved(written);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.base.as_mut()
                    && state.path.as_ref() == Some(path)
                {
                    state.mark_saved(written);
                }
            }
        }
    }

    /// Refresh every Base tab bound to `path` after a watcher file-change or deletion event.
    pub(super) fn handle_base_file_changed(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let disk: Option<Result<String, String>> = match self.with_session(|s| s.read_file(path)) {
            None => return,
            Some(Ok(file)) => {
                Some(String::from_utf8(file.bytes).map_err(|error| format!("not UTF-8: {error}")))
            }
            Some(Err(WorkspaceError::Vault(VaultError::NotFound(_)))) => None,
            Some(Err(error)) => Some(Err(self.failure_text(&error))),
        };
        let mut matched = false;
        let mut active_adopted = false;
        let mut active_status: Option<String> = None;
        if let Some(state) = self.base.as_mut()
            && state.path.as_ref() == Some(path)
        {
            matched = true;
            active_adopted = apply_base_disk_state(state, &disk);
            active_status = Some(state.status.clone());
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.base.as_mut()
                && state.path.as_ref() == Some(path)
            {
                matched = true;
                let _ = apply_base_disk_state(state, &disk);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.base.as_mut()
                    && state.path.as_ref() == Some(path)
                {
                    matched = true;
                    let _ = apply_base_disk_state(state, &disk);
                }
            }
        }
        if !matched {
            return;
        }
        if active_adopted {
            self.base_eval_now();
        } else if let Some(status) = active_status {
            self.status = status;
        }
        self.log.event(
            "base",
            &format!("disk change handled for {}", path.as_str()),
        );
        cx.notify();
    }

    /// Bring every Base tab bound to a reloaded document path in line with the session text.
    pub(super) fn adopt_base_reloaded_document(
        &mut self,
        path: &VaultPath,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let mut matched = false;
        let mut active_changed = false;
        let mut active_status: Option<String> = None;
        if let Some(state) = self.base.as_mut()
            && state.path.as_ref() == Some(path)
        {
            matched = true;
            let before = state.source.clone();
            apply_base_reloaded_text(state, text);
            active_changed = state.source != before;
            active_status = Some(state.status.clone());
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.base.as_mut()
                && state.path.as_ref() == Some(path)
            {
                matched = true;
                apply_base_reloaded_text(state, text);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.base.as_mut()
                    && state.path.as_ref() == Some(path)
                {
                    matched = true;
                    apply_base_reloaded_text(state, text);
                }
            }
        }
        if !matched {
            return;
        }
        if active_changed {
            self.base_eval_now();
        } else if let Some(status) = active_status {
            self.status = status;
        }
        self.log
            .event("base", &format!("reloaded document for {}", path.as_str()));
        cx.notify();
    }

    /// Point every Base tab showing `from` (or a file inside a renamed folder) at `to`.
    pub(super) fn sync_base_tab_paths(&mut self, from: &VaultPath, to: &VaultPath) {
        fn mapped(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
            let next = if path == from {
                to.clone()
            } else {
                let rest = path
                    .as_str()
                    .strip_prefix(from.as_str())
                    .and_then(|r| r.strip_prefix('/'))?;
                VaultPath::new(&format!("{}/{rest}", to.as_str())).ok()?
            };
            (next != *path).then_some(next)
        }
        if let Some(state) = self.base.as_mut()
            && let Some(path) = state.path.as_ref()
            && let Some(next) = mapped(path, from, to)
        {
            state.sync_path(next);
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.base.as_mut()
                && let Some(path) = state.path.as_ref()
                && let Some(next) = mapped(path, from, to)
            {
                state.sync_path(next);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.base.as_mut()
                    && let Some(path) = state.path.as_ref()
                    && let Some(next) = mapped(path, from, to)
                {
                    state.sync_path(next);
                }
            }
        }
    }

    /// Replace the base document source through the session as one undoable transaction.
    fn base_replace_source(
        &mut self,
        source: &str,
        origin: regolith_markdown_editor_core::Origin,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((view, doc)) = self.open_ref().map(|o| (o.view, o.doc)) else {
            return false;
        };
        let old_len = self
            .with_session(|s| s.editor(doc).map(|e| e.text().len()))
            .flatten()
            .unwrap_or(0);
        let tx = regolith_markdown_editor_core::Transaction::single(
            0..old_len,
            source,
            Selection::caret(0),
            origin,
        );
        let ok = matches!(self.with_session(|s| s.apply(view, tx)), Some(Ok(_)));
        if ok {
            self.reload_view(view, cx);
            if self.tab().view == TabView::Base {
                self.sync_base_from_text(source, cx);
            }
            self.refresh_outline(cx);
        }
        ok
    }

    /// Apply one semantic base config edit as a minimal patch and mirror it into the document.
    pub(super) fn base_apply_edit(&mut self, action: EditAction, cx: &mut Context<Self>) -> bool {
        let Some(mut state) = self.base.take() else {
            return false;
        };
        let outcome = state.apply_edit(&action);
        match outcome {
            Ok(changed) => {
                if !changed {
                    self.base = Some(state);
                    cx.notify();
                    return false;
                }
                let source = state.source.clone();
                let label = state.status.clone();
                self.base = Some(state);
                if !self.base_replace_source(
                    &source,
                    regolith_markdown_editor_core::Origin::Command,
                    cx,
                ) {
                    self.log
                        .event("base", "config edit could not be applied to the document");
                    self.status = self.msg("base.edit_failed");
                    cx.notify();
                    return false;
                }
                self.base_eval_now();
                self.log.event("base", &format!("config edit: {label}"));
                self.status = label;
                self.schedule_autosave(cx);
                cx.notify();
                true
            }
            Err(error) => {
                state.status = format!("Edit refused: {error}");
                self.base = Some(state);
                self.log
                    .event("base", &format!("config edit refused: {error}"));
                self.status = error;
                cx.notify();
                false
            }
        }
    }

    pub(super) fn base_toggle_mode(&mut self, cx: &mut Context<Self>) {
        // Source typing edits the shared session document; mirror its latest text before the
        // mode changes so the rendered view always follows what the editor holds.
        let current = self
            .with_session(|s| {
                self.open_ref()
                    .and_then(|o| s.editor(o.doc).map(|e| e.text()))
            })
            .flatten();
        if let (Some(text), Some(state)) = (current, self.base.as_mut()) {
            state.sync_source_from_editor(&text);
        }
        let Some(state) = self.base.as_mut() else {
            return;
        };
        let mode = state.mode.toggled();
        state.set_mode(mode);
        let label = match mode {
            BaseMode::Rendered => "rendered",
            BaseMode::Source => "source",
        };
        self.log.event("base", &format!("mode {label}"));
        self.status = self.msg(if mode == BaseMode::Source {
            "base.mode_source"
        } else {
            "base.mode_rendered"
        });
        if mode == BaseMode::Rendered {
            self.base_eval_now();
        }
        cx.notify();
    }

    pub(super) fn base_select_view(&mut self, index: usize, cx: &mut Context<Self>) {
        let switched = self
            .base
            .as_mut()
            .is_some_and(|state| state.select_view(index));
        if switched {
            self.base_eval_now();
            self.log.event("base", &format!("switched view {index}"));
            cx.notify();
        }
    }

    pub(super) fn base_toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.base_search_input.is_some() {
            self.base_search_input = None;
            if let Some(state) = self.base.as_mut() {
                state.set_search("");
            }
            self.base_eval_now();
            self.log.event("base", "search closed");
            cx.notify();
            return;
        }
        let placeholder = self.msg("base.search_placeholder");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        input.update(cx, |b, cx| b.set_text("", cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Changed | TextBoxEvent::Submit => {
                    let text = this
                        .base_search_input
                        .as_ref()
                        .map(|b| b.read(cx).text(cx))
                        .unwrap_or_default();
                    if let Some(state) = this.base.as_mut() {
                        state.set_search(text.clone());
                    }
                    this.base_eval_now();
                    this.log.event("base", &format!("search {text}"));
                    cx.notify();
                }
                TextBoxEvent::Cancel => {
                    this.base_search_input = None;
                    if let Some(state) = this.base.as_mut() {
                        state.set_search("");
                    }
                    this.base_eval_now();
                    this.base_refocus_root = true;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        input.update(cx, |b, cx| b.focus(window, cx));
        self.base_search_input = Some(input);
        self.log.event("base", "search opened");
        cx.notify();
    }

    pub(super) fn base_add_view(&mut self, kind: &str, cx: &mut Context<Self>) {
        let count = self
            .base
            .as_ref()
            .map(|state| state.view_summaries().len() + 1)
            .unwrap_or(1);
        let name = format!("View {count}");
        let applied = self.base_apply_edit(
            EditAction::AddView {
                view_type: kind.to_string(),
                name,
                order: Some(vec!["file.name".to_string()]),
                at: None,
            },
            cx,
        );
        if applied {
            if let Some(state) = self.base.as_mut() {
                let last = state.view_summaries().len().saturating_sub(1);
                state.select_view(last);
            }
            self.base_eval_now();
            cx.notify();
        }
    }

    pub(super) fn base_cycle_view_type(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let current = state
            .selected_view_def()
            .map(|v| v.view_type)
            .unwrap_or(ViewType::Table);
        let next = match current {
            ViewType::Table => ViewType::Cards,
            ViewType::Cards => ViewType::List,
            ViewType::List => ViewType::Kanban,
            _ => ViewType::Table,
        };
        let kind = next.as_str().to_string();
        self.base_apply_edit(
            EditAction::SetViewType {
                view,
                view_type: kind,
            },
            cx,
        );
    }

    pub(super) fn base_toggle_filter(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let set = state.doc().filters.is_some();
        let action = EditAction::SetFilter {
            target: FilterTarget::Global,
            filter: if set {
                None
            } else {
                Some("file.name != \"\"".to_string())
            },
        };
        self.base_apply_edit(action, cx);
    }

    pub(super) fn base_toggle_sort(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let has = state
            .selected_view_def()
            .is_some_and(|v| !v.sort.is_empty());
        let sorts = if has {
            Vec::new()
        } else {
            vec![regolith_markdown_base::SortInput::new(
                "file.name",
                regolith_markdown_base::Direction::Asc,
            )]
        };
        self.base_apply_edit(EditAction::SetViewSort { view, sort: sorts }, cx);
    }

    pub(super) fn base_toggle_group(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let has = state.selected_view_def().and_then(|v| v.group_by).is_some();
        let group_by = if has {
            None
        } else {
            Some((
                "file.folder".to_string(),
                regolith_markdown_base::Direction::Asc,
            ))
        };
        self.base_apply_edit(EditAction::SetViewGroupBy { view, group_by }, cx);
    }

    pub(super) fn base_toggle_summary(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let Some(def) = state.selected_view_def() else {
            return;
        };
        let property = def
            .order
            .first()
            .cloned()
            .unwrap_or_else(|| "file.name".to_string());
        let has = def.summaries.iter().any(|s| s.property == property);
        let summary = if has { None } else { Some("Filled") };
        let value = summary.map(str::to_string);
        self.base_apply_edit(
            EditAction::SetViewSummary {
                view,
                property,
                summary: value,
            },
            cx,
        );
    }

    pub(super) fn base_toggle_row_height(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let next = match state.selected_view_def().and_then(|v| v.layout.row_height) {
            None | Some(RowHeight::Short) => RowHeight::Medium,
            Some(RowHeight::Medium) => RowHeight::Tall,
            Some(RowHeight::Tall) => RowHeight::Extra,
            Some(RowHeight::Extra) => RowHeight::Short,
        };
        self.base_apply_edit(
            EditAction::SetViewOption {
                view,
                key: "rowHeight".to_string(),
                value: Some(EditScalar::String(next.as_str().to_string())),
            },
            cx,
        );
    }

    pub(super) fn base_toggle_markers(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let next = match state.selected_view_def().and_then(|v| v.layout.markers) {
            None | Some(ListMarkers::Bullets) => ListMarkers::Numbers,
            Some(ListMarkers::Numbers) => ListMarkers::None,
            Some(ListMarkers::None) => ListMarkers::Bullets,
        };
        self.base_apply_edit(
            EditAction::SetViewOption {
                view,
                key: "markers".to_string(),
                value: Some(EditScalar::String(next.as_str().to_string())),
            },
            cx,
        );
    }

    pub(super) fn base_toggle_image_fit(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let view = state.selected_view;
        let current = state.selected_view_def().and_then(|v| v.layout.image_fit);
        let next = if current == Some(ImageFit::Contain) {
            "cover"
        } else {
            "contain"
        };
        self.base_apply_edit(
            EditAction::SetViewOption {
                view,
                key: "imageFit".to_string(),
                value: Some(EditScalar::String(next.to_string())),
            },
            cx,
        );
    }

    pub(super) fn base_copy_table(&mut self, cx: &mut Context<Self>) {
        let text = self
            .base
            .as_ref()
            .and_then(|state| state.copy_table_tsv().or_else(|| state.export_tsv()));
        match text {
            Some(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.log.event("base", "copied table to clipboard");
                self.status = self.msg("base.copied");
            }
            None => {
                self.log.event("base", "copy refused: no evaluated view");
                self.status = self.msg("base.no_view");
            }
        }
        cx.notify();
    }

    pub(super) fn base_export_csv(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let Some(csv) = state.export_csv() else {
            self.log.event("base", "export refused: no evaluated view");
            self.status = self.msg("base.no_view");
            cx.notify();
            return;
        };
        let stem = state
            .path
            .as_ref()
            .map(|p| p.stem().to_string())
            .unwrap_or_else(|| "base".to_string());
        let dir = state
            .path
            .as_ref()
            .map(|p| {
                let joined = self.vault_root.join(p.as_str());
                joined
                    .parent()
                    .map(|d| d.to_path_buf())
                    .unwrap_or_else(|| self.vault_root.clone())
            })
            .unwrap_or_else(|| self.vault_root.clone());
        match crate::durable::write_beside(&dir, &stem, "csv", csv.as_bytes()) {
            Ok(path) => {
                self.log
                    .event("base", &format!("exported {}", path.display()));
                self.status = self.msgf("base.exported", &[("path", &path.display().to_string())]);
            }
            Err(error) => {
                self.log.event("base", &format!("export failed: {error}"));
                self.status = format!("Export failed: {error}");
            }
        }
        cx.notify();
    }

    /// Create a collision-free `.base` file through the session and return its vault path.
    pub(super) fn create_base_file(
        &mut self,
        folder: &str,
        cx: &mut Context<Self>,
    ) -> Option<VaultPath> {
        if self.window_id.is_none() {
            self.log.event("base", "not created: no vault is open");
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return None;
        }
        let mut taken: HashSet<String> = self
            .files
            .iter()
            .map(|p| p.as_str().to_lowercase())
            .collect();
        let text = regolith_markdown_base::new_base_template("View");
        for _ in 0..100 {
            let name = collision_free_base_name(folder, |candidate| {
                taken.contains(&candidate.to_lowercase())
                    || self.vault_root.join(candidate).exists()
            });
            let Ok(path) = VaultPath::new(&name) else {
                continue;
            };
            let outcome = self.window_id.and_then(|window_id| {
                self.with_session(|s| {
                    let opened = s.new_note(window_id, &path, &text)?;
                    let _ = s.close_view(opened.view, Some(UnsavedChoice::Discard));
                    Ok::<(), WorkspaceError>(())
                })
            });
            match outcome {
                Some(Ok(())) => {
                    self.log
                        .event("base", &format!("created {}", path.as_str()));
                    self.refresh_files();
                    return Some(path);
                }
                Some(Err(WorkspaceError::Vault(VaultError::AlreadyExists(_)))) => {
                    taken.insert(name.to_lowercase());
                }
                Some(Err(error)) => {
                    let reason = self.failure_text(&error);
                    self.log
                        .event("error", &format!("creating base {name}: {reason}"));
                    self.status = self.msgf(
                        "status.create_failed",
                        &[("name", &name), ("reason", &reason)],
                    );
                    cx.notify();
                    return None;
                }
                None => {
                    self.status = self.msg("status.no_vault_open");
                    cx.notify();
                    return None;
                }
            }
        }
        self.status = self.msg("status.no_free_name");
        cx.notify();
        None
    }

    /// File -> New base (and folder menu): create a base beside the active note and open it.
    pub(super) fn base_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.new_note_folder();
        let Some(path) = self.create_base_file(&folder, cx) else {
            return;
        };
        self.open_base(&path, window, cx);
        self.log
            .event("base", &format!("create command opened {}", path.as_str()));
    }

    /// File -> Insert new base: create a base beside the active note and embed it at the caret,
    /// leaving the note open (one undoable edit).
    pub(super) fn base_insert(&mut self, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Note || self.open_ref().is_none() {
            self.log.event("base", "insert refused: no note is open");
            self.status = self.msg("base.insert_needs_note");
            cx.notify();
            return;
        }
        if self.editor().read(cx).is_read_only() {
            self.log
                .event("base", "insert refused: the note is read-only");
            self.status = self.msg("base.insert_needs_note");
            cx.notify();
            return;
        }
        let folder = self.new_note_folder();
        let Some(path) = self.create_base_file(&folder, cx) else {
            return;
        };
        let embed = base_embed_markdown(path.as_str());
        self.insert_editor_text(&embed, cx);
        self.log
            .event("base", &format!("inserted {} at the caret", path.as_str()));
        self.status = self.msgf("base.inserted", &[("name", path.file_name())]);
        cx.notify();
    }

    /// Create a note from the current view, inferring the grouped note property (or folder for
    /// a `file.folder` grouping), as one new file through the session.
    pub(super) fn base_new_note(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let info = self.base.as_ref().map(|state| {
            (
                state.path.clone(),
                state.selected_view_def(),
                state.selected_column_value(),
            )
        });
        let Some((path, view, selected_column)) = info else {
            return;
        };
        let Some(path) = path else {
            self.log
                .event("base", "new note refused: the base has no file");
            self.status = self.msg("base.no_file");
            cx.notify();
            return;
        };
        let group = view
            .as_ref()
            .and_then(|v| v.group_by.as_ref())
            .map(|g| g.property.clone())
            .unwrap_or_else(|| "file.folder".to_string());
        let base_folder = path
            .as_str()
            .rsplit_once('/')
            .map(|(f, _)| f.to_string())
            .unwrap_or_default();
        let chosen_column = selected_column
            .as_deref()
            .filter(|col| !col.trim().is_empty() && !col.eq_ignore_ascii_case("none"));
        let folder = if group == "file.folder" {
            chosen_column
                .map(|col| col.trim().trim_matches('/').to_string())
                .unwrap_or(base_folder)
        } else {
            base_folder
        };
        let taken: HashSet<String> = self
            .files
            .iter()
            .map(|p| p.as_str().to_lowercase())
            .collect();
        let full = collision_free_note_name(&folder, |candidate| {
            taken.contains(&candidate.to_lowercase()) || self.vault_root.join(candidate).exists()
        });
        let mut props: Vec<(String, String)> = Vec::new();
        if let Some(view) = view.as_ref() {
            let explicit: Vec<(&str, &str)> = match (view.group_by.as_ref(), chosen_column) {
                (Some(group), Some(column)) => vec![(group.property.as_str(), column)],
                _ => Vec::new(),
            };
            for (key, value) in new_note_properties_for_view(view, &explicit) {
                if key == "file.folder" || key == "folder" {
                    continue;
                }
                props.push((key, value));
            }
        }
        let refs: Vec<(&str, &str)> = props
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let text = note_text_with_properties(&refs, "# New note\n\n");
        let Ok(vp) = VaultPath::new(&full) else {
            self.status = self.msg("rename.invalid");
            cx.notify();
            return;
        };
        let Some(window_id) = self.window_id else {
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return;
        };
        let outcome = self.with_session(|s| {
            let opened = s.new_note(window_id, &vp, &text)?;
            let _ = s.close_view(opened.view, Some(UnsavedChoice::Discard));
            Ok::<(), WorkspaceError>(())
        });
        match outcome {
            Some(Ok(())) => {
                self.log.event("base", &format!("created note {full}"));
                self.status = format!("Created {full}");
                self.refresh_files();
                self.base_eval_now();
                self.open_note(&vp, cx);
            }
            Some(Err(error)) => {
                let reason = self.failure_text(&error);
                self.log
                    .event("error", &format!("creating base note {full}: {reason}"));
                self.status = self.msgf(
                    "status.create_failed",
                    &[("name", &full), ("reason", &reason)],
                );
            }
            None => {
                self.status = self.msg("status.no_vault_open");
            }
        }
        cx.notify();
    }

    pub(super) fn base_begin_cell_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let Some((row, col)) = state.selected_cell else {
            self.log
                .event("base", "cell edit refused: no cell selected");
            self.status = self.msg("base.select_cell_first");
            cx.notify();
            return;
        };
        if !state.cell_is_editable(row, col) {
            self.log
                .event("base", "cell edit refused: read-only column");
            self.status = self.msg("base.read_only_cell");
            cx.notify();
            return;
        }
        let current = state.selected_cell_text().unwrap_or_default();
        let placeholder = self.msg("base.cell_placeholder");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        input.update(cx, |b, cx| b.set_text(&current, cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => {
                    let value = this
                        .base_cell_input
                        .as_ref()
                        .map(|b| b.read(cx).text(cx))
                        .unwrap_or_default();
                    this.base_commit_cell_edit(&value, cx);
                }
                TextBoxEvent::Cancel => {
                    this.base_cell_input = None;
                    this.base_cell_edit = None;
                    this.base_refocus_root = true;
                    this.log.event("base", "cell edit cancelled");
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        input.update(cx, |b, cx| b.focus(window, cx));
        self.base_cell_input = Some(input);
        self.base_cell_edit = Some((row, col));
        self.log
            .event("base", &format!("cell edit started at {row},{col}"));
        cx.notify();
    }

    pub(super) fn base_commit_cell_edit(&mut self, value: &str, cx: &mut Context<Self>) {
        let Some((row, col)) = self.base_cell_edit.take() else {
            return;
        };
        self.base_cell_input = None;
        let Some(state) = self.base.as_ref() else {
            return;
        };
        let Some(property) = state.selected_property() else {
            return;
        };
        let Some(note_path) = state.surface.as_ref().and_then(|surface| match surface {
            ViewSurface::Table(table) => table.rows.get(row).map(|r| r.path.clone()),
            _ => None,
        }) else {
            return;
        };
        let _ = col;
        self.base_edit_note_property(&note_path, &property, value, false, cx);
        self.base_refocus_root = true;
    }

    fn note_text_for_edit(&self, vp: &VaultPath) -> Option<String> {
        self.with_session(|s| {
            if let Some(info) = s.documents().into_iter().find(|d| &d.path == vp) {
                return s.editor(info.id).map(|e| e.text());
            }
            s.read_file(vp)
                .ok()
                .map(|f| String::from_utf8_lossy(&f.bytes).to_string())
        })
        .flatten()
    }

    /// Apply a verified frontmatter edit to a note (which may be closed) and save it. The journal
    /// only records the edit after the session saved it, so a conflict never leaves a phantom
    /// undo entry.
    pub(super) fn base_edit_note_property(
        &mut self,
        note_path: &str,
        property: &str,
        value: &str,
        checkbox: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(vp) = VaultPath::new(note_path) else {
            return;
        };
        let Some(current) = self.note_text_for_edit(&vp) else {
            self.log
                .event("base", &format!("cannot read note {note_path}"));
            self.status = format!("Could not read {note_path}");
            cx.notify();
            return;
        };
        let result = if checkbox {
            apply_property_bool_edit(&current, note_path, property, value)
        } else {
            apply_property_edit(&current, note_path, property, value)
        };
        let (next, edit) = match result {
            Ok(pair) => pair,
            Err(error) => {
                self.log
                    .event("base", &format!("property edit refused: {error}"));
                self.status = error;
                cx.notify();
                return;
            }
        };
        let outcome =
            self.with_session(|s| -> Option<(bool, Result<SaveResult, WorkspaceError>)> {
                let window_id = self.window_id?;
                let doc = s.open_document(&vp).ok()?;
                let view = s.attach_view(window_id, doc).ok()?;
                let len = s.editor(doc)?.text().len();
                let tx = regolith_markdown_editor_core::Transaction::single(
                    0..len,
                    next.as_str(),
                    Selection::caret(0),
                    regolith_markdown_editor_core::Origin::Command,
                );
                let applied = s.apply(view, tx);
                let saved = if applied.is_ok() {
                    s.save(doc)
                } else {
                    Ok(SaveResult::Unchanged)
                };
                let _ = s.close_view(view, Some(UnsavedChoice::Discard));
                Some((applied.is_ok(), saved))
            });
        match outcome.flatten() {
            Some((
                true,
                Ok(SaveResult::Saved | SaveResult::Unchanged | SaveResult::SavedAfterMerge),
            )) => {
                let edited_label = self.msg("base.cell_edited");
                if let Some(state) = self.active_base_mut() {
                    state.journal.record(edit);
                    state.status = edited_label.clone();
                }
                self.log
                    .event("base", &format!("edited {property} on {note_path}"));
                self.status = edited_label;
                self.refresh_files();
                self.base_eval_now();
                self.schedule_autosave(cx);
            }
            other => {
                let reason = match other {
                    Some((true, Ok(SaveResult::Conflict))) => {
                        "the note changed on disk".to_string()
                    }
                    Some((_, Err(error))) => self.failure_text(&error),
                    _ => "the note could not be saved".to_string(),
                };
                if let Some(state) = self.active_base_mut() {
                    state.status = format!("Edit refused: {reason}");
                }
                self.log
                    .event("base", &format!("property edit failed: {reason}"));
                self.status = reason;
            }
        }
        cx.notify();
    }

    pub(super) fn base_toggle_selected_checkbox(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.active_base() else {
            return;
        };
        let Some((row, col)) = state.selected_cell else {
            self.log
                .event("base", "checkbox toggle refused: no cell selected");
            self.status = self.msg("base.select_cell_first");
            cx.notify();
            return;
        };
        if !state.cell_is_editable(row, col) {
            self.log
                .event("base", "checkbox toggle refused: read-only cell");
            self.status = self.msg("base.read_only_cell");
            cx.notify();
            return;
        }
        let Some(cell) = state.cell_at(row, col) else {
            return;
        };
        let checked = match &cell.value {
            Value::Bool(value) => *value,
            _ => {
                self.log
                    .event("base", "checkbox toggle refused: not a boolean property");
                self.status = "Only boolean note properties have a checkbox".to_string();
                cx.notify();
                return;
            }
        };
        let Some(prop) = state.selected_property() else {
            return;
        };
        let Some(note_path) = state.selected_row_path() else {
            return;
        };
        self.base_edit_note_property(
            &note_path,
            &prop,
            if checked { "false" } else { "true" },
            true,
            cx,
        );
    }

    pub(super) fn base_undo_redo_property(&mut self, redo: bool, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.base.as_ref().and_then(|state| {
            if redo {
                state.journal.redo_target()
            } else {
                state.journal.last().cloned()
            }
        }) else {
            return false;
        };
        let Ok(vp) = VaultPath::new(&edit.path) else {
            return false;
        };
        let Some(current) = self.note_text_for_edit(&vp) else {
            self.log.event(
                "base",
                &format!("cannot read note {} for undo/redo", edit.path),
            );
            self.status = format!("Could not read {}", edit.path);
            cx.notify();
            return false;
        };
        let next = {
            let Some(state) = self.active_base_mut() else {
                return false;
            };
            if redo {
                state.redo_note_property(&current)
            } else {
                state.undo_note_property(&current)
            }
        };
        match next {
            Ok(next) => {
                let replaced = self.replace_note_source(&vp, &current, &next);
                if replaced {
                    self.log.event(
                        "base",
                        if redo {
                            "property redo applied"
                        } else {
                            "property undo applied"
                        },
                    );
                    self.status = self.msg(if redo {
                        "base.redo_property"
                    } else {
                        "base.undo_property"
                    });
                    self.refresh_files();
                    self.base_eval_now();
                    self.schedule_autosave(cx);
                    cx.notify();
                    true
                } else {
                    // The note changed between reading and saving: restore the journal entry so
                    // undo/redo can be tried again after the conflict is resolved.
                    if let Some(state) = self.active_base_mut() {
                        let _ = if redo {
                            state.undo_note_property(&next)
                        } else {
                            state.redo_note_property(&next)
                        };
                        state.status =
                            "Edit refused: the note changed or could not be saved".to_string();
                    }
                    self.log.event(
                        "base",
                        "property undo/redo refused: the note changed or could not be saved",
                    );
                    self.status = "The note changed or could not be saved".to_string();
                    cx.notify();
                    false
                }
            }
            Err(error) => {
                self.log
                    .event("base", &format!("property undo refused: {error}"));
                if let Some(state) = self.active_base_mut() {
                    state.status = format!("Edit refused: {error}");
                }
                self.status = error;
                cx.notify();
                false
            }
        }
    }

    fn replace_note_source(&mut self, vp: &VaultPath, old: &str, next: &str) -> bool {
        let outcome = self.with_session(|s| -> Option<bool> {
            let window_id = self.window_id?;
            let doc = s.open_document(vp).ok()?;
            let current = s.editor(doc)?.text();
            if current != old {
                return Some(false);
            }
            let view = s.attach_view(window_id, doc).ok()?;
            let len = current.len();
            let tx = regolith_markdown_editor_core::Transaction::single(
                0..len,
                next,
                Selection::caret(0),
                regolith_markdown_editor_core::Origin::Command,
            );
            let applied = s.apply(view, tx).is_ok();
            let saved = if applied {
                matches!(
                    s.save(doc),
                    Ok(SaveResult::Saved | SaveResult::Unchanged | SaveResult::SavedAfterMerge)
                )
            } else {
                false
            };
            let _ = s.close_view(view, Some(UnsavedChoice::Discard));
            Some(applied && saved)
        });
        outcome.flatten().unwrap_or(false)
    }

    /// Move a selected kanban card to a target column (or folder), updating the grouped note
    /// property or renaming the file for `file.folder`. Disabled groupings refuse without touching
    /// the note; a failed save reverts the journal and leaves the card where it was.
    pub(super) fn base_kanban_move_to(
        &mut self,
        target: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let info = self.base.as_ref().and_then(|state| {
            let card_path = state.selected_card_path.clone()?;
            let ViewSurface::Kanban(kanban) = state.surface.as_ref()? else {
                return None;
            };
            let group = kanban.group_by.clone()?;
            let target_column = match target {
                Some(t) => t.to_string(),
                None => {
                    let current = state.selected_card_column.clone().unwrap_or_default();
                    let labels: Vec<String> = kanban
                        .columns
                        .iter()
                        .map(|c| {
                            if c.label.is_empty() {
                                "None".to_string()
                            } else {
                                c.label.clone()
                            }
                        })
                        .collect();
                    if labels.is_empty() {
                        return Some((card_path, group, None));
                    }
                    let idx = labels
                        .iter()
                        .position(|label| label == &current)
                        .unwrap_or(0);
                    let next = (idx + 1) % labels.len();
                    labels.get(next).cloned().unwrap_or_default()
                }
            };
            Some((card_path, group, Some(target_column)))
        });
        let Some((card_path, group, target_column)) = info else {
            self.log
                .event("base", "kanban move refused: no card is selected");
            self.status = self.msg("base.select_cell_first");
            cx.notify();
            return false;
        };
        let Some(target_column) = target_column else {
            self.log.event("base", "kanban move refused: no columns");
            cx.notify();
            return false;
        };
        let (kind, blocked) = regolith_markdown_base::kanban_move_for(&group);
        if matches!(&kind, regolith_markdown_base::KanbanMove::Disabled) {
            let reason =
                blocked.unwrap_or_else(|| "cards cannot be moved for this grouping".to_string());
            self.log
                .event("base", &format!("kanban move refused: {reason}"));
            if let Some(state) = self.active_base_mut() {
                state.status = format!("Move refused: {reason}");
            }
            self.status = reason;
            cx.notify();
            return false;
        }
        let Ok(vp) = VaultPath::new(&card_path) else {
            return false;
        };
        let Some(source) = self.note_text_for_edit(&vp) else {
            self.log.event(
                "base",
                &format!("kanban move refused: cannot read {card_path}"),
            );
            self.status = format!("Could not read {card_path}");
            cx.notify();
            return false;
        };
        match kind {
            regolith_markdown_base::KanbanMove::Folder => {
                let next_path = match kanban_move_note(&group, &target_column, &card_path, &source)
                {
                    Ok(path) => path,
                    Err(error) => {
                        self.log
                            .event("base", &format!("kanban move refused: {error}"));
                        self.status = error;
                        cx.notify();
                        return false;
                    }
                };
                if next_path == card_path {
                    self.log
                        .event("base", &format!("kanban folder unchanged for {card_path}"));
                    cx.notify();
                    return false;
                }
                let Ok(to) = VaultPath::new(&next_path) else {
                    return false;
                };
                let plan = match self.with_session(|s| s.plan_rename(&vp, &to)) {
                    Some(Ok(plan)) => plan,
                    _ => return false,
                };
                let renamed = self
                    .with_session(|s| s.rename(&plan.from, &plan.to))
                    .is_some_and(|result| result.is_ok());
                if renamed {
                    self.log
                        .event("base", &format!("moved {card_path} to {next_path}"));
                    let moved_label = self.msg("base.card_moved");
                    self.status = moved_label.clone();
                    if let Some(state) = self.active_base_mut() {
                        if state.selected_card_path.as_deref() == Some(card_path.as_str()) {
                            state.selected_card_path = Some(next_path.clone());
                        }
                        state.status = moved_label;
                    }
                    self.refresh_files();
                    self.base_eval_now();
                    self.schedule_autosave(cx);
                    cx.notify();
                    return true;
                }
                self.log.event(
                    "base",
                    &format!("kanban folder move failed for {card_path}"),
                );
                self.status = format!("Could not move {card_path} to {next_path}");
                cx.notify();
                false
            }
            regolith_markdown_base::KanbanMove::NoteProperty(_) => {
                let changed = {
                    let Some(state) = self.active_base_mut() else {
                        return false;
                    };
                    state.move_kanban_card(&group, &target_column, &card_path, &source)
                };
                match changed {
                    Ok(next) if next != source => {
                        if self.replace_note_source(&vp, &source, &next) {
                            self.log
                                .event("base", &format!("moved {card_path} to {target_column}"));
                            let moved_label = self.msg("base.card_moved");
                            self.status = moved_label.clone();
                            if let Some(state) = self.active_base_mut() {
                                state.status = moved_label;
                            }
                            self.refresh_files();
                            self.base_eval_now();
                            self.schedule_autosave(cx);
                            cx.notify();
                            true
                        } else {
                            if let Some(state) = self.active_base_mut() {
                                state.journal.discard_last();
                                state.status =
                                    "Edit refused: the note could not be saved".to_string();
                            }
                            self.log
                                .event("base", &format!("kanban move failed for {card_path}"));
                            self.status =
                                "The note could not be saved; the card was not moved".to_string();
                            cx.notify();
                            false
                        }
                    }
                    Ok(_) => {
                        self.log
                            .event("base", &format!("kanban move unchanged for {card_path}"));
                        cx.notify();
                        false
                    }
                    Err(error) => {
                        self.log
                            .event("base", &format!("kanban move refused: {error}"));
                        if let Some(state) = self.active_base_mut() {
                            state.status = format!("Move refused: {error}");
                        }
                        self.status = error;
                        cx.notify();
                        false
                    }
                }
            }
            regolith_markdown_base::KanbanMove::Disabled => false,
        }
    }

    pub(super) fn base_undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Base {
            return;
        }
        if self.base_undo_redo_property(redo, cx) {
            return;
        }
        let editor = self.editor();
        self.host_undo_redo(&editor, redo, cx);
        // Host undo changed the session document; mirror its text into the base state.
        let text = self
            .with_session(|s| {
                self.open_ref()
                    .and_then(|o| s.editor(o.doc).map(|e| e.text()))
            })
            .flatten();
        if let Some(text) = text {
            self.sync_base_from_text(&text, cx);
        }
    }

    // ---- the pane ----------------------------------------------------------

    /// Per-mode groups of the shared wrapped formatting bar for a Base tab (rendered and source
    /// modes alike): the base's own controls, moved from the old per-pane toolbar. Undo/redo are
    /// the universal controls routed to `base_undo_redo`; the view tabs stay in the pane strip
    /// below the bar. The wrapped flow may split these items across the two rows with the label
    /// repeated on the continuation.
    pub(super) fn base_toolbar_groups(&self, cx: &mut Context<Self>) -> Vec<ModeToolbarGroup> {
        let Some(state) = self.base.as_ref() else {
            return Vec::new();
        };
        let source = state.mode == BaseMode::Source;
        let mode_tip = self.msg(if source {
            "base.mode_source"
        } else {
            "base.mode_rendered"
        });
        let item = |this: &Self,
                    id: &'static str,
                    label_key: &'static str,
                    variant: Variant,
                    state: ButtonState,
                    action: OnClick,
                    cx: &mut Context<Self>| {
            this.fill_button(
                id,
                Content::Label(this.msg(label_key)),
                variant,
                Size::Sm,
                state,
                action,
                cx,
            )
        };
        let items = vec![
            item(
                self,
                "base-save",
                "base.save",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.save_base(c)),
                cx,
            ),
            item(
                self,
                "base-mode",
                "base.toggle_source",
                Variant::Toggle,
                ButtonState::on(source)
                    .tip(format!("{} ({mode_tip})", self.msg("base.toggle_source"))),
                act(|t, _, c| t.base_toggle_mode(c)),
                cx,
            ),
            item(
                self,
                "base-search",
                "base.search",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, w, c| t.base_toggle_search(w, c)),
                cx,
            ),
            item(
                self,
                "base-filter",
                "base.filter",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_filter(c)),
                cx,
            ),
            item(
                self,
                "base-sort",
                "base.sort",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_sort(c)),
                cx,
            ),
            item(
                self,
                "base-group",
                "base.group",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_group(c)),
                cx,
            ),
            item(
                self,
                "base-summary",
                "base.summary",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_summary(c)),
                cx,
            ),
            item(
                self,
                "base-view-type",
                "base.view_type",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_cycle_view_type(c)),
                cx,
            ),
            item(
                self,
                "base-add-view",
                "base.add_view",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_add_view("table", c)),
                cx,
            ),
            item(
                self,
                "base-row-height",
                "base.row_height",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_row_height(c)),
                cx,
            ),
            item(
                self,
                "base-markers",
                "base.markers",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_markers(c)),
                cx,
            ),
            item(
                self,
                "base-image-fit",
                "base.image_fit",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_image_fit(c)),
                cx,
            ),
            item(
                self,
                "base-copy",
                "base.copy",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_copy_table(c)),
                cx,
            ),
            item(
                self,
                "base-export",
                "base.export_csv",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_export_csv(c)),
                cx,
            ),
            item(
                self,
                "base-new-note",
                "base.new_note",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, w, c| t.base_new_note(w, c)),
                cx,
            ),
            item(
                self,
                "base-edit-cell",
                "base.edit_cell",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, w, c| t.base_begin_cell_edit(w, c)),
                cx,
            ),
            item(
                self,
                "base-toggle-checkbox",
                "base.toggle_checkbox",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| t.base_toggle_selected_checkbox(c)),
                cx,
            ),
            item(
                self,
                "base-kanban-next",
                "base.move_card",
                Variant::Secondary,
                ButtonState::default(),
                act(|t, _, c| {
                    t.base_kanban_move_to(None, c);
                }),
                cx,
            ),
        ];
        vec![ModeToolbarGroup {
            label_key: "toolbar.group.base",
            items,
        }]
    }

    pub(super) fn base_pane(
        &mut self,
        _window: &mut Window,
        source_editor: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        if self.active_base().is_none() {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("base.none_open"))
                .into_any_element();
        }
        let has_source_editor = source_editor.is_some();
        // A rename changes `open.path`; keep the base payload's path in step when it is shown.
        if let Some(open_path) = self.open_ref().map(|open| open.path.clone())
            && let Some(state) = self.active_base_mut()
            && state.path.as_ref() != Some(&open_path)
        {
            state.sync_path(open_path);
        }
        // Refresh when the vault index changed since the last evaluation (new/edited notes).
        if let Some(version) = self.with_session(|s| s.index().version()) {
            let stale = self
                .active_base()
                .is_some_and(|state| state.needs_eval_for_version(version));
            if stale {
                self.base_eval_now();
            }
        }
        let state = self.active_base().expect("checked");
        let mode = state.mode;
        let status = state.status.clone();
        let error = state.error.clone();
        let notice = state.result.as_ref().and_then(|r| r.notice.clone());
        let summaries = state.view_summaries();
        let selected_view = state.selected_view;
        let surface = state.surface.clone();
        let selected_cell = state.selected_cell;
        let selected_card = state.selected_card_path.clone();
        let search_input = self.base_search_input.clone();
        let cell_input = self.base_cell_input.clone();
        let cell_edit = self.base_cell_edit;

        // View tabs.
        let mut view_strip = div()
            .id("base-views")
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(1))
            .px(px(12.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border_subtle));
        for view in &summaries {
            let index = view.index;
            let label = format!("{} ({})", view.name, view.view_type);
            view_strip = view_strip.child(
                self.clickable(
                    SharedString::from(format!("base-view-tab-{index}")),
                    act(move |this, _window, cx| {
                        this.log.event("base", &format!("clicked view tab {index}"));
                        this.base_select_view(index, cx);
                    }),
                    cx,
                )
                .px(px(8.))
                .py(px(2.))
                .rounded(self.metrics.radius())
                .when(index == selected_view, |d| d.bg(rgb(p.selection)))
                .text_color(rgb(p.text))
                .child(label),
            );
        }

        let mut body = div()
            .id("base-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .when(!has_source_editor, |d| d.overflow_y_scroll())
            .when(has_source_editor, |d| d.overflow_hidden())
            .p(px(12.));
        if let Some(input) = search_input {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .pb(px(6.))
                    .child(
                        div()
                            .text_color(rgb(p.muted))
                            .child(self.msg("base.search_label")),
                    )
                    .child(input),
            );
        }
        if let Some(error) = &error {
            body = body.child(
                div()
                    .id("base-error")
                    .role(Role::Alert)
                    .p(px(8.))
                    .mb(px(6.))
                    .rounded(self.metrics.radius())
                    .border_1()
                    .border_color(rgb(p.error))
                    .text_color(rgb(p.error))
                    .child(error.clone()),
            );
        }
        if let Some(notice) = &notice {
            body = body.child(
                div()
                    .pb(px(6.))
                    .text_color(rgb(p.muted))
                    .child(notice.clone()),
            );
        }
        if let Some(cell_edit) = cell_edit {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .pb(px(6.))
                    .child(div().text_color(rgb(p.muted)).child(format!(
                        "{},{}:",
                        cell_edit.0 + 1,
                        cell_edit.1 + 1
                    )))
                    .children(cell_input.map(|input| input.into_any_element())),
            );
        }

        if mode == BaseMode::Source {
            body = body.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msg("base.source_hint")),
            );
            if let Some(editor) = source_editor {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .min_w(px(0.))
                        .child(editor),
                );
            }
        } else {
            match surface {
                Some(ViewSurface::Table(table)) => {
                    body = self.base_table_view(body, &table, selected_cell, cx);
                }
                Some(ViewSurface::Cards(cards)) => {
                    body = self.base_cards_view(body, &cards, cx);
                }
                Some(ViewSurface::List(list)) => {
                    body = self.base_list_view(body, &list, cx);
                }
                Some(ViewSurface::Kanban(kanban)) => {
                    body = self.base_kanban_view(body, &kanban, selected_card.as_deref(), cx);
                }
                Some(ViewSurface::Unsupported {
                    view_type,
                    reason,
                    view_name,
                }) => {
                    body = body.child(
                        div()
                            .id("base-unsupported")
                            .p(px(10.))
                            .rounded(self.metrics.radius())
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(format!("{view_name} ({view_type}): {reason}")),
                    );
                }
                None => {
                    body = body.child(div().child(self.msg("base.no_result")));
                }
            }
        }
        if !status.is_empty() {
            body = body.child(div().pt(px(6.)).text_color(rgb(p.muted)).child(status));
        }
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(4.))
            .border_t_1()
            .border_color(rgb(p.border_subtle))
            .text_color(rgb(p.muted))
            .child(self.msg("base.footer"));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .child(view_strip)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    fn base_table_view(
        &self,
        mut body: gpui::Stateful<Div>,
        table: &regolith_markdown_base::TableView,
        selected: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let p = self.palette;
        let row_pad = match table.row_height {
            RowHeight::Short => 3.0_f32,
            RowHeight::Medium => 6.0_f32,
            RowHeight::Tall => 10.0_f32,
            RowHeight::Extra => 16.0_f32,
        };
        let widths: Vec<f32> = table
            .columns
            .iter()
            .map(|col| {
                table
                    .column_widths
                    .get(&col.key)
                    .copied()
                    .unwrap_or(100.0)
                    .clamp(40.0, 1200.0) as f32
            })
            .collect();
        let cell_for =
            |id: String, text: String, fg: u32, bg: Option<u32>, selected: bool, width: f32| {
                let mut d = div()
                    .id(id)
                    .px(px(8.))
                    .py(px(row_pad))
                    .min_w(px(width))
                    .border_r_1()
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .text_color(rgb(fg))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(text);
                if let Some(bg) = bg {
                    d = d.bg(rgb(bg));
                }
                if selected {
                    d = d.bg(rgb(p.selection));
                }
                d
            };
        let mut header = div().flex().flex_row().bg(rgb(p.chrome));
        for (ci, col) in table.columns.iter().enumerate() {
            header = header.child(cell_for(
                format!("base-header-{}", col.id),
                col.title.clone(),
                p.text,
                Some(p.chrome),
                false,
                widths.get(ci).copied().unwrap_or(100.0),
            ));
        }
        body = body.child(header);
        for (ri, row) in table.rows.iter().enumerate() {
            let mut row_el = div().flex().flex_row();
            for (ci, cell) in row.cells.iter().enumerate() {
                let selected = selected == Some((ri, ci));
                let text = if cell.text.is_empty() {
                    "—".to_string()
                } else {
                    cell.text.clone()
                };
                let fg = if cell.is_error() { p.error } else { p.text };
                let clickable = self.clickable_event(
                    SharedString::from(format!("base-cell-{ri}-{ci}")),
                    Rc::new(
                        move |this: &mut RootView,
                              ev: &gpui::ClickEvent,
                              window: &mut Window,
                              cx: &mut Context<RootView>| {
                            this.base_select_cell(ri, ci, cx);
                            if ev.click_count() >= 2 {
                                this.log
                                    .event("base", &format!("double-clicked cell {ri},{ci}"));
                                this.base_open_cell_row(ri, window, cx);
                            }
                        },
                    ),
                    cx,
                );
                let width = widths.get(ci).copied().unwrap_or(100.0);
                let mut cell_el = clickable
                    .px(px(8.))
                    .py(px(row_pad))
                    .min_w(px(width))
                    .border_r_1()
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .text_color(rgb(fg))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(text);
                if selected {
                    cell_el = cell_el.bg(rgb(p.selection));
                }
                row_el = row_el.child(cell_el);
            }
            body = body.child(row_el);
        }
        if table.rows.is_empty() {
            body = body.child(
                div()
                    .p_4()
                    .text_color(rgb(p.muted))
                    .child(self.msg("base.no_rows")),
            );
        }
        if !table.summaries.is_empty() {
            let mut row = div().flex().flex_row();
            for (ci, col) in table.columns.iter().enumerate() {
                let text = table
                    .summaries
                    .get(&col.key)
                    .map(|c| c.text.clone())
                    .unwrap_or_default();
                row = row.child(
                    div()
                        .px(px(8.))
                        .py(px(row_pad))
                        .min_w(px(widths.get(ci).copied().unwrap_or(100.0)))
                        .border_r_1()
                        .border_t_1()
                        .border_color(rgb(p.border_subtle))
                        .text_color(rgb(p.muted))
                        .child(text),
                );
            }
            body = body.child(row);
        }
        body
    }

    fn base_select_cell(&mut self, row: usize, col: usize, cx: &mut Context<Self>) -> bool {
        let moved = self
            .active_base_mut()
            .is_some_and(|state| state.select_cell(row, col));
        if moved {
            self.log
                .event("base", &format!("selected cell {row},{col}"));
            cx.notify();
        }
        moved
    }

    pub(super) fn base_open_cell_row(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .base
            .as_ref()
            .and_then(|state| state.surface.as_ref())
            .and_then(|s| match s {
                ViewSurface::Table(t) => t.rows.get(row).map(|r| r.path.clone()),
                _ => None,
            });
        if let Some(path) = path {
            self.click_file(&path, window, cx);
        }
    }

    fn base_cards_view(
        &self,
        mut body: gpui::Stateful<Div>,
        cards: &regolith_markdown_base::CardsView,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let p = self.palette;
        let card_width = cards.card_size as f32;
        let cover_height = (card_width / cards.aspect_ratio.max(0.1) as f32).clamp(24.0, 520.0);
        let mut grid = div().flex().flex_row().flex_wrap().gap_3();
        for (i, card) in cards.cards.iter().enumerate() {
            let path = card.path.clone();
            let mut card_el = self
                .clickable(
                    SharedString::from(format!("base-card-{i}")),
                    act(move |this, window, cx| {
                        this.log.event("base", &format!("clicked card {path}"));
                        this.click_file(&path, window, cx);
                    }),
                    cx,
                )
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .min_w(px(card_width))
                .max_w(px(card_width))
                .border_1()
                .border_color(rgb(p.border))
                .rounded(self.metrics.radius())
                .bg(rgb(p.surface));
            if let Some(color) = &card.color {
                card_el = card_el.border_color(rgb(css_hex(color)));
            }
            match &card.cover {
                regolith_markdown_base::Cover::Color(color) => {
                    card_el = card_el.child(
                        div()
                            .w_full()
                            .h(px(cover_height.min(96.0)))
                            .rounded_sm()
                            .bg(rgb(css_hex(color))),
                    );
                }
                regolith_markdown_base::Cover::LocalImage(path) => {
                    card_el = card_el.child(
                        div()
                            .w_full()
                            .h(px(cover_height))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(p.border_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(p.muted))
                            .child(format!("image: {path}")),
                    );
                }
                regolith_markdown_base::Cover::RemoteImage(url) => {
                    card_el = card_el.child(
                        div()
                            .w_full()
                            .h(px(cover_height))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(p.border_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(p.muted))
                            .child(format!("remote image (not fetched): {url}")),
                    );
                }
                regolith_markdown_base::Cover::None => {}
            }
            card_el = card_el.child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .child(card.title.clone()),
            );
            for field in &card.fields {
                card_el = card_el.child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(format!("{}: {}", field.title, field.cell.text)),
                );
            }
            grid = grid.child(card_el);
        }
        if cards.cards.is_empty() {
            body = body.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msg("base.no_rows")),
            );
        } else {
            body = body.child(grid);
        }
        body
    }

    fn base_list_view(
        &self,
        body: gpui::Stateful<Div>,
        list: &regolith_markdown_base::ListView,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let p = self.palette;
        let mut items = div().flex().flex_col().gap_1();
        for (i, item) in list.items.iter().enumerate() {
            let path = item.path.clone();
            let marker = match list.markers {
                ListMarkers::Bullets => "• ".to_string(),
                ListMarkers::Numbers => format!("{}. ", i + 1),
                ListMarkers::None => String::new(),
            };
            let line = if item.fields.is_empty() {
                item.title.clone()
            } else if list.indent_properties {
                format!(
                    "{} — {}",
                    item.title,
                    item.fields
                        .iter()
                        .map(|f| format!("{}: {}", f.title, f.cell.text))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                item.line.clone()
            };
            items = items.child(
                self.clickable(
                    SharedString::from(format!("base-list-item-{i}")),
                    act(move |this, window, cx| {
                        this.log.event("base", &format!("clicked list item {path}"));
                        this.click_file(&path, window, cx);
                    }),
                    cx,
                )
                .px(px(6.))
                .py(px(3.))
                .text_color(rgb(p.text))
                .child(format!("{marker}{line}")),
            );
        }
        body.child(items)
    }

    fn base_kanban_view(
        &self,
        mut body: gpui::Stateful<Div>,
        kanban: &regolith_markdown_base::KanbanView,
        selected: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let p = self.palette;
        let mut board = div().flex().flex_row().gap_3().items_start();
        let column_width = kanban.column_width as f32;
        for (ci, column) in kanban.columns.iter().enumerate() {
            let mut col = div()
                .flex()
                .flex_col()
                .gap_2()
                .w(px(column_width))
                .min_w(px(column_width))
                .max_w(px(column_width))
                .p_2()
                .rounded(self.metrics.radius())
                .bg(rgb(p.chrome));
            let label = if column.label.is_empty() {
                "None".to_string()
            } else {
                column.label.clone()
            };
            let mut heading = format!("{label} ({})", column.cards.len());
            if !column.movable {
                heading.push_str(" · read-only");
            }
            col = col.child(div().text_color(rgb(p.text)).child(heading));
            let column_label = column.label.clone();
            for (ri, card) in column.cards.iter().enumerate() {
                let path = card.path.clone();
                let is_selected = selected == Some(card.path.as_str());
                let card_label = column_label.clone();
                let mut card_el = self
                    .clickable(
                        SharedString::from(format!("base-kanban-card-{ci}-{ri}")),
                        act(move |this, window, cx| {
                            this.log
                                .event("base", &format!("clicked kanban card {path}"));
                            this.base_select_card(&path, card_label.clone(), window, cx);
                        }),
                        cx,
                    )
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(rgb(if is_selected { p.focus } else { p.border }))
                    .rounded(self.metrics.radius())
                    .bg(rgb(p.surface))
                    .child(div().text_color(rgb(p.text)).child(card.title.clone()));
                for field in &card.fields {
                    card_el = card_el.child(
                        div()
                            .text_color(rgb(p.muted))
                            .child(format!("{}: {}", field.title, field.cell.text)),
                    );
                }
                col = col.child(card_el);
            }
            board = board.child(col);
        }
        body = body.child(board);
        if let Some(reason) = &kanban.move_blocked {
            body = body.child(
                div()
                    .pt(px(6.))
                    .text_color(rgb(p.muted))
                    .child(reason.clone()),
            );
        }
        body
    }

    fn base_select_card(
        &mut self,
        path: &str,
        column: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already = self
            .base
            .as_ref()
            .is_some_and(|state| state.selected_card_path.as_deref() == Some(path));
        if already {
            self.click_file(path, window, cx);
            return;
        }
        if let Some(state) = self.base.as_mut() {
            state.selected_card_path = Some(path.to_string());
            state.selected_card_column = Some(column);
        }
        self.log
            .event("base", &format!("selected kanban card {path}"));
        cx.notify();
    }
}

fn css_hex(color: &CssColor) -> u32 {
    match color {
        CssColor::Hex(v) => (v >> 8) & 16777215,
        CssColor::Rgba(r, g, b, _) => (u32::from(*r) << 16) | (u32::from(*g) << 8) | u32::from(*b),
        CssColor::Named(name) => match name.as_str() {
            "white" => 16777215,
            "black" => 0,
            "red" => 16711680,
            "green" => 65280,
            "blue" => 255,
            "yellow" => 16776960,
            "orange" => 16753920,
            "purple" => 8388736,
            "pink" => 16761035,
            "gray" | "grey" => 8421504,
            _ => 8421504,
        },
        CssColor::ThemeVar(_) => 8421504,
    }
}
