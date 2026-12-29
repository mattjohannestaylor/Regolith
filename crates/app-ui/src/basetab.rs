//! Pure per-tab state for Obsidian Bases (`.base`) documents (no GPUI).
//!
//! The parser, evaluator and view models live in `regolith-markdown-base`; this module owns the
//! window-independent tab state: selected view, rendered/source mode, search, minimal-patch
//! config edits with undo/redo, verified note-property edits with a conflict-aware journal,
//! save/conflict planning, embed/inline-base evaluation and creation helpers. Keeping it plain
//! Rust lets the ticket acceptance tests exercise the behaviour without a window.
//!
//! Licence: AGPL-3.0-or-later (D102, D369).

use std::collections::BTreeMap;
use std::ops::Range;

use regolith_markdown_base::{
    BaseData, BaseResult, BaseView, Cell, CsvOptions, Direction, EditAction, EvalContext,
    EvaluateOptions, GroupOrderValue, ImageFit, ListMarkers, MemoryData, PropertyRoot, ResultRow,
    RowHeight, Value, ViewSurface, build_surface, evaluate_for_embed, evaluate_source,
    new_base_template, parse_base_doc, result_csv, result_tsv, to_tsv, view_for_result,
};
use regolith_markdown_vault_core::VaultPath;

/// How the base tab shows its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BaseMode {
    /// The rendered table/cards/list/kanban surface.
    #[default]
    Rendered,
    /// The raw YAML source in the note editor.
    Source,
}

impl BaseMode {
    /// The opposite mode.
    pub fn toggled(self) -> BaseMode {
        match self {
            BaseMode::Rendered => BaseMode::Source,
            BaseMode::Source => BaseMode::Rendered,
        }
    }
}

/// One view entry shown in the view strip/menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseViewSummary {
    pub index: usize,
    pub name: String,
    pub view_type: String,
    pub supported: bool,
}

/// Why a save can or cannot proceed (mirrors `DrawioSavePlan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseSavePlan {
    /// The source matches the saved baseline: nothing to write.
    Clean,
    /// Write this exact source through the session's document path.
    Write(String),
    /// The file on disk changed, was damaged or is missing: refuse and keep the tab dirty.
    Conflict(String),
}

/// What happened to the file on disk since the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseExternalState {
    Same,
    Changed,
    Deleted,
}

/// What a table keyboard shortcut asks the window to do after the pure state moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKeyAction {
    /// The key did not apply to the selected table cell.
    None,
    /// The cell selection moved (the window only needs to redraw).
    Moved,
    /// Enter on an editable cell: open the cell editor.
    EditCell,
    /// Space (or Enter) on a boolean note-property cell: toggle its checkbox.
    ToggleCheckbox,
    /// Ctrl/Cmd+C: copy the selected row as TSV.
    Copy,
    /// Ctrl/Cmd+V: paste TSV from the clipboard.
    Paste,
    /// Ctrl/Cmd+Enter: open the selected row's note.
    OpenRow,
}

/// One cell of a TSV paste evaluated against the current table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TablePasteCell {
    /// Target row index in the evaluated table.
    pub row: usize,
    /// Target column index in the evaluated table.
    pub column: usize,
    /// Vault path of the row's note.
    pub path: String,
    /// Property id of the target column.
    pub property: String,
    /// Text to write into the note property.
    pub value: String,
    /// Whether the cell is a writable note property (formula/file cells stay untouched).
    pub editable: bool,
}

/// One verified edit to a note's frontmatter property, recorded for undo/redo and conflict checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePropertyEdit {
    /// Vault path of the note that was edited.
    pub path: String,
    /// Frontmatter key without the `note.` prefix.
    pub property: String,
    /// Byte range in the note source that was replaced (an insertion covers the inserted line
    /// or block, so undo removes exactly what was added).
    pub range: Range<usize>,
    /// The bytes the range held before the edit.
    pub before: String,
    /// The bytes the range holds after the edit.
    pub after: String,
    /// FNV-1a hash of the full note source before the edit.
    pub before_hash: u64,
    /// FNV-1a hash of the full note source after the edit.
    pub after_hash: u64,
}

/// The undo/redo journal for table/card/list note-property edits.
#[derive(Clone, Debug, Default)]
pub struct BaseEditJournal {
    undo: Vec<NotePropertyEdit>,
    redo: Vec<NotePropertyEdit>,
}

impl BaseEditJournal {
    /// An empty journal.
    pub fn new() -> BaseEditJournal {
        BaseEditJournal::default()
    }

    /// Record a completed edit, discarding any redo entries.
    pub fn record(&mut self, edit: NotePropertyEdit) {
        self.undo.push(edit);
        self.redo.clear();
    }

    /// Number of undoable edits.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Drop the most recent undo entry without changing any note (used when the save that
    /// followed the edit was refused, so the journal never records an unapplied change).
    pub fn discard_last(&mut self) -> bool {
        self.undo.pop().is_some()
    }

    /// Number of redoable edits.
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// The last edit, if any.
    pub fn last(&self) -> Option<&NotePropertyEdit> {
        self.undo.last()
    }

    /// The edit a redo would reapply, if any.
    pub fn redo_target(&self) -> Option<NotePropertyEdit> {
        self.redo.last().cloned()
    }

    /// Undo the last edit against the current note source. Refuses with a conflict when the note
    /// changed since the edit was applied, keeping both the source and the journal entry untouched.
    pub fn undo(&mut self, current: &str) -> Result<(String, NotePropertyEdit), String> {
        let Some(edit) = self.undo.last().cloned() else {
            return Err("there is nothing to undo".to_string());
        };
        if fnv1a(current) != edit.after_hash {
            return Err("the note changed since the edit; undo refused".to_string());
        }
        let span = edit.range.start..edit.range.start + edit.after.len();
        let next = replace_checked(current, span, &edit.before)?;
        if fnv1a(&next) != edit.before_hash {
            return Err("the note no longer matches the edit; undo refused".to_string());
        }
        self.undo.pop();
        self.redo.push(edit.clone());
        Ok((next, edit))
    }

    /// Redo the last undone edit against the current note source.
    pub fn redo(&mut self, current: &str) -> Result<(String, NotePropertyEdit), String> {
        let Some(edit) = self.redo.last().cloned() else {
            return Err("there is nothing to redo".to_string());
        };
        if fnv1a(current) != edit.before_hash {
            return Err("the note changed since the edit; redo refused".to_string());
        }
        let span = edit.range.start..edit.range.start + edit.before.len();
        let next = replace_checked(current, span, &edit.after)?;
        if fnv1a(&next) != edit.after_hash {
            return Err("the note no longer matches the edit; redo refused".to_string());
        }
        self.redo.pop();
        self.undo.push(edit.clone());
        Ok((next, edit))
    }
}

fn replace_checked(source: &str, range: Range<usize>, text: &str) -> Result<String, String> {
    if range.start > range.end
        || range.end > source.len()
        || !source.is_char_boundary(range.start)
        || !source.is_char_boundary(range.end)
    {
        return Err("the edit range is no longer valid; the note changed".to_string());
    }
    let mut out = String::with_capacity(source.len() - (range.end - range.start) + text.len());
    out.push_str(&source[..range.start]);
    out.push_str(text);
    out.push_str(&source[range.end..]);
    Ok(out)
}

/// FNV-1a 64-bit hash used for conflict checks (stable across runs).
pub fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// One step of a base tab's config/source edit history.
#[derive(Clone, Debug, PartialEq)]
struct BaseHistoryEntry {
    source: String,
    selected_view: usize,
    label: String,
}

/// The pure state of one open `.base` tab.
#[derive(Clone, Debug)]
pub struct BaseTab {
    /// Vault path, once bound to a file (a new base gets its path on creation/save).
    pub path: Option<VaultPath>,
    /// Current YAML source (mirrors the session document text in the window).
    pub source: String,
    /// Selected view index in `doc.views` (0 when the document has no views).
    pub selected_view: usize,
    /// Rendered or source mode.
    pub mode: BaseMode,
    /// Search text over displayed cells (diacritic/case-insensitive).
    pub search: String,
    /// Last evaluated result, when evaluated at the current source/selection/search.
    pub result: Option<BaseResult>,
    /// Last classified view surface.
    pub surface: Option<ViewSurface>,
    /// Fatal parse/unsupported layout error shown above the source.
    pub error: Option<String>,
    /// Status line for edits/actions.
    pub status: String,
    /// Last save failure, if any.
    pub last_save_failed: Option<String>,
    /// Source at the last open/save; `None` for an unsaved new base.
    saved_source: Option<String>,
    /// Incremented on every state change (for redraw/cache tests).
    pub revision: u64,
    undo: Vec<BaseHistoryEntry>,
    redo: Vec<BaseHistoryEntry>,
    /// Table cell selection `(row, column)` for keyboard/copy/paste.
    pub selected_cell: Option<(usize, usize)>,
    /// Note-property edits made from the rendered view.
    pub journal: BaseEditJournal,
    /// Selected kanban card path, for keyboard/button moves.
    pub selected_card_path: Option<String>,
    /// Column label the selected kanban card currently sits in.
    pub selected_card_column: Option<String>,
    /// Data/index version of the last evaluation, to refresh when the vault changes.
    evaluated_version: Option<u64>,
}

impl BaseTab {
    /// Open a path-backed base. `source` is stored verbatim (bytes preserved, including BOM/CRLF).
    pub fn open(path: VaultPath, source: &str) -> BaseTab {
        let mut tab = BaseTab::new(Some(path), source);
        tab.saved_source = Some(source.to_string());
        tab
    }

    /// Build a tab with an optional path and source. A pathless tab is unsaved.
    pub fn new(path: Option<VaultPath>, source: &str) -> BaseTab {
        let mut tab = BaseTab {
            path,
            source: source.to_string(),
            selected_view: 0,
            mode: BaseMode::Rendered,
            search: String::new(),
            result: None,
            surface: None,
            error: None,
            status: "Base ready".to_string(),
            last_save_failed: None,
            saved_source: None,
            revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            selected_cell: None,
            journal: BaseEditJournal::new(),
            selected_card_path: None,
            selected_card_column: None,
            evaluated_version: None,
        };
        tab.clamp_selected_view();
        tab.refresh_parse_error();
        tab
    }

    /// A fresh pathless base with the default table view named `View` and `order: [file.name]`.
    pub fn new_blank() -> BaseTab {
        BaseTab::new(None, &new_base_template("View"))
    }

    /// Update the path when the open base file is renamed or moved in the vault.
    pub fn sync_path(&mut self, new_path: VaultPath) {
        if self.path.as_ref() != Some(&new_path) {
            self.path = Some(new_path);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Bind a new or previously pathless base to a file path.
    pub fn bind_new_path(&mut self, path: VaultPath) {
        self.path = Some(path);
        self.revision = self.revision.wrapping_add(1);
    }

    /// The vault path of the base, if bound to a file.
    pub fn path_str(&self) -> Option<&str> {
        self.path.as_ref().map(|p| p.as_str())
    }

    /// True when the source differs from the saved baseline (a new pathless base is dirty).
    pub fn is_dirty(&self) -> bool {
        self.saved_source.as_deref() != Some(self.source.as_str())
    }

    /// Record the source as saved.
    pub fn mark_saved(&mut self, written: &str) {
        self.saved_source = Some(written.to_string());
        if written != self.source {
            self.source = written.to_string();
        }
        self.last_save_failed = None;
        self.status = "Saved".to_string();
        self.revision = self.revision.wrapping_add(1);
        self.clamp_selected_view();
        self.refresh_parse_error();
    }

    /// Mark a failed save while keeping unsaved source intact.
    pub fn mark_save_failed(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.last_save_failed = Some(reason.clone());
        self.status = format!("Save failed: {reason}");
        self.revision = self.revision.wrapping_add(1);
    }

    /// The data version the current result was evaluated at, if evaluated.
    pub fn evaluated_version(&self) -> Option<u64> {
        self.evaluated_version
    }

    /// Whether the cached result is stale for `version`.
    pub fn needs_eval_for_version(&self, version: u64) -> bool {
        self.result.is_none() || self.evaluated_version != Some(version)
    }

    /// The search/limit/group notice of the current result, if any.
    pub fn notice(&self) -> Option<&str> {
        self.result.as_ref().and_then(|r| r.notice.as_deref())
    }

    /// Decide what to do given the bytes currently on disk (or why they cannot be read).
    pub fn save_plan(&self, disk: Option<Result<String, String>>) -> BaseSavePlan {
        if !self.is_dirty() {
            return BaseSavePlan::Clean;
        }
        match disk {
            None => BaseSavePlan::Conflict("the base file could not be read".to_string()),
            Some(Err(reason)) => BaseSavePlan::Conflict(reason),
            Some(Ok(disk_source)) => {
                if self.saved_source.as_deref() == Some(disk_source.as_str()) {
                    BaseSavePlan::Write(self.source.clone())
                } else {
                    BaseSavePlan::Conflict("the base file changed on disk".to_string())
                }
            }
        }
    }

    /// Compare the on-disk text with the saved baseline.
    pub fn external_state(&self, disk: Option<&str>) -> BaseExternalState {
        match disk {
            None => BaseExternalState::Deleted,
            Some(text) if self.saved_source.as_deref() == Some(text) => BaseExternalState::Same,
            Some(_) => BaseExternalState::Changed,
        }
    }

    /// React to the file being deleted from disk: keep the source editable and mark a conflict,
    /// never silently writing over the removed path.
    pub fn mark_external_deleted(&mut self) {
        self.last_save_failed = Some("the base file was deleted on disk".to_string());
        self.status = "The base file was deleted on disk; save or copy the source".to_string();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Adopt an external clean change when the tab has no local edits; refuse when dirty.
    pub fn apply_external_change(&mut self, disk: &str) -> bool {
        if self.is_dirty() {
            self.last_save_failed = Some("the base file changed on disk".to_string());
            self.status = "The base file changed on disk; local edits kept".to_string();
            self.revision = self.revision.wrapping_add(1);
            return false;
        }
        self.source = disk.to_string();
        self.saved_source = Some(disk.to_string());
        self.last_save_failed = None;
        self.status = "Loaded the changed base from disk".to_string();
        self.result = None;
        self.surface = None;
        self.evaluated_version = None;
        self.clamp_selected_view();
        self.refresh_parse_error();
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// The parsed document for the current source.
    pub fn doc(&self) -> regolith_markdown_base::BaseDoc {
        parse_base_doc(&self.source)
    }

    /// The parsed `views` summaries.
    pub fn view_summaries(&self) -> Vec<BaseViewSummary> {
        let doc = self.doc();
        doc.views
            .iter()
            .map(|view| BaseViewSummary {
                index: view.index,
                name: view.name.clone(),
                view_type: view.view_type.as_str().to_string(),
                supported: view.view_type.is_supported(),
            })
            .collect()
    }

    /// The selected view definition, if the document has any views.
    pub fn selected_view_def(&self) -> Option<BaseView> {
        self.doc().views.get(self.selected_view).cloned()
    }

    /// Select a view by document index.
    pub fn select_view(&mut self, index: usize) -> bool {
        let count = self.doc().views.len();
        if count == 0 || index >= count {
            return false;
        }
        if self.selected_view != index {
            self.selected_view = index;
            self.result = None;
            self.surface = None;
            self.selected_cell = None;
            self.revision = self.revision.wrapping_add(1);
        }
        true
    }

    /// Select a view by name (case-insensitive, first match).
    pub fn select_view_by_name(&mut self, name: &str) -> bool {
        let found = self
            .doc()
            .views
            .iter()
            .find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| v.index);
        match found {
            Some(index) => self.select_view(index),
            None => false,
        }
    }

    fn clamp_selected_view(&mut self) {
        let count = self.doc().views.len();
        if count == 0 {
            self.selected_view = 0;
        } else if self.selected_view >= count {
            self.selected_view = count - 1;
        }
    }

    fn refresh_parse_error(&mut self) {
        let doc = self.doc();
        self.error = if doc.fatal {
            doc.diagnostics
                .iter()
                .find(|d| d.severity == regolith_markdown_base::Severity::Error)
                .map(|d| format!("Line {}, column {}: {}", d.line, d.col, d.message))
                .or_else(|| Some("The base source could not be parsed".to_string()))
        } else {
            None
        };
    }

    /// Parse and evaluate the current source against `data` for the selected view and search.
    pub fn evaluate(&mut self, data: &dyn BaseData, context: &EvalContext) -> BaseResult {
        let doc = self.doc();
        let selected_name = doc.views.get(self.selected_view).map(|v| v.name.clone());
        let options = EvaluateOptions {
            view: selected_name,
            search: if self.search.trim().is_empty() {
                None
            } else {
                Some(self.search.clone())
            },
        };
        let result = evaluate_source(&self.source, data, &options, context);
        self.evaluated_version = Some(data.version());
        self.apply_result(doc, result)
    }

    fn apply_result(
        &mut self,
        doc: regolith_markdown_base::BaseDoc,
        result: BaseResult,
    ) -> BaseResult {
        let surface = view_for_result(&doc, &result)
            .map(|view| build_surface(&result, &doc, view))
            .unwrap_or_else(|| ViewSurface::Unsupported {
                view_type: result.view_type.as_str().to_string(),
                reason: result
                    .status_message()
                    .unwrap_or_else(|| "This base has no views".to_string()),
                view_name: result.view_name.clone(),
            });
        self.selected_view = result.view_index;
        self.error = if result.fatal || !result.supported {
            result
                .status_message()
                .or_else(|| Some("This base view cannot be shown".to_string()))
        } else {
            None
        };
        if let Some(notice) = result.status_message()
            && !result.fatal
            && result.supported
            && result
                .diagnostics
                .iter()
                .any(|d| d.severity == regolith_markdown_base::Severity::Error)
        {
            self.status = notice;
        }
        self.result = Some(result.clone());
        self.surface = Some(surface);
        self.revision = self.revision.wrapping_add(1);
        result
    }

    /// Evaluate an inline `base` fence or an embed in a note context: `this` is the containing
    /// note, and `fragment` selects a view by name (first view when absent).
    pub fn evaluate_embedded(
        source: &str,
        fragment: Option<&str>,
        data: &dyn BaseData,
        context: &EvalContext,
    ) -> (BaseResult, ViewSurface) {
        let result = evaluate_for_embed(source, data, fragment, context);
        let doc = parse_base_doc(source);
        let surface = view_for_result(&doc, &result)
            .map(|view| build_surface(&result, &doc, view))
            .unwrap_or_else(|| ViewSurface::Unsupported {
                view_type: result.view_type.as_str().to_string(),
                reason: result
                    .status_message()
                    .unwrap_or_else(|| "This base has no views".to_string()),
                view_name: result.view_name.clone(),
            });
        (result, surface)
    }

    /// Update the search text; clears cached results so the next evaluate filters.
    pub fn set_search(&mut self, search: impl Into<String>) -> bool {
        let search = search.into();
        if self.search == search {
            return false;
        }
        self.search = search;
        self.result = None;
        self.surface = None;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Switch rendered/source mode.
    pub fn set_mode(&mut self, mode: BaseMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Mirror the editor's current text without recording a history entry (the editor already has
    /// its own undo stack). Returns true when the text changed.
    pub fn sync_source_from_editor(&mut self, text: &str) -> bool {
        if self.source == text {
            return false;
        }
        self.source = text.to_string();
        self.result = None;
        self.surface = None;
        self.selected_cell = None;
        self.clamp_selected_view();
        self.refresh_parse_error();
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Edit the source directly (source-mode replacement) with an undo step.
    pub fn edit_source(&mut self, text: &str, label: impl Into<String>) -> bool {
        if self.source == text {
            return false;
        }
        self.push_history(label.into());
        self.source = text.to_string();
        self.after_source_changed();
        true
    }

    /// Apply one semantic `.base` config edit as a minimal span patch and record undo history.
    pub fn apply_edit(&mut self, action: &EditAction) -> Result<bool, String> {
        match regolith_markdown_base::apply_edit(&self.source, action) {
            Ok(result) => {
                if result.source == self.source {
                    return Ok(false);
                }
                self.push_history(format!("base edit {}", action_label(action)));
                self.source = result.source;
                self.after_source_changed();
                self.status = format!("Edited {}", action_label(action));
                Ok(true)
            }
            Err(error) => {
                self.status = format!("Edit refused: {error}");
                Err(error.to_string())
            }
        }
    }

    /// Apply an edit and evaluate the new source in one call.
    pub fn apply_edit_and_evaluate(
        &mut self,
        action: &EditAction,
        data: &dyn BaseData,
        context: &EvalContext,
    ) -> Result<BaseResult, String> {
        self.apply_edit(action)?;
        Ok(self.evaluate(data, context))
    }

    fn after_source_changed(&mut self) {
        self.result = None;
        self.surface = None;
        self.selected_cell = None;
        self.clamp_selected_view();
        self.refresh_parse_error();
        self.revision = self.revision.wrapping_add(1);
    }

    fn push_history(&mut self, label: String) {
        self.undo.push(BaseHistoryEntry {
            source: self.source.clone(),
            selected_view: self.selected_view,
            label,
        });
        self.redo.clear();
    }

    /// Undo the last config/source edit.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo.pop() else {
            return false;
        };
        self.redo.push(BaseHistoryEntry {
            source: self.source.clone(),
            selected_view: self.selected_view,
            label: entry.label.clone(),
        });
        self.source = entry.source;
        self.selected_view = entry.selected_view;
        self.after_source_changed();
        self.status = "Undid an edit".to_string();
        true
    }

    /// Redo the last undone config/source edit.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo.pop() else {
            return false;
        };
        self.undo.push(BaseHistoryEntry {
            source: self.source.clone(),
            selected_view: self.selected_view,
            label: entry.label.clone(),
        });
        self.source = entry.source;
        self.selected_view = entry.selected_view;
        self.after_source_changed();
        self.status = "Redid an edit".to_string();
        true
    }

    /// Whether undo/redo are available.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Add a view of the given layout type/name, returning its new index on success.
    pub fn add_view(&mut self, view_type: &str, name: &str) -> Result<usize, String> {
        self.apply_edit(&EditAction::AddView {
            view_type: view_type.to_string(),
            name: name.to_string(),
            order: None,
            at: None,
        })?;
        let count = self.doc().views.len();
        if count > 0 {
            self.selected_view = count - 1;
        }
        Ok(self.selected_view)
    }

    /// Remove a view by index.
    pub fn remove_view(&mut self, view: usize) -> Result<(), String> {
        self.apply_edit(&EditAction::RemoveView { view })?;
        Ok(())
    }

    /// Move a view to another index.
    pub fn move_view(&mut self, from: usize, to: usize) -> Result<(), String> {
        self.apply_edit(&EditAction::MoveView { from, to })?;
        Ok(())
    }

    /// Replace a view's property order.
    pub fn set_order(&mut self, view: usize, order: Vec<String>) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewOrder { view, order })?;
        Ok(())
    }

    /// Replace a view's sort keys.
    pub fn set_sort(
        &mut self,
        view: usize,
        sort: Vec<&str>,
        direction: Direction,
    ) -> Result<(), String> {
        let inputs: Vec<regolith_markdown_base::SortInput> = sort
            .into_iter()
            .map(|property| regolith_markdown_base::SortInput::new(property, direction))
            .collect();
        self.apply_edit(&EditAction::SetViewSort { view, sort: inputs })?;
        Ok(())
    }

    /// Set or clear a view's grouping property.
    pub fn set_group_by(
        &mut self,
        view: usize,
        property: Option<&str>,
        direction: Direction,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewGroupBy {
            view,
            group_by: property.map(|p| (p.to_string(), direction)),
        })?;
        Ok(())
    }

    /// Set or clear a view's row limit.
    pub fn set_limit(&mut self, view: usize, limit: Option<usize>) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewLimit { view, limit })?;
        Ok(())
    }

    /// Set or clear a summary binding for one property of a view.
    pub fn set_summary(
        &mut self,
        view: usize,
        property: &str,
        summary: Option<&str>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewSummary {
            view,
            property: property.to_string(),
            summary: summary.map(str::to_string),
        })?;
        Ok(())
    }

    /// Set/remove a table column width.
    pub fn set_column_size(
        &mut self,
        view: usize,
        property: &str,
        width: Option<f64>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetColumnSize {
            view,
            property: property.to_string(),
            width,
        })?;
        Ok(())
    }

    /// Set/remove a scalar layout option (rowHeight, cardSize, markers, separator, ...).
    pub fn set_view_option(
        &mut self,
        view: usize,
        key: &str,
        value: Option<regolith_markdown_base::EditScalar>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewOption {
            view,
            key: key.to_string(),
            value,
        })?;
        Ok(())
    }

    /// Set or clear a view's `groupOrder` (columns/visibility in a kanban or grouped view).
    pub fn set_group_order(
        &mut self,
        view: usize,
        group_order: Option<Vec<GroupOrderValue>>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewGroupOrder { view, group_order })?;
        Ok(())
    }

    /// Set a view's row height.
    pub fn set_row_height(&mut self, view: usize, height: Option<RowHeight>) -> Result<(), String> {
        self.set_view_option(
            view,
            "rowHeight",
            height.map(|h| regolith_markdown_base::EditScalar::String(h.as_str().to_string())),
        )
    }

    /// Set a view's card size in pixels (the view model clamps 50..=800).
    pub fn set_card_size(&mut self, view: usize, size: Option<f64>) -> Result<(), String> {
        self.set_view_option(
            view,
            "cardSize",
            size.map(regolith_markdown_base::EditScalar::Number),
        )
    }

    /// Set a view's kanban column width in pixels (the view model clamps 200..=500).
    pub fn set_column_width(&mut self, view: usize, width: Option<f64>) -> Result<(), String> {
        self.set_view_option(
            view,
            "columnWidth",
            width.map(regolith_markdown_base::EditScalar::Number),
        )
    }

    /// Set a view's cover image property (or remove it).
    pub fn set_image_property(
        &mut self,
        view: usize,
        property: Option<&str>,
    ) -> Result<(), String> {
        self.set_view_option(
            view,
            "image",
            property.map(|p| regolith_markdown_base::EditScalar::String(p.to_string())),
        )
    }

    /// Set a view's cover image fit (`cover` or `contain`).
    pub fn set_image_fit(&mut self, view: usize, fit: Option<ImageFit>) -> Result<(), String> {
        self.set_view_option(
            view,
            "imageFit",
            fit.map(|f| regolith_markdown_base::EditScalar::String(f.as_str().to_string())),
        )
    }

    /// Set a view's cover image aspect ratio.
    pub fn set_image_aspect_ratio(
        &mut self,
        view: usize,
        ratio: Option<f64>,
    ) -> Result<(), String> {
        self.set_view_option(
            view,
            "imageAspectRatio",
            ratio.map(regolith_markdown_base::EditScalar::Number),
        )
    }

    /// Set a list view's marker style.
    pub fn set_list_markers(
        &mut self,
        view: usize,
        markers: Option<ListMarkers>,
    ) -> Result<(), String> {
        self.set_view_option(
            view,
            "markers",
            markers.map(|m| regolith_markdown_base::EditScalar::String(m.as_str().to_string())),
        )
    }

    /// Set whether list properties are indented under the item title.
    pub fn set_list_indent(&mut self, view: usize, indent: Option<bool>) -> Result<(), String> {
        self.set_view_option(
            view,
            "indentProperties",
            indent.map(regolith_markdown_base::EditScalar::Bool),
        )
    }

    /// Set a list view's property separator (or remove it).
    pub fn set_list_separator(
        &mut self,
        view: usize,
        separator: Option<&str>,
    ) -> Result<(), String> {
        self.set_view_option(
            view,
            "separator",
            separator.map(|s| regolith_markdown_base::EditScalar::String(s.to_string())),
        )
    }

    /// Set a top-level/view filter expression string (or remove).
    pub fn set_filter(
        &mut self,
        target: regolith_markdown_base::FilterTarget,
        filter: Option<&str>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetFilter {
            target,
            filter: filter.map(str::to_string),
        })?;
        Ok(())
    }

    /// Add one filter condition row (all-views or one view).
    pub fn add_filter_row(
        &mut self,
        target: regolith_markdown_base::FilterTarget,
        expr: &str,
        at: Option<usize>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::AddFilterRow {
            target,
            expr: expr.to_string(),
            at,
        })?;
        Ok(())
    }

    /// Replace one filter condition row.
    pub fn set_filter_row(
        &mut self,
        target: regolith_markdown_base::FilterTarget,
        index: usize,
        expr: &str,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetFilterRow {
            target,
            index,
            expr: expr.to_string(),
        })?;
        Ok(())
    }

    /// Remove one filter condition row.
    pub fn remove_filter_row(
        &mut self,
        target: regolith_markdown_base::FilterTarget,
        index: usize,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::RemoveFilterRow { target, index })?;
        Ok(())
    }

    /// Move a filter condition row within or between All views and This view.
    pub fn move_filter_row(
        &mut self,
        from: regolith_markdown_base::FilterTarget,
        index: usize,
        to: regolith_markdown_base::FilterTarget,
        to_index: Option<usize>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::MoveFilterRow {
            from,
            index,
            to,
            to_index,
        })?;
        Ok(())
    }

    /// Update a view's name.
    pub fn set_view_name(&mut self, view: usize, name: &str) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewName {
            view,
            name: name.to_string(),
        })?;
        Ok(())
    }

    /// Update a view's layout type.
    pub fn set_view_type(&mut self, view: usize, view_type: &str) -> Result<(), String> {
        self.apply_edit(&EditAction::SetViewType {
            view,
            view_type: view_type.to_string(),
        })?;
        Ok(())
    }

    /// Edit a formula definition (or remove it).
    pub fn set_formula(&mut self, name: &str, expr: Option<&str>) -> Result<(), String> {
        self.apply_edit(&EditAction::SetFormula {
            name: name.to_string(),
            expr: expr.map(str::to_string),
        })?;
        Ok(())
    }

    /// Edit a custom summary definition (or remove it).
    pub fn set_summary_def(&mut self, name: &str, expr: Option<&str>) -> Result<(), String> {
        self.apply_edit(&EditAction::SetSummary {
            name: name.to_string(),
            expr: expr.map(str::to_string),
        })?;
        Ok(())
    }

    /// Set/clear a property display name.
    pub fn set_display_name(
        &mut self,
        property: &str,
        display_name: Option<&str>,
    ) -> Result<(), String> {
        self.apply_edit(&EditAction::SetDisplayName {
            property: property.to_string(),
            display_name: display_name.map(str::to_string),
        })?;
        Ok(())
    }

    /// Rows of the current table result, if the active surface is a table.
    pub fn table_rows(&self) -> &[ResultRow] {
        self.result
            .as_ref()
            .map(|r| r.rows.as_slice())
            .unwrap_or(&[])
    }

    /// Select a table cell, clamped to the current table dimensions.
    pub fn select_cell(&mut self, row: usize, column: usize) -> bool {
        let Some(ViewSurface::Table(table)) = self.surface.as_ref() else {
            return false;
        };
        if table.rows.is_empty() || table.columns.is_empty() {
            self.selected_cell = None;
            return false;
        }
        let row = row.min(table.rows.len() - 1);
        let column = column.min(table.columns.len() - 1);
        if self.selected_cell == Some((row, column)) {
            return false;
        }
        self.selected_cell = Some((row, column));
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Move the table selection by `(dx, dy)`, clamped at the edges.
    pub fn move_cell(&mut self, dx: isize, dy: isize) -> bool {
        let Some((row, column)) = self.selected_cell else {
            return self.select_cell(0, 0);
        };
        let next = (
            (row as isize + dy).max(0) as usize,
            (column as isize + dx).max(0) as usize,
        );
        self.select_cell(next.0, next.1)
    }

    /// Interpret a table key in the pure model. Arrow keys move the cell, Tab/Shift-Tab step
    /// linearly, Home/End jump within the row (Ctrl/Cmd jumps to the table edges), Enter edits
    /// (or toggles a checkbox), Space toggles a checkbox, Ctrl/Cmd+C/V copy and paste TSV, and
    /// Ctrl/Cmd+Enter opens the selected row's note.
    pub fn handle_table_key(&mut self, key: &str, ctrl: bool, shift: bool) -> TableKeyAction {
        let dims = match self.surface.as_ref() {
            Some(ViewSurface::Table(table)) => (table.rows.len(), table.columns.len()),
            _ => return TableKeyAction::None,
        };
        let (rows, cols) = dims;
        if rows == 0 || cols == 0 {
            return TableKeyAction::None;
        }
        let key = key.to_ascii_lowercase();
        if ctrl {
            return match key.as_str() {
                "c" => TableKeyAction::Copy,
                "v" => TableKeyAction::Paste,
                "home" => {
                    if self.select_cell(0, 0) {
                        TableKeyAction::Moved
                    } else {
                        TableKeyAction::None
                    }
                }
                "end" => {
                    if self.select_cell(rows - 1, cols - 1) {
                        TableKeyAction::Moved
                    } else {
                        TableKeyAction::None
                    }
                }
                "enter" => TableKeyAction::OpenRow,
                _ => TableKeyAction::None,
            };
        }
        let (row, col) = match self.selected_cell {
            Some(pos) => pos,
            None => {
                self.select_cell(0, 0);
                (0, 0)
            }
        };
        match key.as_str() {
            "up" | "down" | "left" | "right" => {
                let (dx, dy) = match key.as_str() {
                    "up" => (0, -1),
                    "down" => (0, 1),
                    "left" => (-1, 0),
                    _ => (1, 0),
                };
                if self.move_cell(dx, dy) {
                    TableKeyAction::Moved
                } else {
                    TableKeyAction::None
                }
            }
            "tab" => {
                let total = rows * cols;
                let current = row * cols + col;
                let next = if shift {
                    current.saturating_sub(1)
                } else {
                    (current + 1).min(total - 1)
                };
                if self.select_cell(next / cols, next % cols) {
                    TableKeyAction::Moved
                } else {
                    TableKeyAction::None
                }
            }
            "home" => {
                let target_row = if shift { rows - 1 } else { row };
                if self.select_cell(target_row, 0) {
                    TableKeyAction::Moved
                } else {
                    TableKeyAction::None
                }
            }
            "end" => {
                let target_row = if shift { rows - 1 } else { row };
                if self.select_cell(target_row, cols - 1) {
                    TableKeyAction::Moved
                } else {
                    TableKeyAction::None
                }
            }
            "enter" => {
                if self.selected_cell_is_checkbox() {
                    TableKeyAction::ToggleCheckbox
                } else {
                    TableKeyAction::EditCell
                }
            }
            "space" => {
                if self.selected_cell_is_checkbox() {
                    TableKeyAction::ToggleCheckbox
                } else {
                    TableKeyAction::None
                }
            }
            _ => TableKeyAction::None,
        }
    }

    /// Whether the selected cell is an editable boolean note property rendered as a checkbox.
    pub fn selected_cell_is_checkbox(&self) -> bool {
        let Some((row, column)) = self.selected_cell else {
            return false;
        };
        if !self.cell_is_editable(row, column) {
            return false;
        }
        matches!(
            self.cell_at(row, column).map(|c| &c.value),
            Some(Value::Bool(_))
        )
    }

    /// One cell of the current table surface.
    pub fn cell_at(&self, row: usize, column: usize) -> Option<&regolith_markdown_base::ViewCell> {
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        table.rows.get(row)?.cells.get(column)
    }

    /// The selected cell's text, if a cell is selected.
    pub fn selected_cell_text(&self) -> Option<String> {
        let (row, column) = self.selected_cell?;
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        table
            .rows
            .get(row)
            .and_then(|r| r.cells.get(column))
            .map(|cell| cell.text.clone())
    }

    /// The selected cell's property id, if any.
    pub fn selected_property(&self) -> Option<String> {
        let (_, column) = self.selected_cell?;
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        table.columns.get(column).map(|c| c.id.clone())
    }

    /// The note path of the selected table row.
    pub fn selected_row_path(&self) -> Option<String> {
        let (row, _) = self.selected_cell?;
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        table.rows.get(row).map(|r| r.path.clone())
    }

    /// Copy the selected row as TSV (all visible columns), quoted for tabs/newlines/quotes.
    pub fn copy_selected_row_tsv(&self) -> Option<String> {
        let (row, _) = self.selected_cell?;
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        let row = table.rows.get(row)?;
        let cells: Vec<String> = row.cells.iter().map(|c| c.text.clone()).collect();
        Some(
            to_tsv(None, &[cells], false)
                .trim_end_matches('\n')
                .to_string(),
        )
    }

    /// Copy the visible table as TSV with a header row of column titles.
    pub fn copy_table_tsv(&self) -> Option<String> {
        if let Some(result) = self.result.as_ref() {
            return Some(result_tsv(result, false).trim_end_matches('\n').to_string());
        }
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        let headers: Vec<String> = table.columns.iter().map(|c| c.title.clone()).collect();
        let rows: Vec<Vec<String>> = table
            .rows
            .iter()
            .map(|row| row.cells.iter().map(|c| c.text.clone()).collect())
            .collect();
        Some(
            to_tsv(Some(&headers), &rows, false)
                .trim_end_matches('\n')
                .to_string(),
        )
    }

    /// Copy just the selected cell's text (empty when no cell is selected).
    pub fn copy_selected_cell_text(&self) -> Option<String> {
        self.selected_cell_text()
    }

    /// Export the current result as CSV (honouring the search/limit applied by evaluation).
    pub fn export_csv(&self) -> Option<String> {
        let result = self.result.as_ref()?;
        Some(result_csv(result, &CsvOptions::default()))
    }

    /// Export the current result as TSV.
    pub fn export_tsv(&self) -> Option<String> {
        let result = self.result.as_ref()?;
        Some(result_tsv(result, false))
    }

    /// Parse pasted TSV into rows of cell strings. Quoted fields may contain tabs, CR/LF and
    /// doubled quotes (`""`), round-tripping `result_tsv`/`copy_table_tsv`.
    pub fn paste_tsv(text: &str) -> Vec<Vec<String>> {
        parse_tsv(text)
    }

    /// Map pasted TSV cells onto the table starting at the selected cell (or `(0, 0)`), marking
    /// read-only formula/file columns so the caller leaves them untouched.
    pub fn paste_tsv_targets(&self, text: &str) -> Vec<TablePasteCell> {
        let Some(ViewSurface::Table(table)) = self.surface.as_ref() else {
            return Vec::new();
        };
        let (start_row, start_col) = self.selected_cell.unwrap_or((0, 0));
        let rows = parse_tsv(text);
        let mut out = Vec::new();
        for (dr, parsed_row) in rows.iter().enumerate() {
            for (dc, value) in parsed_row.iter().enumerate() {
                let row = start_row + dr;
                let column = start_col + dc;
                let Some(row_model) = table.rows.get(row) else {
                    continue;
                };
                let Some(col) = table.columns.get(column) else {
                    continue;
                };
                let editable = !col.read_only && col.root == PropertyRoot::Note;
                out.push(TablePasteCell {
                    row,
                    column,
                    path: row_model.path.clone(),
                    property: col.id.clone(),
                    value: value.clone(),
                    editable,
                });
            }
        }
        out
    }

    /// Read a table cell value for editing: only note properties (including shorthand) are
    /// editable; formula, file and `this` cells are read-only.
    pub fn cell_is_editable(&self, row: usize, column: usize) -> bool {
        let Some(ViewSurface::Table(table)) = self.surface.as_ref() else {
            return false;
        };
        let Some(col) = table.columns.get(column) else {
            return false;
        };
        if table.rows.get(row).is_none() {
            return false;
        }
        !col.read_only && col.root == PropertyRoot::Note
    }

    /// Checkbox toggle for a boolean note-property cell: returns the new source for the target
    /// note, recording the edit in the journal.
    pub fn toggle_note_checkbox(
        &mut self,
        note_path: &str,
        note_source: &str,
        property: &str,
        checked: bool,
    ) -> Result<String, String> {
        let (next, edit) = apply_property_bool_edit(
            note_source,
            note_path,
            property,
            if checked { "true" } else { "false" },
        )?;
        self.journal.record(edit);
        Ok(next)
    }

    /// Apply a table/cell note-property edit with conflict-sensitive journal recording.
    pub fn edit_note_property(
        &mut self,
        note_path: &str,
        note_source: &str,
        property: &str,
        value: &str,
    ) -> Result<String, String> {
        let (next, edit) = apply_property_edit(note_source, note_path, property, value)?;
        self.journal.record(edit);
        Ok(next)
    }

    /// Move a kanban card to a target column, recording a note-property edit in the journal.
    /// For a `file.folder` grouping this returns the target vault path; disabled groupings refuse.
    pub fn move_kanban_card(
        &mut self,
        group_property: &str,
        target_column: &str,
        note_path: &str,
        note_source: &str,
    ) -> Result<String, String> {
        let (kind, blocked) = regolith_markdown_base::kanban_move_for(group_property);
        match kind {
            regolith_markdown_base::KanbanMove::NoteProperty(key) => {
                if target_column.trim().is_empty() || target_column.eq_ignore_ascii_case("none") {
                    let cleaned = property_key(&key);
                    if frontmatter_hits(note_source)
                        .iter()
                        .any(|hit| hit.key == cleaned)
                    {
                        let (next, edit) =
                            remove_property_with_style(note_source, note_path, &key)?;
                        self.journal.record(edit);
                        Ok(next)
                    } else {
                        Ok(note_source.to_string())
                    }
                } else {
                    let (next, edit) = apply_property_with_style(
                        note_source,
                        note_path,
                        &key,
                        target_column,
                        false,
                    )?;
                    self.journal.record(edit);
                    Ok(next)
                }
            }
            regolith_markdown_base::KanbanMove::Folder => {
                kanban_move_note(group_property, target_column, note_path, note_source)
            }
            regolith_markdown_base::KanbanMove::Disabled => {
                Err(blocked
                    .unwrap_or_else(|| "cards cannot be moved for this grouping".to_string()))
            }
        }
    }

    /// Undo the last recorded note-property edit against `note_source`, verifying the note has not
    /// changed since the edit was made.
    pub fn undo_note_property(&mut self, note_source: &str) -> Result<String, String> {
        self.journal.undo(note_source).map(|(source, _)| source)
    }

    /// Redo the last undone note-property edit.
    pub fn redo_note_property(&mut self, note_source: &str) -> Result<String, String> {
        self.journal.redo(note_source).map(|(source, _)| source)
    }

    /// The table's per-column widths from the selected view model.
    pub fn table_column_width(&self, key: &str) -> Option<f64> {
        let ViewSurface::Table(table) = self.surface.as_ref()? else {
            return None;
        };
        table.column_widths.get(key).copied()
    }

    /// The label of the column the selected kanban card sits in, if any.
    pub fn selected_column_value(&self) -> Option<String> {
        self.selected_card_column.clone()
    }

    /// True when the active surface is a table/cards/list/kanban that can be drawn.
    pub fn surface_kind(&self) -> Option<&'static str> {
        self.surface.as_ref().map(|surface| match surface {
            ViewSurface::Table(_) => "table",
            ViewSurface::Cards(_) => "cards",
            ViewSurface::List(_) => "list",
            ViewSurface::Kanban(_) => "kanban",
            ViewSurface::Unsupported { .. } => "unsupported",
        })
    }
}

fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut touched = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            touched = true;
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => {
                in_quotes = true;
                touched = true;
            }
            '\t' => {
                row.push(std::mem::take(&mut field));
                touched = true;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                touched = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                touched = false;
            }
            _ => {
                field.push(ch);
                touched = true;
            }
        }
    }
    if touched || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.into_iter()
        .filter(|r| !(r.len() == 1 && r[0].is_empty()))
        .collect()
}

fn action_label(action: &EditAction) -> &'static str {
    match action {
        EditAction::SetDisplayName { .. } => "display name",
        EditAction::SetFormula { .. } => "formula",
        EditAction::SetSummary { .. } => "summary",
        EditAction::SetViewName { .. } => "view name",
        EditAction::SetViewType { .. } => "view type",
        EditAction::AddView { .. } => "add view",
        EditAction::RemoveView { .. } => "remove view",
        EditAction::MoveView { .. } => "move view",
        EditAction::SetViewOrder { .. } => "order",
        EditAction::SetViewSort { .. } => "sort",
        EditAction::SetViewGroupBy { .. } => "group",
        EditAction::SetViewGroupOrder { .. } => "group order",
        EditAction::SetViewLimit { .. } => "limit",
        EditAction::SetViewSummary { .. } => "view summary",
        EditAction::SetViewOption { .. } => "view option",
        EditAction::SetFilter { .. } => "filter",
        EditAction::AddFilterRow { .. } => "filter row",
        EditAction::SetFilterRow { .. } => "filter row",
        EditAction::RemoveFilterRow { .. } => "filter row",
        EditAction::MoveFilterRow { .. } => "filter row",
        EditAction::SetColumnSize { .. } => "column size",
    }
}

// ---- verified frontmatter property edits -------------------------------------------------------

/// An exact frontmatter value range and the key it belongs to.
struct FrontmatterHit {
    key: String,
    /// Whole line range (including its line break) for removal/undo.
    line: Range<usize>,
    range: Range<usize>,
    raw: String,
}

fn frontmatter_hits(text: &str) -> Vec<FrontmatterHit> {
    let mut out = Vec::new();
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return out;
    };
    let first_body = first.trim_end_matches(['\n', '\r']);
    if first_body.trim_start_matches('\u{feff}') != "---" {
        return out;
    }
    let mut at = first.len();
    for line in lines {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.trim_end() == "---" || body.trim_end() == "..." {
            return out;
        }
        let indented = body.starts_with([' ', '\t']) || body == "-" || body.starts_with("- ");
        if !indented && !body.starts_with('#') {
            if let Some((key, _value)) = body.split_once(':') {
                let key = key.trim().trim_matches(['"', '\'']).to_string();
                let colon = body.find(':').unwrap_or(0);
                let after = &body[colon + 1..];
                let lead = after.len() - after.trim_start().len();
                let vstart = at + colon + 1 + lead;
                let vend = at + body.len();
                out.push(FrontmatterHit {
                    key,
                    line: at..at + line.len(),
                    range: vstart.min(vend)..vend,
                    raw: if vstart <= vend {
                        body[(colon + 1 + lead).min(body.len())..].to_string()
                    } else {
                        String::new()
                    },
                });
            }
        }
        at += line.len();
    }
    Vec::new()
}

/// Format a YAML scalar string for frontmatter, preserving plain style when safe.
fn yaml_scalar_for_edit(value: &str, existing_raw: Option<&str>, force_plain: bool) -> String {
    let plain_safe = !value.is_empty()
        && value.trim() == value
        && !value.contains([
            '\n', '\r', '\t', ':', '#', '[', ']', '{', '}', ',', '&', '*', '!', '|', '>', '\'',
            '"', '\\',
        ])
        && !value.starts_with(['-', '?'])
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off"
        );
    let numeric_or_date = value.parse::<f64>().is_ok()
        || (value.len() >= 8
            && value.as_bytes()[0..4].iter().all(u8::is_ascii_digit)
            && value.contains('-'));
    if force_plain {
        return value.to_string();
    }
    // Keep an existing plain string plain when the new value is plain-safe and not number-like.
    let existing_plain = existing_raw
        .map(|raw| {
            let raw = raw.trim();
            !(raw.starts_with(['"', '\'']) || raw.starts_with(['[', '{', '|', '>']))
        })
        .unwrap_or(true);
    if plain_safe && !numeric_or_date && existing_plain {
        return value.to_string();
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn property_key(property: &str) -> &str {
    property
        .trim()
        .strip_prefix("note.")
        .or_else(|| property.trim().strip_prefix("this."))
        .unwrap_or(property.trim())
}

fn apply_property_with_style(
    note_source: &str,
    note_path: &str,
    property: &str,
    value: &str,
    force_plain: bool,
) -> Result<(String, NotePropertyEdit), String> {
    let key = property_key(property);
    if key.is_empty() {
        return Err("property name is empty".to_string());
    }
    let hit = frontmatter_hits(note_source)
        .into_iter()
        .find(|h| h.key == key);
    let before_hash = fnv1a(note_source);
    let (next, range, before, after) = match hit {
        Some(hit) => {
            let value_text = yaml_scalar_for_edit(value, Some(&hit.raw), force_plain);
            let before = note_source[hit.range.clone()].to_string();
            let next = replace_checked(note_source, hit.range.clone(), &value_text)?;
            (next, hit.range, before, value_text)
        }
        None => {
            let value_text = yaml_scalar_for_edit(value, None, force_plain);
            let names: Vec<String> = frontmatter_hits(note_source)
                .into_iter()
                .map(|h| h.key)
                .collect();
            let typed = format!("{key}: {value_text}");
            let (at, line) = crate::propvalue::addition(note_source, &names, &typed)
                .map_err(|reason| reason.to_string())?;
            let next = replace_checked(note_source, at..at, &line)?;
            // The edit is a pure insertion at `at` in the before source; `after` carries the
            // inserted line/block so undo removes exactly those bytes.
            let range = at..at;
            (next, range, String::new(), line)
        }
    };
    let edit = NotePropertyEdit {
        path: note_path.to_string(),
        property: key.to_string(),
        range,
        before,
        after,
        before_hash,
        after_hash: fnv1a(&next),
    };
    Ok((next, edit))
}

/// Apply a verified string note-property edit, replacing only the value bytes (or inserting the
/// new line inside the existing frontmatter fence). Comments and other keys are untouched.
pub fn apply_property_edit(
    note_source: &str,
    note_path: &str,
    property: &str,
    value: &str,
) -> Result<(String, NotePropertyEdit), String> {
    apply_property_with_style(note_source, note_path, property, value, false)
}

/// Apply a verified boolean edit (used by table checkbox cells), writing YAML `true`/`false`.
pub fn apply_property_bool_edit(
    note_source: &str,
    note_path: &str,
    property: &str,
    value: &str,
) -> Result<(String, NotePropertyEdit), String> {
    apply_property_with_style(note_source, note_path, property, value, true)
}

/// Remove one frontmatter property line (with its line ending), preserving all other bytes.
pub fn apply_property_removal(
    note_source: &str,
    note_path: &str,
    property: &str,
) -> Result<(String, NotePropertyEdit), String> {
    remove_property_with_style(note_source, note_path, property)
}

fn remove_property_with_style(
    note_source: &str,
    note_path: &str,
    property: &str,
) -> Result<(String, NotePropertyEdit), String> {
    let key = property_key(property);
    if key.is_empty() {
        return Err("property name is empty".to_string());
    }
    let hit = frontmatter_hits(note_source)
        .into_iter()
        .find(|h| h.key == key)
        .ok_or_else(|| format!("property `{key}` is not set"))?;
    let before_hash = fnv1a(note_source);
    let before = note_source[hit.line.clone()].to_string();
    let next = replace_checked(note_source, hit.line.clone(), "")?;
    let edit = NotePropertyEdit {
        path: note_path.to_string(),
        property: key.to_string(),
        range: hit.line,
        before,
        after: String::new(),
        before_hash,
        after_hash: fnv1a(&next),
    };
    Ok((next, edit))
}

/// Build note text with YAML frontmatter from ordered `(property, value)` pairs.
pub fn note_text_with_properties(properties: &[(&str, &str)], body: &str) -> String {
    if properties.is_empty() {
        return body.to_string();
    }
    let mut out = String::from("---\n");
    for (key, value) in properties {
        let formatted = yaml_scalar_for_edit(value, None, false);
        out.push_str(key);
        out.push_str(": ");
        out.push_str(&formatted);
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    out
}

// ---- embeds, inline blocks, creation -----------------------------------------------------------

/// A parsed standalone `![[...]]` embed target.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedBaseEmbed {
    pub target: String,
    pub fragment: Option<String>,
    pub width: Option<f32>,
    pub height: Option<f32>,
}

fn size_component(text: &str) -> Option<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// Parse `Board.base#View|480x320` (the same `#fragment` and `|WxH` syntax as other embeds).
pub fn parse_base_embed(inner: &str) -> ParsedBaseEmbed {
    let (left, size) = match inner.split_once('|') {
        Some((left, right)) => (left, Some(right.trim())),
        None => (inner, None),
    };
    let (target, fragment) = match left.split_once('#') {
        Some((path, frag)) => (path, Some(frag.trim().to_string())),
        None => (left, None),
    };
    let (width, height) = match size {
        None | Some("") => (None, None),
        Some(text) => match text.split_once('x') {
            Some((w, h)) => (size_component(w), size_component(h)),
            None => (size_component(text), None),
        },
    };
    ParsedBaseEmbed {
        target: target.trim().to_string(),
        fragment,
        width,
        height,
    }
}

/// Whether an embed target names a `.base` file (case-insensitive).
pub fn is_base_path(path: &str) -> bool {
    path.trim()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("base"))
}

/// Find the one vault `.base` file an embed target names: exact (case-insensitive) path first,
/// else a unique case-insensitive file name. `None` when missing or ambiguous.
pub fn find_base_file(files: &[VaultPath], target: &str) -> Option<VaultPath> {
    let wanted = target.trim().trim_start_matches('/');
    if let Some(found) = files
        .iter()
        .find(|f| f.as_str().eq_ignore_ascii_case(wanted) && is_base_path(f.as_str()))
    {
        return Some(found.clone());
    }
    if wanted.contains('/') {
        return None;
    }
    let matches: Vec<&VaultPath> = files
        .iter()
        .filter(|f| is_base_path(f.as_str()) && f.file_name().eq_ignore_ascii_case(wanted))
        .collect();
    match matches.as_slice() {
        [only] => Some((*only).clone()),
        _ => None,
    }
}

/// The markdown line that embeds a base (`![[Name.base]]`).
pub fn base_embed_markdown(name: &str) -> String {
    let clean = name.trim().trim_start_matches("[[");
    let clean = clean.trim_end_matches("]]").trim();
    let file = if is_base_path(clean) {
        clean.to_string()
    } else {
        format!("{clean}.base")
    };
    format!("![[{file}]]")
}

/// The inline `base` fenced block for a source string.
pub fn inline_base_fence(source: &str) -> String {
    let trimmed = source.trim_end_matches('\n');
    format!("```base\n{trimmed}\n```")
}

/// A collision-free `.base` file name beside the vault root or in `folder`.
pub fn collision_free_base_name(folder: &str, taken: impl Fn(&str) -> bool) -> String {
    let prefix = if folder.trim_matches('/').is_empty() {
        String::new()
    } else {
        format!("{}/", folder.trim_matches('/'))
    };
    for n in 1..=10_000 {
        let name = if n == 1 {
            format!("{prefix}Untitled.base")
        } else {
            format!("{prefix}Untitled {n}.base")
        };
        if !taken(&name) {
            return name;
        }
    }
    format!("{prefix}Untitled.base")
}

/// A collision-free duplicate name for a `.base` file, beside the original (`Board copy.base`,
/// `Board copy 2.base`, ...). The original path does not need to be a `.base` file to be copied.
pub fn duplicate_base_name(path: &str, taken: impl Fn(&str) -> bool) -> String {
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name),
        None => (String::new(), path),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    for n in 1..=10_000 {
        let candidate = match n {
            1 => format!("{folder}{stem} copy{ext}"),
            n => format!("{folder}{stem} copy {n}{ext}"),
        };
        if !taken(&candidate) {
            return candidate;
        }
    }
    format!("{folder}{stem} copy{ext}")
}

/// The collision-free path of a new note in `folder`, used by a base's New note action.
pub fn collision_free_note_name(folder: &str, taken: impl Fn(&str) -> bool) -> String {
    let prefix = if folder.trim_matches('/').is_empty() {
        String::new()
    } else {
        format!("{}/", folder.trim_matches('/'))
    };
    for n in 1..=10_000 {
        let name = if n == 1 {
            format!("{prefix}Untitled.md")
        } else {
            format!("{prefix}Untitled {n}.md")
        };
        if !taken(&name) {
            return name;
        }
    }
    format!("{prefix}Untitled.md")
}

/// The `this` file path for an embedded base: the containing note, or the base file in a tab.
pub fn embed_this_path(containing_note: &str) -> String {
    containing_note.to_string()
}

/// Build an in-memory dataset from note records, for previews and tests.
pub fn memory_from_notes(version: u64, notes: &[(&str, &str)]) -> MemoryData {
    use regolith_markdown_base::{FileCategory, FileRecord};
    let mut files = Vec::new();
    for (path, source) in notes {
        let mut record = FileRecord::new(*path, FileCategory::Note);
        record.size = source.len() as u64;
        record.properties = parse_frontmatter_properties(source);
        files.push(record);
    }
    let mut data = MemoryData::new(version, files);
    data.compute_backlinks();
    data
}

/// Frontmatter properties of a note as typed `PropertyValue`s, using the workspace scanner's
/// parser so Base evaluation sees the same values the index does.
pub fn parse_frontmatter_properties(
    source: &str,
) -> Vec<(String, regolith_markdown_syntax::PropertyValue)> {
    let scan = regolith_markdown_syntax::scan(source);
    scan.frontmatter
        .into_iter()
        .flat_map(|frontmatter| frontmatter.properties)
        .map(|p| (p.key, p.value))
        .collect()
}

/// Apply a Kanban card move to a note source: set the grouped note property, or report the
/// target folder for `file.folder`. Disabled groupings return the reason.
pub fn kanban_move_note(
    group_property: &str,
    target_column: &str,
    note_path: &str,
    note_source: &str,
) -> Result<String, String> {
    let (kind, blocked) = regolith_markdown_base::kanban_move_for(group_property);
    match kind {
        regolith_markdown_base::KanbanMove::NoteProperty(key) => {
            if target_column.trim().is_empty() || target_column.eq_ignore_ascii_case("none") {
                let cleaned = property_key(&key);
                if frontmatter_hits(note_source)
                    .iter()
                    .any(|hit| hit.key == cleaned)
                {
                    remove_property_with_style(note_source, note_path, &key)
                        .map(|(source, _)| source)
                } else {
                    Ok(note_source.to_string())
                }
            } else {
                apply_property_with_style(note_source, note_path, &key, target_column, false)
                    .map(|(source, _)| source)
            }
        }
        regolith_markdown_base::KanbanMove::Folder => {
            let folder = target_column.trim().trim_matches('/');
            let name = note_path.rsplit('/').next().unwrap_or(note_path);
            if folder.is_empty() || folder.eq_ignore_ascii_case("none") {
                Ok(name.to_string())
            } else {
                Ok(format!("{folder}/{name}"))
            }
        }
        regolith_markdown_base::KanbanMove::Disabled => {
            Err(blocked.unwrap_or_else(|| "cards cannot be moved for this grouping".to_string()))
        }
    }
}

/// Extract the properties a new note created from a grouped view/column should carry.
pub fn new_note_properties_for_view(
    view: &BaseView,
    explicit: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(group) = &view.group_by {
        let property = group.property.trim();
        let key = if let Some(key) = property.strip_prefix("note.") {
            Some(key)
        } else if property.starts_with("file.")
            || property.starts_with("formula.")
            || property.starts_with("this.")
            || property == "this"
        {
            None
        } else {
            Some(property)
        };
        if let Some(key) = key
            && !key.is_empty()
        {
            out.insert(key.to_string(), String::new());
        }
    }
    for (k, v) in explicit {
        out.insert(property_key(k).to_string(), (*v).to_string());
    }
    out
}

/// Summarise a result's diagnostic status for the UI/logging layer.
pub fn result_status(result: &BaseResult) -> String {
    if let Some(reason) = result.status_message() {
        return reason;
    }
    if let Some(notice) = &result.notice {
        return notice.clone();
    }
    format!(
        "{} row{} ({} matched)",
        result.visible_count,
        if result.visible_count == 1 { "" } else { "s" },
        result.total_matched
    )
}

/// Format a cell for display, appending error markers without panicking.
pub fn cell_display(cell: &Cell) -> String {
    if let Some(error) = &cell.error {
        return format!("#ERROR: {error}");
    }
    match &cell.value {
        Value::Html(html) => {
            // The UI sanitizes HTML before drawing; plain display strips tags.
            let mut out = String::new();
            let mut in_tag = false;
            for ch in html.chars() {
                match ch {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    _ if !in_tag => out.push(ch),
                    _ => {}
                }
            }
            out
        }
        other => regolith_markdown_base::display_text(other),
    }
}
