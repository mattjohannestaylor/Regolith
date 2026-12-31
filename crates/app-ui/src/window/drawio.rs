//! The native draw.io editor pane, its tab lifecycle and its board gestures.
//!
//! The engine lives in `regolith-markdown-drawio`; the pure tab state is `crate::drawiotab`.
//! This module owns the GPUI side: opening/saving through the session, the toolbar, page tabs,
//! SVG page preview, selection/hit-testing overlay, move/resize/marquee gestures, inline label
//! and raw style editing, export and the conflict/status rules shared with Canvas and notes.

use super::*;
use crate::drawiotab::{
    DrawioCellKind, DrawioEditorKind, DrawioGeometryField, DrawioInspector, DrawioLayer,
    DrawioSavePlan, DrawioTab, drawio_input_placeholder,
};
use regolith_markdown_drawio::geometry::connection_handles;
use regolith_markdown_drawio::model::{DrawioDocument, absolute_rect_of};
use regolith_markdown_drawio::ops::parent_relative_rect;
use regolith_markdown_drawio::routing::point_along;
use regolith_markdown_drawio::{EdgeEnd, Edit, PALETTE, Rect, ZDirection};

/// A drag, resize, marquee or pan gesture on the draw.io board.
#[derive(Clone, Debug)]
pub(super) enum DrawioGesture {
    Move {
        ids: Vec<String>,
        start: (f64, f64),
        current: (f64, f64),
    },
    Resize {
        id: String,
        start_rect: Rect,
        start: (f64, f64),
        current: (f64, f64),
    },
    Marquee {
        start: (f64, f64),
        current: (f64, f64),
        additive: bool,
    },
    Pan {
        last: (f32, f32),
    },
    Connect {
        source: String,
        start: (f64, f64),
        current: (f64, f64),
    },
    Waypoint {
        edge: String,
        index: usize,
        current: (f64, f64),
    },
    EdgeEnd {
        edge: String,
        end: EdgeEnd,
        current: (f64, f64),
    },
}

impl RootView {
    pub(super) fn open_drawio_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == TabView::Drawio
                    && self
                        .drawio_of(&tab.payload)
                        .is_some_and(|state| state.path.is_none() && state.inline.is_none())
            })
            .map(|tab| tab.id);
        if let Some(existing) = existing {
            self.switch_tab(existing, window, cx);
            return;
        }
        let doc = match DrawioDocument::parse(EXAMPLE_DRAWIO.as_bytes()) {
            Ok(doc) => doc,
            Err(error) => {
                self.log.event(
                    "diagram",
                    &format!("could not open the draw.io example: {error}"),
                );
                return;
            }
        };
        let tab = DrawioTab::new(None, doc);
        self.open_drawio_tab(tab, window, cx);
        self.log.event("diagram", "opened the draw.io editor");
    }

    pub(super) fn open_drawio_file(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_id = self.tabs.active().map(|tab| tab.id);
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == TabView::Drawio
                    && (if Some(tab.id) == active_id {
                        self.drawio.as_ref()
                    } else {
                        tab.payload.drawio.as_ref()
                    })
                    .and_then(|state| state.path.as_ref().map(|p| p.as_str()))
                        == Some(path.as_str())
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            if Some(id) != active_id {
                self.switch_tab(id, window, cx);
            }
            self.log
                .event("diagram", "focused the existing draw.io editor");
            return;
        }
        let name = path.file_name().to_string();
        let bytes = match self.with_session(|session| session.read_file(path)) {
            Some(Ok(file)) => file.bytes,
            Some(Err(error)) => {
                self.log.event(
                    "diagram",
                    &format!("could not open {}: {error:?}", path.as_str()),
                );
                self.status = format!("Could not open {name}: {error:?}");
                cx.notify();
                return;
            }
            None => {
                self.log.event(
                    "diagram",
                    &format!("could not open {}: no vault is open", path.as_str()),
                );
                self.status = format!("Could not open {name}: no vault is open");
                cx.notify();
                return;
            }
        };
        let tab = match DrawioTab::from_bytes(path.clone(), &bytes) {
            Ok(tab) => tab,
            Err(error) => {
                self.log.event(
                    "diagram",
                    &format!("could not open {}: {error}", path.as_str()),
                );
                self.status = format!("Could not open {name}: {error}");
                cx.notify();
                return;
            }
        };
        self.open_drawio_tab(tab, window, cx);
        self.log.event(
            "diagram",
            &format!("opened the draw.io editor {}", path.as_str()),
        );
    }

    pub(super) fn open_drawio_tab(
        &mut self,
        tab: DrawioTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        self.tabs.open(NoteTab {
            open: None,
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
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            diagram_source_input: None,
            diagram_property_input: None,
            trail: Default::default(),
            view: TabView::Drawio,
            collapsed: BTreeSet::new(),
        });
        self.drawio_input = None;
        self.drawio_gesture = None;
        self.drawio_palette_open = false;
        self.drawio = Some(tab);
        self.status = self.msg("drawio.ready");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The draw.io tab of a tab payload: the active one lives on the window, stashed ones here.
    pub(super) fn drawio_of<'a>(&'a self, tab: &'a NoteTab) -> Option<&'a DrawioTab> {
        match self.tabs.active() {
            Some(active) if std::ptr::eq(&active.payload, tab) => self.drawio.as_ref(),
            _ => tab.drawio.as_ref(),
        }
    }

    // ---- save, conflict, autosave ---------------------------------------

    pub(super) fn save_drawio(&mut self, cx: &mut Context<Self>) {
        if !self.save_is_automatic {
            let _ = self.drawio_commit_editor(cx);
        }
        let Some(mut state) = self.drawio.take() else {
            self.log
                .event("drawio", "nothing to save: no drawing is open");
            return;
        };
        let _ = self.save_drawio_state(&mut state, cx);
        self.drawio = Some(state);
    }

    /// Write one drawing through the session's atomic document path and report what happened.
    /// The decision is the tab's `save_plan`, so a changed file on disk is refused and kept dirty.
    pub(super) fn save_drawio_state(
        &mut self,
        state: &mut DrawioTab,
        cx: &mut Context<Self>,
    ) -> bool {
        let bytes = match state.serialize() {
            Ok(bytes) => bytes,
            Err(error) => {
                self.log.event(
                    "drawio",
                    &format!("could not serialize the drawing: {error}"),
                );
                state.mark_save_failed(error.to_string());
                self.status = format!("Could not save the drawing: {error}");
                cx.notify();
                return false;
            }
        };
        if let Some(target) = state.inline.clone() {
            if !state.is_dirty() {
                self.log.event(
                    "drawio",
                    "the inline drawing has no changes; nothing written",
                );
                return true;
            }
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(error) => {
                    let reason = format!("the drawing is not UTF-8 text ({error})");
                    self.log
                        .event("drawio", &format!("inline save failed: {reason}"));
                    self.status = format!("Could not save inline draw.io diagram: {reason}");
                    state.mark_save_failed(reason);
                    cx.notify();
                    return false;
                }
            };
            return match self.write_inline_diagram_source(&target, &text, "draw.io", cx) {
                Ok(()) => {
                    if let Some(bound) = state.inline.as_mut() {
                        bound.fence_source = text.clone();
                    }
                    state.mark_saved(text.as_bytes());
                    state.message =
                        format!("saved inline draw.io diagram into {}", target.note_path);
                    cx.notify();
                    true
                }
                Err(reason) => {
                    state.mark_save_failed(reason);
                    cx.notify();
                    false
                }
            };
        }
        let Some(path) = state.path.clone() else {
            if self.save_is_automatic {
                self.log
                    .event("drawio", "not written: the drawing has no file yet");
                cx.notify();
                return false;
            }
            return self.save_drawio_new(state, bytes, cx);
        };
        let name = path.file_name().to_string();
        let disk = match self.with_session(|session| session.read_file(&path)) {
            None => None,
            Some(Ok(file)) => Some(Ok(file.bytes)),
            Some(Err(error)) => Some(Err(format!("{error:?}"))),
        };
        match state.save_plan(disk) {
            DrawioSavePlan::NoFile => {
                self.log
                    .event("drawio", "not written: the drawing has no file yet");
                false
            }
            DrawioSavePlan::Clean => {
                self.log
                    .event("drawio", &format!("{name} has no changes; nothing written"));
                true
            }
            DrawioSavePlan::Conflict(reason) => {
                self.log.event(
                    "drawio",
                    &format!("conflict on {name}: {reason}; nothing written"),
                );
                self.status = self.msgf("status.conflict", &[("name", &name)]);
                cx.notify();
                false
            }
            DrawioSavePlan::Write(bytes) => self.write_drawio(state, &path, &name, &bytes, cx),
        }
    }

    /// A pathless new/example drawing gets a collision-free `.drawio` beside the vault root and
    /// binds the tab to it; an explicit Save never overwrites an existing file.
    fn save_drawio_new(
        &mut self,
        state: &mut DrawioTab,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(window_id) = self.window_id else {
            self.log
                .event("drawio", "not written: the window is not in a vault");
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return false;
        };
        let text = match String::from_utf8(bytes.clone()) {
            Ok(text) => text,
            Err(error) => {
                self.log
                    .event("drawio", &format!("not written: not UTF-8 text ({error})"));
                self.status = format!("Could not save the drawing: {error}");
                cx.notify();
                return false;
            }
        };
        let files = self.files.clone();
        let root = self.vault_root.clone();
        let name = crate::drawiotab::collision_free_drawio_name(|candidate| {
            files.iter().any(|p| p.as_str() == candidate) || root.join(candidate).exists()
        });
        let Ok(path) = VaultPath::new(&name) else {
            self.status = format!("Could not save the drawing: invalid name {name}");
            cx.notify();
            return false;
        };
        let opened = self.with_session(|session| session.new_note(window_id, &path, &text));
        match opened {
            Some(Ok(opened)) => {
                self.with_session(|session| {
                    let _ = session.close_view(opened.view, Some(UnsavedChoice::Discard));
                });
                state.bind_new_path(path.clone());
                state.mark_saved(&bytes);
                self.refresh_files();
                self.save_failures.remove(path.as_str());
                self.log.event("drawio", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
                self.sync_history_after_save(!self.save_is_automatic, cx);
                cx.notify();
                true
            }
            Some(Err(error)) => {
                let reason = self.failure_text(&error);
                self.log
                    .event("error", &format!("saving {name}: {error:?}"));
                state.mark_save_failed(reason.clone());
                self.save_failures
                    .insert(path.as_str().to_string(), reason.clone());
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                false
            }
            None => {
                self.status = self.msg("status.no_vault_open");
                cx.notify();
                false
            }
        }
    }

    fn write_drawio(
        &mut self,
        state: &mut DrawioTab,
        path: &VaultPath,
        name: &str,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(window_id) = self.window_id else {
            self.log
                .event("drawio", "not written: the window is not in a vault");
            self.status = format!("Could not save {name}: no vault is open");
            cx.notify();
            return false;
        };
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(error) => {
                self.status = format!("Could not save {name}: {error}");
                cx.notify();
                return false;
            }
        };
        let manual = !self.save_is_automatic;
        self.log.event(
            "drawio",
            &format!("save {} : dirty {}", path.as_str(), state.is_dirty()),
        );
        let outcome =
            self.with_session(|session| -> Result<(SaveResult, String), WorkspaceError> {
                let doc = session.open_document(path)?;
                let view = session.attach_view(window_id, doc)?;
                let len = session
                    .editor(doc)
                    .map(|editor| editor.text().len())
                    .unwrap_or(0);
                let transaction = regolith_markdown_editor_core::Transaction::single(
                    0..len,
                    text.as_str(),
                    Selection::caret(0),
                    regolith_markdown_editor_core::Origin::Command,
                );
                let result = match session.apply(view, transaction) {
                    Ok(_) => session.save(doc),
                    Err(error) => Err(error),
                };
                let written = session
                    .editor(doc)
                    .map(|editor| editor.text())
                    .unwrap_or_default();
                let _ = session.close_view(view, Some(UnsavedChoice::Discard));
                result.map(|result| (result, written))
            });
        match outcome {
            Some(Ok((
                SaveResult::Saved | SaveResult::Unchanged | SaveResult::SavedAfterMerge,
                written,
            ))) => {
                if written == text {
                    state.mark_saved(bytes);
                } else {
                    state.mark_saved(written.as_bytes());
                }
                self.save_failures.remove(path.as_str());
                self.log.event("drawio", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", name)]);
                self.sync_history_after_save(manual, cx);
                if self.graph.is_some() {
                    self.refresh_graph(cx);
                }
                cx.notify();
                true
            }
            Some(Ok((SaveResult::Conflict, _))) => {
                self.log
                    .event("drawio", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", name)]);
                cx.notify();
                false
            }
            other => {
                let reason = self.call_failure(&other);
                self.save_failures
                    .insert(path.as_str().to_string(), reason.clone());
                state.mark_save_failed(reason.clone());
                self.log.event(
                    "error",
                    &format!("saving {name}: {:?}", other.map(|r| r.map(|(r, _)| r))),
                );
                self.status =
                    self.msgf("status.save_failed", &[("name", name), ("reason", &reason)]);
                cx.notify();
                false
            }
        }
    }

    /// Save every dirty draw.io tab in both panes, for close and window-leave.
    pub(super) fn save_all_drawio(&mut self, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Drawio {
            self.save_drawio(cx);
        }
        for _ in 0..2 {
            let ids: Vec<TabId> = self
                .tabs
                .tabs()
                .iter()
                .filter(|tab| tab.payload.view == TabView::Drawio)
                .map(|tab| tab.id)
                .collect();
            for id in ids {
                let _ = self.save_tab(id, cx);
            }
            if let Some(other) = self.other.as_mut() {
                std::mem::swap(&mut self.tabs, &mut other.tabs);
            }
        }
    }

    // ---- edits -----------------------------------------------------------

    pub(super) fn drawio_apply(&mut self, edit: Edit, cx: &mut Context<Self>) -> bool {
        let outcome = self.drawio.as_mut().map(|tab| tab.apply(&edit));
        self.drawio_report(outcome, cx)
    }

    fn drawio_report(
        &mut self,
        outcome: Option<
            Result<regolith_markdown_drawio::EditResult, regolith_markdown_drawio::DrawioError>,
        >,
        cx: &mut Context<Self>,
    ) -> bool {
        match outcome {
            Some(Ok(result)) if result.changed => {
                let message = if result.description.is_empty() {
                    "edited drawing".to_string()
                } else {
                    result.description.clone()
                };
                self.log.event("drawio", &message);
                self.status = message;
                self.schedule_autosave(cx);
                cx.notify();
                true
            }
            Some(Ok(_)) => {
                cx.notify();
                false
            }
            Some(Err(error)) => {
                self.log.event("drawio", &format!("edit refused: {error}"));
                self.status = error.to_string();
                cx.notify();
                false
            }
            None => false,
        }
    }

    fn drawio_selected_ids(&self) -> Vec<String> {
        self.drawio
            .as_ref()
            .map(|tab| tab.selection.ids.clone())
            .unwrap_or_default()
    }

    fn drawio_selected_vertices(&self) -> Vec<String> {
        let Some(tab) = self.drawio.as_ref() else {
            return Vec::new();
        };
        let Some(graph) = tab.doc.page(tab.page).and_then(|p| p.graph.as_ref()) else {
            return Vec::new();
        };
        tab.selection
            .ids
            .iter()
            .filter_map(|id| {
                graph
                    .cell(id)
                    .filter(|cell| cell.is_vertex() && cell.parent() != "0")
                    .map(|cell| cell.id().to_string())
            })
            .collect()
    }

    fn drawio_page_centre(&self) -> (f64, f64) {
        let Some(tab) = self.drawio.as_ref() else {
            return (100.0, 100.0);
        };
        let (_, _, w, h) = self.drawio_board.get();
        if w > 1.0 && h > 1.0 {
            return tab.viewport.screen_to_page(w / 2.0, h / 2.0);
        }
        tab.content_bounds()
            .map(|rect| rect.centre())
            .unwrap_or((100.0, 100.0))
    }

    pub(super) fn drawio_add_shape_named(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(shape) = PALETTE.iter().find(|shape| shape.name == name) else {
            self.log
                .event("drawio", &format!("unknown palette shape {name}"));
            return;
        };
        let (cx_page, cy_page) = self.drawio_page_centre();
        let width = if shape.name == "text" { 100.0 } else { 120.0 };
        let height = if shape.name == "text" { 30.0 } else { 60.0 };
        let rect = Rect::new(cx_page - width / 2.0, cy_page - height / 2.0, width, height);
        let label = if shape.name == "text" {
            "Text"
        } else {
            shape.label
        };
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        let parent = self.drawio.as_ref().and_then(|tab| tab.active_layer_id());
        let edit = Edit::AddVertex {
            page,
            id: None,
            parent,
            style: shape.style.to_string(),
            value: label.to_string(),
            rect,
        };
        let outcome = self.drawio.as_mut().map(|tab| tab.apply(&edit));
        match outcome {
            Some(Ok(result)) if result.changed => {
                if let Some(id) = result.created.first()
                    && let Some(tab) = self.drawio.as_mut()
                {
                    tab.selection.select_one(id.clone());
                }
                let message = if result.description.is_empty() {
                    format!("added shape {name}")
                } else {
                    result.description.clone()
                };
                self.log.event("drawio", &message);
                self.status = message;
                self.schedule_autosave(cx);
                cx.notify();
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                self.log.event("drawio", &format!("edit refused: {error}"));
                self.status = error.to_string();
                cx.notify();
            }
            None => {}
        }
    }

    pub(super) fn drawio_add_shape_default(&mut self, cx: &mut Context<Self>) {
        self.drawio_add_shape_named("rectangle", cx);
    }

    pub(super) fn drawio_add_edge(&mut self, cx: &mut Context<Self>) {
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        let parent = self.drawio.as_ref().and_then(|tab| tab.active_layer_id());
        let vertices = self.drawio_selected_vertices();
        let (source, target) = if vertices.len() >= 2 {
            (Some(vertices[0].clone()), Some(vertices[1].clone()))
        } else if vertices.len() == 1 {
            let centre = self.drawio_page_centre();
            let edit = Edit::AddEdge {
                page,
                id: None,
                source: Some(vertices[0].clone()),
                target: None,
                source_point: None,
                target_point: Some((centre.0 + 140.0, centre.1)),
                parent: parent.clone(),
                style: String::new(),
                value: String::new(),
                waypoints: Vec::new(),
            };
            self.drawio_apply(edit, cx);
            return;
        } else {
            let centre = self.drawio_page_centre();
            let edit = Edit::AddEdge {
                page,
                id: None,
                source: None,
                target: None,
                source_point: Some((centre.0 - 70.0, centre.1)),
                target_point: Some((centre.0 + 70.0, centre.1)),
                parent: parent.clone(),
                style: String::new(),
                value: String::new(),
                waypoints: Vec::new(),
            };
            self.drawio_apply(edit, cx);
            return;
        };
        let edit = Edit::AddEdge {
            page,
            id: None,
            source,
            target,
            source_point: None,
            target_point: None,
            parent,
            style: String::new(),
            value: String::new(),
            waypoints: Vec::new(),
        };
        self.drawio_apply(edit, cx);
    }

    pub(super) fn drawio_delete_selected(&mut self, cx: &mut Context<Self>) {
        let ids = self.drawio_selected_ids();
        if ids.is_empty() {
            self.log
                .event("drawio", "delete refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        }
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        self.drawio_apply(Edit::DeleteCells { page, ids }, cx);
    }

    pub(super) fn drawio_delete_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        if self
            .drawio
            .as_ref()
            .is_some_and(|tab| tab.open_editor.is_some())
            || !self.focus.is_focused(window)
        {
            return;
        }
        self.drawio_delete_selected(cx);
    }

    pub(super) fn drawio_group(&mut self, cx: &mut Context<Self>) {
        let ids = self.drawio_selected_vertices();
        if ids.is_empty() {
            self.log
                .event("drawio", "group refused: nothing is selected");
            cx.notify();
            return;
        }
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        self.drawio_apply(
            Edit::Group {
                page,
                ids,
                id: None,
            },
            cx,
        );
    }

    pub(super) fn drawio_ungroup(&mut self, cx: &mut Context<Self>) {
        let ids = self.drawio_selected_vertices();
        let Some(id) = ids.first().cloned() else {
            self.log
                .event("drawio", "ungroup refused: nothing is selected");
            cx.notify();
            return;
        };
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        self.drawio_apply(Edit::Ungroup { page, id }, cx);
    }

    pub(super) fn drawio_reorder(&mut self, direction: ZDirection, cx: &mut Context<Self>) {
        let ids = self.drawio_selected_ids();
        if ids.is_empty() {
            self.log
                .event("drawio", "z-order refused: nothing is selected");
            cx.notify();
            return;
        }
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        self.drawio_apply(
            Edit::Reorder {
                page,
                ids,
                direction,
            },
            cx,
        );
    }

    // ---- layers, pages, inspector, waypoints ------------------------------

    fn drawio_select_layer(&mut self, id: String, cx: &mut Context<Self>) {
        let ok = self
            .drawio
            .as_mut()
            .is_some_and(|tab| tab.set_active_layer(&id));
        if ok {
            self.log.event("drawio", &format!("selected layer {id}"));
            self.status = self.msgf("drawio.layer_selected", &[("name", &id)]);
        }
        cx.notify();
    }

    fn drawio_add_layer(&mut self, cx: &mut Context<Self>) {
        let outcome = self.drawio.as_mut().map(|tab| tab.add_layer(""));
        self.drawio_report(outcome, cx);
    }

    fn drawio_open_layer_rename_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layer) = self.drawio.as_ref().and_then(|tab| tab.active_layer_id()) else {
            self.log
                .event("drawio", "layer rename refused: the page has no layer");
            cx.notify();
            return;
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.open_layer_name_editor(&layer);
        }
        self.log.event("drawio", "opened the layer name editor");
        self.drawio_begin_editor(window, cx);
    }

    fn drawio_delete_layer(&mut self, cx: &mut Context<Self>) {
        let Some((page, layer)) = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.active_layer_id().map(|layer| (tab.page, layer)))
        else {
            return;
        };
        self.drawio_apply(Edit::DeleteLayer { page, layer }, cx);
    }

    fn drawio_toggle_layer(&mut self, cx: &mut Context<Self>) {
        let Some((page, layer)) = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.active_layer_id().map(|layer| (tab.page, layer)))
        else {
            return;
        };
        let visible = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.layers().into_iter().find(|row| row.id == layer))
            .is_none_or(|row| row.visible);
        self.drawio_apply(
            Edit::SetLayerVisible {
                page,
                layer,
                visible: !visible,
            },
            cx,
        );
    }

    fn drawio_move_selection_to_layer(&mut self, cx: &mut Context<Self>) {
        let outcome = self
            .drawio
            .as_mut()
            .map(|tab| tab.move_selection_to_active_layer());
        self.drawio_report(outcome, cx);
    }

    fn drawio_page_duplicate(&mut self, cx: &mut Context<Self>) {
        let outcome = self.drawio.as_mut().map(|tab| tab.duplicate_page());
        self.drawio_report(outcome, cx);
    }

    fn drawio_open_geometry_editor(
        &mut self,
        field: DrawioGeometryField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.selection.ids.first().cloned())
        else {
            self.log
                .event("drawio", "geometry refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.open_geometry_editor(&id, field);
        }
        let field_name = match field {
            crate::drawiotab::DrawioGeometryField::X => "x",
            crate::drawiotab::DrawioGeometryField::Y => "y",
            crate::drawiotab::DrawioGeometryField::Width => "width",
            crate::drawiotab::DrawioGeometryField::Height => "height",
        };
        self.log.event(
            "drawio",
            &format!("opened the geometry editor {field_name}"),
        );
        self.drawio_begin_editor(window, cx);
    }

    fn drawio_open_style_property_editor(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ids) = self
            .drawio
            .as_ref()
            .map(|tab| tab.selection.ids.clone())
            .filter(|ids| !ids.is_empty())
        else {
            self.log
                .event("drawio", "property refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.open_style_property_editor(ids, key);
        }
        self.log
            .event("drawio", &format!("opened the property editor {key}"));
        self.drawio_begin_editor(window, cx);
    }

    fn drawio_toggle_style_property(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(ids) = self
            .drawio
            .as_ref()
            .map(|tab| tab.selection.ids.clone())
            .filter(|ids| !ids.is_empty())
        else {
            self.log
                .event("drawio", "property refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        };
        let on = self
            .drawio
            .as_ref()
            .and_then(|tab| {
                let cell = tab.doc.page(tab.page)?.graph.as_ref()?.cell(ids.first()?)?;
                Some(cell.style().is_on(key))
            })
            .unwrap_or(false);
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        self.drawio_apply(
            Edit::SetStyle {
                page,
                ids,
                key: key.to_string(),
                value: Some(if on { "0" } else { "1" }.to_string()),
            },
            cx,
        );
    }

    fn drawio_waypoint_add(&mut self, cx: &mut Context<Self>) {
        let Some(edge) = self.drawio.as_ref().and_then(|tab| tab.selected_edge()) else {
            self.log
                .event("drawio", "waypoint add refused: select an edge");
            self.status = self.msg("drawio.select_edge");
            cx.notify();
            return;
        };
        let midpoint = self.drawio.as_ref().and_then(|tab| {
            let route = tab.edge_route(&edge)?;
            (route.len() >= 2).then(|| point_along(&route, 0.5))
        });
        let Some(midpoint) = midpoint else {
            self.log
                .event("drawio", "waypoint add refused: the edge has no route");
            cx.notify();
            return;
        };
        let outcome = self
            .drawio
            .as_mut()
            .map(|tab| tab.add_waypoint_page(&edge, None, midpoint));
        self.drawio_report(outcome, cx);
    }

    fn drawio_waypoint_delete(&mut self, cx: &mut Context<Self>) {
        let Some((edge, count, selected)) = self.drawio.as_ref().and_then(|tab| {
            let edge = tab.selected_edge()?;
            let count = tab.edge_waypoints(&edge).len();
            Some((edge, count, tab.selected_waypoint))
        }) else {
            self.log
                .event("drawio", "waypoint delete refused: select an edge");
            self.status = self.msg("drawio.select_edge");
            cx.notify();
            return;
        };
        if count == 0 {
            self.log.event(
                "drawio",
                "waypoint delete refused: the edge has no waypoints",
            );
            self.status = self.msg("drawio.no_waypoints");
            cx.notify();
            return;
        }
        let index = selected.filter(|index| *index < count).unwrap_or(count - 1);
        let outcome = self
            .drawio
            .as_mut()
            .map(|tab| tab.delete_waypoint(&edge, index));
        self.drawio_report(outcome, cx);
    }

    fn drawio_waypoint_clear(&mut self, cx: &mut Context<Self>) {
        let Some(edge) = self.drawio.as_ref().and_then(|tab| tab.selected_edge()) else {
            self.log
                .event("drawio", "waypoint clear refused: select an edge");
            self.status = self.msg("drawio.select_edge");
            cx.notify();
            return;
        };
        let outcome = self.drawio.as_mut().map(|tab| tab.clear_waypoints(&edge));
        self.drawio_report(outcome, cx);
    }

    fn drawio_disconnect_edge(&mut self, source: bool, cx: &mut Context<Self>) {
        let Some((page, edge, source_id, target_id)) = self.drawio.as_ref().and_then(|tab| {
            let edge = tab.selected_edge()?;
            let cell = tab.doc.page(tab.page)?.graph.as_ref()?.cell(&edge)?;
            Some((
                tab.page,
                edge,
                cell.source().map(str::to_string),
                cell.target().map(str::to_string),
            ))
        }) else {
            self.log
                .event("drawio", "disconnect refused: select an edge");
            self.status = self.msg("drawio.select_edge");
            cx.notify();
            return;
        };
        let disconnect_log = if source {
            format!("disconnected source of edge {edge}")
        } else {
            format!("disconnected target of edge {edge}")
        };
        let edit = if source {
            Edit::ConnectEdge {
                page,
                edge,
                source: None,
                target: target_id,
            }
        } else {
            Edit::ConnectEdge {
                page,
                edge,
                source: source_id,
                target: None,
            }
        };
        if self.drawio_apply(edit, cx) {
            self.log.event("drawio", &disconnect_log);
        }
    }

    pub(super) fn drawio_nudge(&mut self, dx: f64, dy: f64, cx: &mut Context<Self>) {
        let ids = self.drawio_selected_ids();
        if ids.is_empty() {
            return;
        }
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        let edit = Edit::MoveCells { page, ids, dx, dy };
        let outcome = self.drawio.as_mut().map(|tab| tab.apply(&edit));
        if matches!(outcome, Some(Ok(result)) if result.changed) {
            self.log.event("drawio", &format!("nudged {dx} {dy}"));
            self.schedule_autosave(cx);
            cx.notify();
        }
    }

    pub(super) fn drawio_undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        if self
            .drawio
            .as_ref()
            .is_some_and(|tab| tab.open_editor.is_some())
        {
            let _ = self.drawio_commit_editor(cx);
        }
        let outcome = self
            .drawio
            .as_mut()
            .map(|tab| if redo { tab.redo() } else { tab.undo() });
        match outcome {
            Some(Some(description)) => {
                self.log
                    .event("drawio", if redo { "redo applied" } else { "undo applied" });
                self.status = description;
                self.drawio_gesture = None;
                self.schedule_autosave(cx);
                cx.notify();
            }
            Some(None) => {
                self.log.event(
                    "drawio",
                    if redo {
                        "nothing to redo"
                    } else {
                        "nothing to undo"
                    },
                );
                cx.notify();
            }
            None => {}
        }
    }

    // ---- zoom and viewport -------------------------------------------------

    pub(super) fn drawio_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        let (_, _, w, h) = self.drawio_board.get();
        let (cx_px, cy_px) = if w > 1.0 && h > 1.0 {
            (w / 2.0, h / 2.0)
        } else {
            (0.0, 0.0)
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.viewport.zoom_at(factor, cx_px, cy_px);
            tab.revision = tab.revision.wrapping_add(1);
            self.log.event(
                "drawio",
                &format!("zoom {:.0}%", tab.viewport.scale * 100.0),
            );
            cx.notify();
        }
    }

    pub(super) fn drawio_zoom_fit(&mut self, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        let (_, _, w, h) = self.drawio_board.get();
        let (w, h) = if w > 1.0 && h > 1.0 {
            (w, h)
        } else {
            (800.0, 600.0)
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.fit_to_window(w, h);
            self.log
                .event("drawio", &format!("fit {:.0}%", tab.viewport.scale * 100.0));
            cx.notify();
        }
    }

    // ---- inline labels, style and page names ------------------------------

    pub(super) fn drawio_begin_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.drawio.as_ref() else {
            return;
        };
        let Some(editor) = tab.open_editor.as_ref() else {
            return;
        };
        let placeholder = drawio_input_placeholder(&editor.kind, |id| self.msg(id));
        let draft = editor.draft.clone();
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        input.update(cx, |box_, cx| box_.set_text(&draft, cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Changed => {
                    let text = this
                        .drawio_input
                        .as_ref()
                        .map(|input| input.read(cx).text(cx))
                        .unwrap_or_default();
                    if let Some(editor) = this
                        .drawio
                        .as_mut()
                        .and_then(|tab| tab.open_editor.as_mut())
                    {
                        editor.draft = text;
                    }
                    cx.notify();
                }
                TextBoxEvent::Submit => {
                    let _ = this.drawio_commit_editor(cx);
                }
                TextBoxEvent::Cancel => {
                    if let Some(tab) = this.drawio.as_mut() {
                        tab.cancel_editor();
                    }
                    this.drawio_input = None;
                    this.drawio_refocus_root = true;
                    this.log.event("drawio", "edit cancelled");
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        input.update(cx, |box_, cx| box_.focus(window, cx));
        self.drawio_input = Some(input);
        self.drawio_refocus_root = false;
        cx.notify();
    }

    pub(super) fn drawio_edit_selected_label(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        let Some(tab) = self.drawio.as_ref() else {
            return;
        };
        let ids = tab.selection.ids.clone();
        let Some(id) = ids.first().cloned() else {
            self.log
                .event("drawio", "label edit refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        };
        let html = tab
            .doc
            .page(tab.page)
            .and_then(|p| p.graph.as_ref())
            .and_then(|g| g.cell(&id))
            .is_some_and(|cell| cell.style().is_on("html"));
        if let Some(tab) = self.drawio.as_mut() {
            tab.open_label_editor(ids, html);
        }
        self.log.event("drawio", &format!("editing label {id}"));
        self.drawio_begin_editor(window, cx);
    }

    pub(super) fn drawio_open_style_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Drawio, "edit style") {
            return;
        }
        let ids = self.drawio_selected_ids();
        if ids.is_empty() {
            self.log
                .event("drawio", "style refused: nothing is selected");
            self.status = self.msg("drawio.nothing_selected");
            cx.notify();
            return;
        }
        let Some(tab) = self.drawio.as_mut() else {
            return;
        };
        tab.open_style_editor(ids);
        self.log.event("drawio", "opened the style editor");
        self.drawio_begin_editor(window, cx);
    }

    pub(super) fn drawio_open_page_name_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.drawio.as_ref().map(|tab| tab.page) else {
            return;
        };
        if let Some(tab) = self.drawio.as_mut() {
            tab.open_page_name_editor(page);
        }
        self.log.event("drawio", "opened the page name editor");
        self.drawio_begin_editor(window, cx);
    }

    pub(super) fn drawio_commit_editor(&mut self, cx: &mut Context<Self>) -> Result<bool, String> {
        if self
            .drawio
            .as_ref()
            .is_none_or(|tab| tab.open_editor.is_none())
        {
            return Ok(false);
        }
        let input_text = self
            .drawio_input
            .take()
            .map(|input| input.read(cx).text(cx));
        let Some(tab) = self.drawio.as_mut() else {
            return Ok(false);
        };
        if let Some(text) = input_text
            && let Some(editor) = tab.open_editor.as_mut()
        {
            editor.draft = text;
        }
        let result = tab.commit_editor();
        let (outcome, message, error) = match result {
            Ok(changed) => (
                Ok(changed),
                if changed {
                    Some(tab.message.clone())
                } else {
                    None
                },
                None,
            ),
            Err(error) => (Err(error.to_string()), None, Some(error.to_string())),
        };
        if let Some(message) = message {
            self.log.event("drawio", &message);
            self.status = message;
            self.schedule_autosave(cx);
        }
        if let Some(error) = error {
            self.log.event("drawio", &format!("edit refused: {error}"));
            self.status = error;
        }
        self.drawio_refocus_root = true;
        cx.notify();
        outcome
    }

    pub(super) fn drawio_cancel_gesture(&mut self) -> bool {
        if self.drawio_gesture.take().is_some() {
            self.log.event("drawio", "gesture cancelled");
            true
        } else {
            false
        }
    }

    pub(super) fn drawio_cancel_editor(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let had = self
            .drawio
            .as_ref()
            .is_some_and(|tab| tab.open_editor.is_some());
        if !had {
            return false;
        }
        if let Some(tab) = self.drawio.as_mut() {
            tab.cancel_editor();
        }
        self.drawio_input = None;
        self.drawio_refocus_root = true;
        self.log.event("drawio", "edit cancelled");
        cx.notify();
        true
    }

    // ---- pages -------------------------------------------------------------

    fn drawio_select_page(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(tab) = self.drawio.as_mut() {
            tab.set_page(index);
            tab.cancel_editor();
        }
        self.drawio_input = None;
        self.drawio_gesture = None;
        self.log.event("drawio", &format!("page selected {index}"));
        cx.notify();
    }

    fn drawio_page_add(&mut self, cx: &mut Context<Self>) {
        let current = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        let edit = Edit::AddPage {
            id: None,
            name: None,
            after: Some(current),
        };
        let outcome = self.drawio.as_mut().map(|tab| tab.apply(&edit));
        match outcome {
            Some(Ok(result)) if result.changed => {
                let message = if result.description.is_empty() {
                    "added page".to_string()
                } else {
                    result.description.clone()
                };
                if let Some(tab) = self.drawio.as_mut() {
                    let next = (current + 1).min(tab.page_count().saturating_sub(1));
                    tab.set_page(next);
                }
                self.log.event("drawio", &message);
                self.status = message;
                self.schedule_autosave(cx);
                cx.notify();
            }
            Some(Err(error)) => {
                self.log.event("drawio", &format!("edit refused: {error}"));
                self.status = error.to_string();
                cx.notify();
            }
            _ => {}
        }
    }

    fn drawio_page_delete(&mut self, cx: &mut Context<Self>) {
        self.log.event("drawio", "page delete requested");
        let Some(tab) = self.drawio.as_ref() else {
            return;
        };
        let page = tab.page;
        if tab.page_count() <= 1 {
            self.log.event(
                "drawio",
                "delete page refused: the last page cannot be deleted",
            );
            self.status = self.msg("drawio.last_page");
            cx.notify();
            return;
        }
        let non_empty = tab
            .doc
            .page(page)
            .and_then(|p| p.graph.as_ref())
            .is_some_and(|graph| {
                graph
                    .cells()
                    .any(|cell| cell.id() != "0" && cell.parent() != "0" && cell.parent() != "")
            });
        if !non_empty {
            self.drawio_delete_page_confirmed(page, cx);
            return;
        }
        let page_name = tab
            .doc
            .page(page)
            .map(|p| p.name().to_string())
            .unwrap_or_default();
        self.prompt = Some(PromptState {
            title: self.msg("drawio.page_delete_title"),
            body: self.msg("drawio.page_delete_body"),
            items: vec![page_name],
            error: None,
            buttons: vec![
                (
                    self.msg("drawio.delete_page"),
                    Variant::Danger,
                    PromptAction::DeleteDrawioPage(page),
                ),
                (
                    self.msg("drawio.cancel"),
                    Variant::Secondary,
                    PromptAction::Dismiss,
                ),
            ],
            focus: cx.focus_handle(),
            focus_pending: true,
        });
        cx.notify();
    }

    pub(super) fn drawio_delete_page_confirmed(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Drawio {
            return;
        }
        let edit = Edit::DeletePage { page };
        let outcome = self.drawio.as_mut().map(|tab| tab.apply(&edit));
        match outcome {
            Some(Ok(result)) if result.changed => {
                if let Some(tab) = self.drawio.as_mut() {
                    let next = tab.page.min(tab.page_count().saturating_sub(1));
                    tab.set_page(next);
                }
                let message = result.description;
                self.log.event("drawio", &message);
                self.status = message;
                self.schedule_autosave(cx);
                cx.notify();
            }
            Some(Err(error)) => {
                self.log.event("drawio", &format!("edit refused: {error}"));
                self.status = error.to_string();
                cx.notify();
            }
            _ => {}
        }
    }

    // ---- export ------------------------------------------------------------

    pub(super) fn drawio_export_for(&mut self, kind: TabView, png: bool, cx: &mut Context<Self>) {
        if !self.surface_ready(kind, "export draw.io") {
            return;
        }
        self.drawio_export(png, cx);
    }

    pub(super) fn drawio_export(&mut self, png: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.drawio.as_ref() else {
            return;
        };
        let render = match tab.render_page() {
            Ok(render) => render,
            Err(error) => {
                self.log.event("drawio", &format!("export failed: {error}"));
                self.status = format!("Export failed: {error}");
                cx.notify();
                return;
            }
        };
        let bytes = if png {
            let scale = (1600.0 / render.width.max(1.0))
                .min(1200.0 / render.height.max(1.0))
                .clamp(0.25, 2.0);
            let width = (render.width * scale).ceil().clamp(1.0, 4096.0) as u32;
            let height = (render.height * scale).ceil().clamp(1.0, 4096.0) as u32;
            match tab.render_png(width, height) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.log.event("drawio", &format!("export failed: {error}"));
                    self.status = format!("Export failed: {error}");
                    cx.notify();
                    return;
                }
            }
        } else {
            render.svg.into_bytes()
        };
        let extension = if png { "png" } else { "svg" };
        let (dir, stem) = match tab.path.as_ref() {
            Some(path) => {
                let joined = self.vault_root.join(path.as_str());
                let dir = joined
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| self.vault_root.clone());
                (dir, path.stem().to_string())
            }
            None => (self.vault_root.clone(), "diagram".to_string()),
        };
        match crate::durable::write_beside(&dir, &stem, extension, &bytes) {
            Ok(path) => {
                let message = format!("exported {}", path.display());
                self.log.event("diagram", &message);
                self.status = message;
                cx.notify();
            }
            Err(error) => {
                let message = format!("export failed: {error}");
                self.log.event("diagram", &message);
                self.status = message;
                cx.notify();
            }
        }
    }

    // ---- rename path sync ---------------------------------------------------

    pub(super) fn sync_drawio_tab_paths(&mut self, from: &VaultPath, to: &VaultPath) {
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
        if let Some(state) = self.drawio.as_mut()
            && let Some(path) = state.path.as_ref()
            && let Some(next) = mapped(path, from, to)
        {
            state.sync_path(next);
        }
        for tab in self.tabs.tabs_mut() {
            if let Some(state) = tab.payload.drawio.as_mut()
                && let Some(path) = state.path.clone()
                && let Some(next) = mapped(&path, from, to)
            {
                state.sync_path(next);
            }
        }
        if let Some(other) = self.other.as_mut() {
            for tab in other.tabs.tabs_mut() {
                if let Some(state) = tab.payload.drawio.as_mut()
                    && let Some(path) = state.path.clone()
                    && let Some(next) = mapped(&path, from, to)
                {
                    state.sync_path(next);
                }
            }
        }
    }

    // ---- board gestures ----------------------------------------------------

    fn drawio_screen_to_page(&self, pointer: (f32, f32)) -> Option<(f64, f64)> {
        let tab = self.drawio.as_ref()?;
        let (ox, oy, w, h) = self.drawio_board.get();
        if w <= 1.0 || h <= 1.0 {
            return None;
        }
        tab_pointer_page(&tab.viewport, (ox, oy), pointer)
    }

    fn drawio_board_pan_start(&mut self, ev: &MouseDownEvent) {
        if self.drawio.is_none() {
            return;
        }
        let pointer = window_point(ev.position);
        self.drawio_gesture = Some(DrawioGesture::Pan { last: pointer });
    }

    fn drawio_board_press(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drawio.is_none() {
            return;
        }
        if self
            .drawio
            .as_ref()
            .is_some_and(|tab| tab.open_editor.is_some())
        {
            let _ = self.drawio_commit_editor(cx);
            return;
        }
        let Some(point) = self.drawio_screen_to_page(window_point(ev.position)) else {
            return;
        };
        let tolerance = {
            let scale = self
                .drawio
                .as_ref()
                .map(|tab| tab.viewport.scale.max(0.01))
                .unwrap_or(1.0);
            (8.0 / scale) as f64
        };
        let handle_press = (|| -> Option<(DrawioGesture, String)> {
            let tab = self.drawio.as_ref()?;
            let scale = tab.viewport.scale.max(0.01) as f64;
            let radius = 10.0 / scale;
            if tab.selection.ids.len() == 1 {
                let id = &tab.selection.ids[0];
                let graph = tab.doc.page(tab.page)?.graph.as_ref()?;
                let cell = graph.cell(id)?;
                if cell.is_vertex()
                    && let Some(rect) = absolute_rect_of(graph, id)
                    && connection_handles(rect, radius)
                        .iter()
                        .any(|(handle, _)| (handle.0 - point.0).hypot(handle.1 - point.1) <= radius)
                {
                    let source = id.to_string();
                    return Some((
                        DrawioGesture::Connect {
                            source: source.clone(),
                            start: point,
                            current: point,
                        },
                        format!("connect started {source}"),
                    ));
                }
            }
            let edge = tab.selected_edge()?;
            if let Some(route) = tab.edge_route(&edge)
                && route.len() >= 2
            {
                let first = route[0];
                let last = *route.last().expect("route has two points");
                if (first.0 - point.0).hypot(first.1 - point.1) <= radius {
                    return Some((
                        DrawioGesture::EdgeEnd {
                            edge,
                            end: EdgeEnd::Source,
                            current: point,
                        },
                        "endpoint drag started".to_string(),
                    ));
                }
                if (last.0 - point.0).hypot(last.1 - point.1) <= radius {
                    return Some((
                        DrawioGesture::EdgeEnd {
                            edge,
                            end: EdgeEnd::Target,
                            current: point,
                        },
                        "endpoint drag started".to_string(),
                    ));
                }
            }
            let waypoints = tab.edge_waypoints(&edge);
            if let Some((index, _)) = waypoints
                .iter()
                .enumerate()
                .find(|(_, p)| (p.0 - point.0).hypot(p.1 - point.1) <= radius)
            {
                return Some((
                    DrawioGesture::Waypoint {
                        edge,
                        index,
                        current: point,
                    },
                    "waypoint drag started".to_string(),
                ));
            }
            None
        })();
        if let Some((gesture, marker)) = handle_press {
            if let DrawioGesture::Waypoint { index, .. } = &gesture
                && let Some(tab) = self.drawio.as_mut()
            {
                tab.selected_waypoint = Some(*index);
            }
            self.drawio_gesture = Some(gesture);
            self.log.event("drawio", &marker);
            cx.notify();
            return;
        }
        if ev.click_count == 2 {
            let hit = self
                .drawio
                .as_ref()
                .and_then(|tab| tab.hit_test(point, tolerance));
            if let Some(id) = hit {
                if let Some(tab) = self.drawio.as_mut() {
                    tab.selection.select_one(id.clone());
                }
                self.drawio_edit_selected_label(window, cx);
            }
            return;
        }
        let shift = ev.modifiers.shift;
        let selected = self.drawio_selected_ids();
        if selected.len() == 1 {
            let bounds = self.drawio.as_ref().and_then(|tab| {
                let graph = tab.doc.page(tab.page)?.graph.as_ref()?;
                if graph.cell(&selected[0]).is_some_and(|cell| cell.is_edge()) {
                    return None;
                }
                tab.selection_bounds()
            });
            if let Some(bounds) = bounds {
                let corner = (bounds.x + bounds.width, bounds.y + bounds.height);
                let scale = self
                    .drawio
                    .as_ref()
                    .map(|tab| tab.viewport.scale.max(0.01) as f64)
                    .unwrap_or(1.0);
                if (corner.0 - point.0).abs() <= 8.0 / scale
                    && (corner.1 - point.1).abs() <= 8.0 / scale
                {
                    let id = selected[0].clone();
                    let start_rect = self.drawio.as_ref().and_then(|tab| {
                        tab.doc
                            .page(tab.page)
                            .and_then(|p| p.graph.as_ref())
                            .and_then(|g| absolute_rect_of(g, &id))
                    });
                    if let Some(start_rect) = start_rect {
                        self.drawio_gesture = Some(DrawioGesture::Resize {
                            id,
                            start_rect,
                            start: point,
                            current: point,
                        });
                        cx.notify();
                        return;
                    }
                }
            }
        }
        let hit = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.hit_test(point, tolerance));
        match hit {
            Some(id) => {
                if let Some(tab) = self.drawio.as_mut() {
                    if shift {
                        tab.selection.toggle(&id);
                    } else {
                        tab.selection.select_one(id.clone());
                    }
                    tab.selected_waypoint = None;
                }
                self.log.event("drawio", &format!("selected {id}"));
                let ids = self.drawio_selected_vertices();
                if !ids.is_empty() && !shift {
                    self.drawio_gesture = Some(DrawioGesture::Move {
                        ids,
                        start: point,
                        current: point,
                    });
                }
                cx.notify();
            }
            None => {
                if !shift && let Some(tab) = self.drawio.as_mut() {
                    tab.selection.clear();
                    tab.selected_waypoint = None;
                }
                self.drawio_gesture = Some(DrawioGesture::Marquee {
                    start: point,
                    current: point,
                    additive: shift,
                });
                cx.notify();
            }
        }
    }

    fn drawio_board_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(gesture) = self.drawio_gesture.clone() else {
            return;
        };
        match gesture {
            DrawioGesture::Pan { .. } => {
                let pointer = window_point(ev.position);
                if let Some(DrawioGesture::Pan { last }) = self.drawio_gesture.as_mut() {
                    let dx = pointer.0 - last.0;
                    let dy = pointer.1 - last.1;
                    *last = pointer;
                    if let Some(tab) = self.drawio.as_mut() {
                        tab.viewport.pan_by(dx, dy);
                        tab.revision = tab.revision.wrapping_add(1);
                    }
                    cx.notify();
                }
            }
            DrawioGesture::Move { .. }
            | DrawioGesture::Resize { .. }
            | DrawioGesture::Marquee { .. }
            | DrawioGesture::Connect { .. }
            | DrawioGesture::Waypoint { .. }
            | DrawioGesture::EdgeEnd { .. } => {
                let Some(point) = self.drawio_screen_to_page(window_point(ev.position)) else {
                    return;
                };
                match self.drawio_gesture.as_mut() {
                    Some(DrawioGesture::Move { current, .. }) => *current = point,
                    Some(DrawioGesture::Resize { current, .. }) => *current = point,
                    Some(DrawioGesture::Marquee { current, .. }) => *current = point,
                    Some(DrawioGesture::Connect { current, .. }) => *current = point,
                    Some(DrawioGesture::Waypoint { current, .. }) => *current = point,
                    Some(DrawioGesture::EdgeEnd { current, .. }) => *current = point,
                    _ => {}
                }
                cx.notify();
            }
        }
    }

    fn drawio_board_release(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.drawio_gesture.take() else {
            return;
        };
        let page = self.drawio.as_ref().map(|tab| tab.page).unwrap_or(0);
        match gesture {
            DrawioGesture::Pan { .. } => {}
            DrawioGesture::Move {
                ids,
                start,
                current,
            } => {
                let dx = current.0 - start.0;
                let dy = current.1 - start.1;
                if dx.abs() > 0.01 || dy.abs() > 0.01 {
                    self.drawio_apply(Edit::MoveCells { page, ids, dx, dy }, cx);
                }
            }
            DrawioGesture::Resize {
                id,
                start_rect,
                start,
                current,
            } => {
                let dx = current.0 - start.0;
                let dy = current.1 - start.1;
                let width = (start_rect.width + dx).max(4.0);
                let height = (start_rect.height + dy).max(4.0);
                let absolute = Rect::new(start_rect.x, start_rect.y, width, height);
                let relative = self
                    .drawio
                    .as_ref()
                    .and_then(|tab| parent_relative_rect(&tab.doc, page, &id, absolute));
                if let Some(relative) = relative {
                    self.drawio_apply(
                        Edit::ResizeCell {
                            page,
                            id,
                            x: relative.x,
                            y: relative.y,
                            width: relative.width,
                            height: relative.height,
                        },
                        cx,
                    );
                }
            }
            DrawioGesture::Marquee {
                start,
                current,
                additive,
            } => {
                let rect = Rect::new(
                    start.0.min(current.0),
                    start.1.min(current.1),
                    (current.0 - start.0).abs(),
                    (current.1 - start.1).abs(),
                );
                let mut count = 0usize;
                if let Some(tab) = self.drawio.as_mut() {
                    tab.marquee(rect, additive);
                    count = tab.selection.ids.len();
                }
                self.log
                    .event("drawio", &format!("selected {count} cell(s)"));
                cx.notify();
            }
            DrawioGesture::Connect {
                source,
                start,
                current,
            } => {
                if (current.0 - start.0).hypot(current.1 - start.1) < 0.5 {
                    self.log.event("drawio", "connect cancelled");
                    return;
                }
                let target = self.drawio.as_ref().and_then(|tab| tab.vertex_at(current));
                let layer = self
                    .drawio
                    .as_ref()
                    .and_then(|tab| tab.layer_of_cell(&source).or_else(|| tab.active_layer_id()));
                let (source_id, target_id, target_point) = match target {
                    Some(target_id) if target_id != source => (Some(source), Some(target_id), None),
                    Some(_) => (Some(source.clone()), Some(source), None),
                    None => (Some(source), None, Some(current)),
                };
                self.drawio_apply(
                    Edit::AddEdge {
                        page,
                        id: None,
                        source: source_id,
                        target: target_id,
                        source_point: None,
                        target_point,
                        parent: layer,
                        style: String::new(),
                        value: String::new(),
                        waypoints: Vec::new(),
                    },
                    cx,
                );
            }
            DrawioGesture::Waypoint {
                edge,
                index,
                current,
            } => {
                let mut points = self
                    .drawio
                    .as_ref()
                    .map(|tab| tab.edge_waypoints(&edge))
                    .unwrap_or_default();
                if index < points.len() {
                    points[index] = current;
                    let outcome = self
                        .drawio
                        .as_mut()
                        .map(|tab| tab.set_edge_waypoints_page(&edge, points));
                    self.drawio_report(outcome, cx);
                }
            }
            DrawioGesture::EdgeEnd { edge, end, current } => {
                let target = self
                    .drawio
                    .as_ref()
                    .and_then(|tab| tab.vertex_at(current))
                    .filter(|target| target != &edge);
                let point = if target.is_none() {
                    let origin = self
                        .drawio
                        .as_ref()
                        .and_then(|tab| tab.edge_parent_origin(&edge))
                        .unwrap_or((0.0, 0.0));
                    Some((current.0 - origin.0, current.1 - origin.1))
                } else {
                    None
                };
                self.drawio_apply(
                    Edit::ReattachEdgeEnd {
                        page,
                        edge,
                        end,
                        target,
                        point,
                    },
                    cx,
                );
            }
        }
        self.drawio_refocus_root = true;
        cx.notify();
    }

    fn drawio_board_scroll(&mut self, ev: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let pointer = window_point(ev.position);
        let (ox, oy, w, h) = self.drawio_board.get();
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let local = (pointer.0 - ox, pointer.1 - oy);
        let delta = ev.delta.pixel_delta(px(16.));
        let mut zoom_percent = None;
        if let Some(tab) = self.drawio.as_mut() {
            if ev.modifiers.control || ev.modifiers.platform {
                let factor = if f32::from(delta.y) > 0.0 {
                    1.1
                } else {
                    1.0 / 1.1
                };
                tab.viewport.zoom_at(factor, local.0, local.1);
                zoom_percent = Some(tab.viewport.scale * 100.0);
            } else {
                tab.viewport.pan_by(f32::from(delta.x), f32::from(delta.y));
            }
            tab.revision = tab.revision.wrapping_add(1);
        }
        if let Some(percent) = zoom_percent {
            self.log.event("drawio", &format!("zoom {:.0}%", percent));
        }
        cx.notify();
    }

    // ---- the pane ----------------------------------------------------------

    /// Per-mode groups of the shared wrapped formatting bar for a draw.io tab: export/save,
    /// editing, zoom and pages controls in compact, label-sized buttons. Undo/redo are the
    /// universal controls routed to `drawio_undo_redo`; no duplicate buttons remain. Page tabs
    /// live in the compact page strip above the board, not in the shared toolbar. The wrapped
    /// flow may split a group's items across the two rows, repeating its label.
    pub(super) fn drawio_toolbar_groups(&self, cx: &mut Context<Self>) -> Vec<ModeToolbarGroup> {
        if self.drawio.is_none() {
            return Vec::new();
        }
        let unit = self.metrics.ui_scale;
        let button = |this: &Self,
                      id: &'static str,
                      label_key: &'static str,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            let label = this.msg(label_key);
            let width = crate::contract::drawio_button_width(&label) * unit;
            this.button(
                id,
                Content::Label(label),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                action,
                cx,
            )
            .w(px(width))
            .overflow_hidden()
            .into_any_element()
        };
        let file = vec![
            button(
                self,
                "drawio-export-svg",
                "drawio.export_svg",
                act(|this, _window, cx| this.drawio_export(false, cx)),
                cx,
            ),
            button(
                self,
                "drawio-export-png",
                "drawio.export_png",
                act(|this, _window, cx| this.drawio_export(true, cx)),
                cx,
            ),
            button(
                self,
                "drawio-save",
                "drawio.save",
                act(|this, _window, cx| {
                    this.log.event("drawio", "save requested");
                    this.save(cx);
                }),
                cx,
            ),
        ];
        let edit = vec![
            button(
                self,
                "drawio-add-shape",
                "drawio.add_shape",
                act(|this, _window, cx| this.drawio_add_shape_default(cx)),
                cx,
            ),
            button(
                self,
                "drawio-add-edge",
                "drawio.add_edge",
                act(|this, _window, cx| this.drawio_add_edge(cx)),
                cx,
            ),
            button(
                self,
                "drawio-delete",
                "drawio.delete",
                act(|this, _window, cx| this.drawio_delete_selected(cx)),
                cx,
            ),
            button(
                self,
                "drawio-group",
                "drawio.group",
                act(|this, _window, cx| this.drawio_group(cx)),
                cx,
            ),
            button(
                self,
                "drawio-ungroup",
                "drawio.ungroup",
                act(|this, _window, cx| this.drawio_ungroup(cx)),
                cx,
            ),
            button(
                self,
                "drawio-front",
                "drawio.front",
                act(|this, _window, cx| this.drawio_reorder(ZDirection::Front, cx)),
                cx,
            ),
            button(
                self,
                "drawio-back",
                "drawio.back",
                act(|this, _window, cx| this.drawio_reorder(ZDirection::Back, cx)),
                cx,
            ),
            button(
                self,
                "drawio-style",
                "drawio.style",
                act(|this, window, cx| this.drawio_open_style_editor(window, cx)),
                cx,
            ),
        ];
        let view = vec![
            button(
                self,
                "drawio-zoom-out",
                "drawio.zoom_out",
                act(|this, _window, cx| this.drawio_zoom(1.0 / 1.25, cx)),
                cx,
            ),
            button(
                self,
                "drawio-zoom-in",
                "drawio.zoom_in",
                act(|this, _window, cx| this.drawio_zoom(1.25, cx)),
                cx,
            ),
            button(
                self,
                "drawio-zoom-fit",
                "drawio.zoom_fit",
                act(|this, _window, cx| this.drawio_zoom_fit(cx)),
                cx,
            ),
        ];
        let pages_group = vec![
            button(
                self,
                "drawio-page-add",
                "drawio.page_add",
                act(|this, _window, cx| this.drawio_page_add(cx)),
                cx,
            ),
            button(
                self,
                "drawio-page-rename",
                "drawio.page_rename",
                act(|this, window, cx| this.drawio_open_page_name_editor(window, cx)),
                cx,
            ),
            button(
                self,
                "drawio-page-delete",
                "drawio.page_delete",
                act(|this, _window, cx| this.drawio_page_delete(cx)),
                cx,
            ),
            button(
                self,
                "drawio-page-duplicate",
                "drawio.page_duplicate",
                act(|this, _window, cx| this.drawio_page_duplicate(cx)),
                cx,
            ),
        ];
        vec![
            ModeToolbarGroup {
                label_key: "toolbar.group.file",
                items: file,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.edit",
                items: edit,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.view",
                items: view,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.pages",
                items: pages_group,
            },
        ]
    }

    pub(super) fn drawio_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        if self.drawio.is_none() {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("drawio.none_open"))
                .into_any_element();
        }
        // First paint with a measured surface fits the page once.
        let (_, _, board_w, board_h) = self.drawio_board.get();
        if board_w > 1.0
            && board_h > 1.0
            && let Some(tab) = self.drawio.as_mut()
            && !tab.viewport.fitted
        {
            tab.fit_to_window(board_w, board_h);
        }
        let Some(tab) = self.drawio.as_ref() else {
            return div().into_any_element();
        };
        let status = tab.message.clone();
        let error = tab.error.clone();
        let warnings = tab.render_page().map(|r| r.warnings).unwrap_or_default();
        let page_index = tab.page;
        let page_count = tab.page_count();
        let pages: Vec<String> = tab
            .doc
            .pages
            .iter()
            .enumerate()
            .map(|(i, page)| {
                let name = page.name();
                if name.is_empty() {
                    format!("Page-{}", i + 1)
                } else {
                    name.to_string()
                }
            })
            .collect();
        let selected_ids = tab.selection.ids.clone();
        let selection_bounds = tab.selection_bounds();
        let render = tab.render_page().ok();
        let viewport = tab.viewport;
        let selected_cell = selected_ids.first().cloned();
        let style_text = selected_cell
            .as_ref()
            .and_then(|id| {
                tab.doc
                    .page(tab.page)
                    .and_then(|p| p.graph.as_ref())
                    .and_then(|g| g.cell(id))
                    .map(|cell| cell.style_raw().to_string())
            })
            .unwrap_or_default();
        let layers: Vec<DrawioLayer> = tab.layers();
        let inspector_data: Option<DrawioInspector> = tab.inspector();
        let editor_kind = tab.open_editor.as_ref().map(|editor| editor.kind.clone());
        let input = self.drawio_input.clone();
        let gesture = self.drawio_gesture.clone();
        // One compact strip above the board: the shape palette dropdown, the page tabs and the
        // selection/page summary. The shape buttons and layers/inspector controls live in compact
        // menus and a right-hand panel instead of wrapping into rows of full-width buttons.
        let shapes_button = self
            .button(
                "drawio-shapes-toggle",
                Content::IconLabel("chevron-down", self.msg("drawio.shapes")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(self.drawio_palette_open).tip(self.msg("drawio.shapes")),
                act(|this, _window, cx| {
                    this.drawio_palette_open = !this.drawio_palette_open;
                    this.log.event(
                        "click",
                        if this.drawio_palette_open {
                            "opened the shape palette"
                        } else {
                            "closed the shape palette"
                        },
                    );
                    cx.notify();
                }),
                cx,
            )
            .w(px(112. * unit));
        let mut shapes_dropdown = div().relative().flex_none().child(shapes_button);
        if self.drawio_palette_open {
            let mut menu = div()
                .id("drawio-shapes-menu")
                .w(px(220. * unit))
                .max_h(px(360. * unit))
                .overflow_y_scroll()
                .p(px(4.))
                .flex()
                .flex_col()
                .border_1()
                .rounded(self.metrics.radius())
                .border_color(rgb(p.border_strong))
                .bg(rgb(p.surface));
            for shape in PALETTE {
                let name = shape.name;
                let label = shape.label;
                menu = menu.child(self.menu_row(
                    SharedString::from(format!("drawio-shape-{name}")),
                    label.to_string(),
                    None,
                    false,
                    false,
                    None,
                    act(move |this, _window, cx| {
                        this.drawio_palette_open = false;
                        this.drawio_add_shape_named(name, cx);
                    }),
                    cx,
                ));
            }
            shapes_dropdown = shapes_dropdown.child(
                div().absolute().left_0().top_full().child(
                    gpui::deferred(
                        gpui::anchored()
                            .offset(gpui::point(px(0.), px(2.)))
                            .snap_to_window()
                            // D234: a floating menu takes the pointer, so the root never sees
                            // the press; log it here or the harness treats the click as lost.
                            .child(
                                div()
                                    .occlude()
                                    .capture_any_mouse_down(cx.listener(
                                        |this, ev: &MouseDownEvent, _, _| this.note_press(ev),
                                    ))
                                    .child(menu),
                            ),
                    )
                    .with_priority(1),
                ),
            );
        }

        let page_label = (page_index + 1).to_string();
        let pages_label = page_count.to_string();
        let mut page_strip = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(self.metrics.space(1))
            .child(self.msg("toolbar.group.pages"));
        for (index, name) in pages.iter().enumerate() {
            let page_name = name.clone();
            let active = index == page_index;
            page_strip = page_strip.child(
                self.clickable(
                    SharedString::from(format!("drawio-page-tab-{index}")),
                    act(move |this, _window, cx| this.drawio_select_page(index, cx)),
                    cx,
                )
                .flex_none()
                .max_w(px(160. * unit))
                .h(px(24. * unit))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .role(Role::Tab)
                .aria_label(format!("{} {index}", self.msg("drawio.page")))
                .aria_selected(active)
                .px(px(8. * unit))
                .rounded(self.metrics.radius())
                .border_1()
                .border_color(rgb(if active { p.accent } else { p.border_subtle }))
                .bg(rgb(if active { p.selection } else { p.control_fill }))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .child(page_name),
            );
        }
        let info_strip = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(1))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(if let Some(id) = &selected_cell {
                self.msgf("drawio.selected", &[("id", id)])
            } else {
                self.msg("drawio.nothing_selected")
            })
            .when(!style_text.is_empty(), |d| d.child(style_text.clone()))
            .child(self.msgf(
                "drawio.page_count",
                &[
                    ("page", page_label.as_str()),
                    ("pages", pages_label.as_str()),
                ],
            ))
            .when_some(error, |d, error| d.child(error))
            .when(!warnings.is_empty(), |d| {
                d.child(self.msgf("drawio.warnings", &[("count", &warnings.len().to_string())]))
            });
        let strip = div()
            .flex_none()
            .min_h(px(32. * unit))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(2))
            .px(px(12. * unit))
            .bg(rgb(p.surface))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .text_size(TypeRole::Caption.size(&self.metrics))
            .text_color(rgb(p.muted))
            .child(shapes_dropdown)
            .child(page_strip)
            .child(info_strip);

        let section_header = |text: String| {
            div()
                .flex_none()
                .h(px(20. * unit))
                .flex()
                .items_center()
                .px(px(8. * unit))
                .text_size(TypeRole::Caption.size(&self.metrics))
                .font_weight(TypeRole::PanelTitle.weight(&self.metrics))
                .text_color(rgb(p.muted))
                .child(text.to_uppercase())
                .into_any_element()
        };
        let panel_line = |text: String| {
            div()
                .flex_none()
                .h(px(18. * unit))
                .flex()
                .items_center()
                .px(px(8. * unit))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(TypeRole::Caption.size(&self.metrics))
                .text_color(rgb(p.muted))
                .child(text)
                .into_any_element()
        };
        let button = |this: &Self,
                      id: &'static str,
                      label: String,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            div()
                .w_full()
                .flex()
                .flex_row()
                .child(
                    this.button(
                        id,
                        Content::Label(label),
                        Variant::Secondary,
                        Size::Sm,
                        ButtonState::default(),
                        action,
                        cx,
                    )
                    .w_full()
                    .justify_start()
                    .px(px(8. * unit))
                    .overflow_hidden()
                    .into_any_element(),
                )
                .into_any_element()
        };

        // Layers: compact rows choose the active layer for new cells and edits; the buttons
        // manage the active layer and move the selection to it.
        let mut layer_panel = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_stretch()
            .gap(px(2. * unit))
            .px(px(8. * unit))
            .py(px(4. * unit))
            .text_size(TypeRole::Row.size(&self.metrics))
            .text_color(rgb(p.text));
        for layer in &layers {
            let row_id = layer.id.clone();
            let click_id = row_id.clone();
            let label = if layer.visible {
                layer.name.clone()
            } else {
                self.msgf("drawio.layer_hidden", &[("name", &layer.name)])
            };
            let active = layer.active;
            layer_panel = layer_panel.child(
                self.clickable(
                    SharedString::from(format!("drawio-layer-tab-{row_id}")),
                    act(move |this, _window, cx| this.drawio_select_layer(click_id.clone(), cx)),
                    cx,
                )
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(active)
                .w_full()
                .h(px(24. * unit))
                .flex()
                .flex_row()
                .items_center()
                .justify_start()
                .px(px(8. * unit))
                .rounded(self.metrics.radius())
                .border_1()
                .border_color(rgb(if active { p.accent } else { p.border_subtle }))
                .bg(rgb(if active { p.selection } else { p.control_fill }))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .child(label),
            );
        }
        layer_panel = layer_panel
            .child(button(
                self,
                "drawio-layer-add",
                self.msg("drawio.layer_add"),
                act(|this, _window, cx| this.drawio_add_layer(cx)),
                cx,
            ))
            .child(button(
                self,
                "drawio-layer-rename",
                self.msg("drawio.layer_rename"),
                act(|this, window, cx| this.drawio_open_layer_rename_editor(window, cx)),
                cx,
            ))
            .child(button(
                self,
                "drawio-layer-delete",
                self.msg("drawio.layer_delete"),
                act(|this, _window, cx| this.drawio_delete_layer(cx)),
                cx,
            ))
            .child(button(
                self,
                "drawio-layer-toggle",
                self.msg("drawio.layer_toggle"),
                act(|this, _window, cx| this.drawio_toggle_layer(cx)),
                cx,
            ))
            .child(button(
                self,
                "drawio-layer-move",
                self.msg("drawio.layer_move"),
                act(|this, _window, cx| this.drawio_move_selection_to_layer(cx)),
                cx,
            ));
        let layers_section = div()
            .flex_none()
            .flex()
            .flex_col()
            .child(section_header(self.msg("drawio.layers")))
            .child(layer_panel);

        // Structured inspector: geometry, style properties, edge route/ports and waypoints.
        let geom_value =
            |value: f64| regolith_markdown_drawio::format_number(value).unwrap_or_default();
        let mut properties = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_stretch()
            .gap(px(2. * unit))
            .px(px(8. * unit))
            .py(px(4. * unit))
            .text_size(TypeRole::Caption.size(&self.metrics))
            .text_color(rgb(p.muted));
        if let Some(inspector) = inspector_data.as_ref() {
            let kind_label = self.msg(inspector.kind.label_key());
            let layer_label = inspector
                .layer_name
                .clone()
                .unwrap_or_else(|| self.msg("drawio.no_layer"));
            let summary = self.msgf(
                "drawio.inspect_summary",
                &[("kind", &kind_label), ("layer", &layer_label)],
            );
            properties = properties.child(panel_line(summary));
            if !inspector.metadata.is_empty() {
                let count = inspector.metadata.len().to_string();
                properties = properties.child(panel_line(
                    self.msgf("drawio.metadata_count", &[("count", &count)]),
                ));
            }
            if let Some(bounds) = inspector.absolute {
                let bx = geom_value(bounds.x);
                let by = geom_value(bounds.y);
                let bw = geom_value(bounds.width);
                let bh = geom_value(bounds.height);
                let bounds_text = self.msgf(
                    "drawio.bounds_value",
                    &[("x", &bx), ("y", &by), ("width", &bw), ("height", &bh)],
                );
                let field = self.msg("drawio.bounds");
                properties = properties.child(panel_line(self.msgf(
                    "drawio.field_value",
                    &[("field", &field), ("value", &bounds_text)],
                )));
            }
            let geometry = &inspector.geometry;
            let x_field = self.msg("drawio.geom_x");
            let y_field = self.msg("drawio.geom_y");
            let w_field = self.msg("drawio.geom_width");
            let h_field = self.msg("drawio.geom_height");
            let x_value = geom_value(geometry.x);
            let y_value = geom_value(geometry.y);
            let w_value = geom_value(geometry.width);
            let h_value = geom_value(geometry.height);
            let x_label = self.msgf(
                "drawio.field_value",
                &[("field", &x_field), ("value", &x_value)],
            );
            let y_label = self.msgf(
                "drawio.field_value",
                &[("field", &y_field), ("value", &y_value)],
            );
            let w_label = self.msgf(
                "drawio.field_value",
                &[("field", &w_field), ("value", &w_value)],
            );
            let h_label = self.msgf(
                "drawio.field_value",
                &[("field", &h_field), ("value", &h_value)],
            );
            properties = properties
                .child(button(
                    self,
                    "drawio-geom-x",
                    x_label,
                    act(|this, window, cx| {
                        this.drawio_open_geometry_editor(DrawioGeometryField::X, window, cx)
                    }),
                    cx,
                ))
                .child(button(
                    self,
                    "drawio-geom-y",
                    y_label,
                    act(|this, window, cx| {
                        this.drawio_open_geometry_editor(DrawioGeometryField::Y, window, cx)
                    }),
                    cx,
                ))
                .child(button(
                    self,
                    "drawio-geom-width",
                    w_label,
                    act(|this, window, cx| {
                        this.drawio_open_geometry_editor(DrawioGeometryField::Width, window, cx)
                    }),
                    cx,
                ))
                .child(button(
                    self,
                    "drawio-geom-height",
                    h_label,
                    act(|this, window, cx| {
                        this.drawio_open_geometry_editor(DrawioGeometryField::Height, window, cx)
                    }),
                    cx,
                ));

            let style = regolith_markdown_drawio::StyleString::parse(&inspector.style_raw);
            let style_field = |key: &str, catalog: &str| -> (String, String) {
                let value = style.get(key).unwrap_or("").to_string();
                let value = if value.is_empty() {
                    self.msg("drawio.no_value")
                } else {
                    value
                };
                let field = self.msg(catalog);
                (field, value)
            };
            if inspector.kind == DrawioCellKind::Edge {
                let source_label = inspector
                    .source
                    .clone()
                    .unwrap_or_else(|| self.msg("drawio.no_value"));
                let target_label = inspector
                    .target
                    .clone()
                    .unwrap_or_else(|| self.msg("drawio.no_value"));
                let source_field = self.msg("drawio.source");
                let target_field = self.msg("drawio.target");
                properties = properties
                    .child(panel_line(self.msgf(
                        "drawio.field_value",
                        &[("field", &source_field), ("value", &source_label)],
                    )))
                    .child(panel_line(self.msgf(
                        "drawio.field_value",
                        &[("field", &target_field), ("value", &target_label)],
                    )));
                for (id, key, catalog) in [
                    ("drawio-prop-edge-style", "edgeStyle", "drawio.edge_style"),
                    (
                        "drawio-prop-start-arrow",
                        "startArrow",
                        "drawio.start_arrow",
                    ),
                    ("drawio-prop-end-arrow", "endArrow", "drawio.end_arrow"),
                    ("drawio-prop-exit-x", "exitX", "drawio.exit_x"),
                    ("drawio-prop-exit-y", "exitY", "drawio.exit_y"),
                    ("drawio-prop-entry-x", "entryX", "drawio.entry_x"),
                    ("drawio-prop-entry-y", "entryY", "drawio.entry_y"),
                ] {
                    let (field, value) = style_field(key, catalog);
                    let label = self.msgf(
                        "drawio.field_value",
                        &[("field", &field), ("value", &value)],
                    );
                    properties = properties.child(button(
                        self,
                        id,
                        label,
                        act(move |this, window, cx| {
                            this.drawio_open_style_property_editor(key, window, cx)
                        }),
                        cx,
                    ));
                }
                let dashed = if style.is_on("dashed") {
                    self.msg("drawio.yes")
                } else {
                    self.msg("drawio.no")
                };
                let dashed_field = self.msg("drawio.dashed");
                let dashed_label = self.msgf(
                    "drawio.field_value",
                    &[("field", &dashed_field), ("value", &dashed)],
                );
                properties = properties.child(button(
                    self,
                    "drawio-prop-dashed",
                    dashed_label,
                    act(|this, _window, cx| this.drawio_toggle_style_property("dashed", cx)),
                    cx,
                ));
                let waypoint_count = inspector.waypoints.len().to_string();
                let waypoint_field = self.msg("drawio.waypoints");
                let waypoint_label = self.msgf(
                    "drawio.field_value",
                    &[("field", &waypoint_field), ("value", &waypoint_count)],
                );
                properties = properties
                    .child(button(
                        self,
                        "drawio-waypoint-add",
                        self.msg("drawio.waypoint_add"),
                        act(|this, _window, cx| this.drawio_waypoint_add(cx)),
                        cx,
                    ))
                    .child(button(
                        self,
                        "drawio-waypoint-delete",
                        self.msg("drawio.waypoint_delete"),
                        act(|this, _window, cx| this.drawio_waypoint_delete(cx)),
                        cx,
                    ))
                    .child(button(
                        self,
                        "drawio-waypoint-clear",
                        self.msg("drawio.waypoint_clear"),
                        act(|this, _window, cx| this.drawio_waypoint_clear(cx)),
                        cx,
                    ))
                    .child(button(
                        self,
                        "drawio-edge-disconnect-source",
                        self.msg("drawio.disconnect_source"),
                        act(|this, _window, cx| this.drawio_disconnect_edge(true, cx)),
                        cx,
                    ))
                    .child(button(
                        self,
                        "drawio-edge-disconnect-target",
                        self.msg("drawio.disconnect_target"),
                        act(|this, _window, cx| this.drawio_disconnect_edge(false, cx)),
                        cx,
                    ))
                    .child(panel_line(waypoint_label));
            } else {
                let label_value = inspector.label.clone();
                let label_field = self.msg("drawio.label");
                let label_text = self.msgf(
                    "drawio.field_value",
                    &[("field", &label_field), ("value", &label_value)],
                );
                properties = properties.child(button(
                    self,
                    "drawio-prop-label",
                    label_text,
                    act(|this, window, cx| this.drawio_edit_selected_label(window, cx)),
                    cx,
                ));
                for (id, key, catalog) in [
                    ("drawio-prop-fill", "fillColor", "drawio.fill"),
                    ("drawio-prop-stroke", "strokeColor", "drawio.stroke"),
                    (
                        "drawio-prop-stroke-width",
                        "strokeWidth",
                        "drawio.stroke_width",
                    ),
                    ("drawio-prop-opacity", "opacity", "drawio.opacity"),
                    ("drawio-prop-rotation", "rotation", "drawio.rotation"),
                    ("drawio-prop-font-size", "fontSize", "drawio.font_size"),
                    ("drawio-prop-font-color", "fontColor", "drawio.font_color"),
                ] {
                    let (field, value) = style_field(key, catalog);
                    let label = self.msgf(
                        "drawio.field_value",
                        &[("field", &field), ("value", &value)],
                    );
                    properties = properties.child(button(
                        self,
                        id,
                        label,
                        act(move |this, window, cx| {
                            this.drawio_open_style_property_editor(key, window, cx)
                        }),
                        cx,
                    ));
                }
                let rounded = if style.is_on("rounded") {
                    self.msg("drawio.yes")
                } else {
                    self.msg("drawio.no")
                };
                let rounded_field = self.msg("drawio.rounded");
                let rounded_label = self.msgf(
                    "drawio.field_value",
                    &[("field", &rounded_field), ("value", &rounded)],
                );
                properties = properties.child(button(
                    self,
                    "drawio-prop-rounded",
                    rounded_label,
                    act(|this, _window, cx| this.drawio_toggle_style_property("rounded", cx)),
                    cx,
                ));
            }
        }

        let inspector_section = div()
            .flex_none()
            .flex()
            .flex_col()
            .child(section_header(self.msg("drawio.inspector")))
            .child(properties);
        let panel = div()
            .id("drawio-right-panel")
            .flex_none()
            .w(px(300. * unit))
            .h_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.surface))
            .child(layers_section)
            .child(inspector_section);
        let mut column = div()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(strip);

        if let (Some(kind), Some(input)) = (editor_kind, input) {
            let label = match kind {
                DrawioEditorKind::Label { .. } => self.msg("drawio.edit_label"),
                DrawioEditorKind::StyleRaw { .. } => self.msg("drawio.edit_style"),
                DrawioEditorKind::PageName { .. } => self.msg("drawio.edit_page_name"),
                DrawioEditorKind::LayerName { .. } => self.msg("drawio.edit_layer_name"),
                DrawioEditorKind::Geometry { field, .. } => self.msg(field.label_key()),
                DrawioEditorKind::StyleProperty { key, .. } => self.msgf(
                    "drawio.edit_property",
                    &[("property", &self.msg(drawio_style_label_key(&key)))],
                ),
            };
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .px(px(12.))
                    .py(px(3.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(label)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(28.))
                            .px(px(6.))
                            .border_1()
                            .rounded(self.metrics.radius())
                            .border_color(rgb(p.border_subtle))
                            .bg(rgb(p.background))
                            .child(input),
                    ),
            );
        }

        // Board-local overlay shapes prepared before the immutable borrow below.
        let selection_rects: Vec<(f32, f32, f32, f32)> = {
            let mut rects = Vec::new();
            if let Some(tab) = self.drawio.as_ref() {
                let Some(graph) = tab.doc.page(tab.page).and_then(|p| p.graph.as_ref()) else {
                    return div().child(status).into_any_element();
                };
                for id in &selected_ids {
                    if let Some(cell) = graph.cell(id) {
                        if cell.is_edge() {
                            continue;
                        }
                        if let Some(rect) = absolute_rect_of(graph, id) {
                            let (x, y) = tab.viewport.page_to_screen(rect.x, rect.y);
                            let w = (rect.width as f32) * tab.viewport.scale;
                            let h = (rect.height as f32) * tab.viewport.scale;
                            rects.push((x, y, w, h));
                        }
                    }
                }
                if let Some(bounds) = selection_bounds {
                    let (x, y) = tab.viewport.page_to_screen(bounds.x, bounds.y);
                    let w = (bounds.width as f32) * tab.viewport.scale;
                    let h = (bounds.height as f32) * tab.viewport.scale;
                    rects.push((x, y, w, h));
                }
            }
            rects
        };
        let edge_overlay: Vec<Vec<(f32, f32)>> = {
            let mut routes = Vec::new();
            if let Some(tab) = self.drawio.as_ref() {
                for id in &selected_ids {
                    if let Some(points) = tab.edge_route(id) {
                        routes.push(
                            points
                                .into_iter()
                                .map(|(x, y)| tab.viewport.page_to_screen(x, y))
                                .collect(),
                        );
                    }
                }
            }
            routes
        };
        let connection_overlay: Vec<(f32, f32)> = {
            let mut handles = Vec::new();
            if let Some(tab) = self.drawio.as_ref()
                && tab.selection.ids.len() == 1
                && let Some(graph) = tab.doc.page(tab.page).and_then(|p| p.graph.as_ref())
                && let Some(id) = tab.selection.ids.first()
                && graph.cell(id).is_some_and(|cell| cell.is_vertex())
                && let Some(rect) = absolute_rect_of(graph, id)
            {
                let scale = tab.viewport.scale.max(0.01) as f64;
                for (handle, _) in connection_handles(rect, 10.0 / scale) {
                    handles.push(tab.viewport.page_to_screen(handle.0, handle.1));
                }
            }
            handles
        };
        let waypoint_overlay: Vec<(f32, f32)> = {
            let mut points = Vec::new();
            if let Some(tab) = self.drawio.as_ref() {
                for id in &selected_ids {
                    for point in tab.edge_waypoints(id) {
                        points.push(tab.viewport.page_to_screen(point.0, point.1));
                    }
                }
            }
            points
        };
        let edge_end_overlay: Vec<((f32, f32), (f32, f32))> = {
            let mut ends = Vec::new();
            if let Some(tab) = self.drawio.as_ref() {
                for id in &selected_ids {
                    if let Some(route) = tab.edge_route(id)
                        && route.len() >= 2
                    {
                        let first = route[0];
                        let last = *route.last().expect("route has two points");
                        ends.push((
                            tab.viewport.page_to_screen(first.0, first.1),
                            tab.viewport.page_to_screen(last.0, last.1),
                        ));
                    }
                }
            }
            ends
        };
        let (ghost_rect, marquee_rect, connect_ghost, point_ghost) = match &gesture {
            Some(DrawioGesture::Move { start, current, .. }) => {
                let dx = ((current.0 - start.0) as f32) * viewport.scale;
                let dy = ((current.1 - start.1) as f32) * viewport.scale;
                let r = selection_bounds.map(|bounds| {
                    let (x, y) = viewport.page_to_screen(bounds.x, bounds.y);
                    (
                        x + dx,
                        y + dy,
                        (bounds.width as f32) * viewport.scale,
                        (bounds.height as f32) * viewport.scale,
                    )
                });
                (r, None, None, None)
            }
            Some(DrawioGesture::Resize {
                start_rect,
                start,
                current,
                ..
            }) => {
                let dx = (current.0 - start.0) as f32;
                let dy = (current.1 - start.1) as f32;
                let (x, y) = viewport.page_to_screen(start_rect.x, start_rect.y);
                let w = ((start_rect.width + dx as f64).max(4.0) as f32) * viewport.scale;
                let h = ((start_rect.height + dy as f64).max(4.0) as f32) * viewport.scale;
                (Some((x, y, w, h)), None, None, None)
            }
            Some(DrawioGesture::Marquee { start, current, .. }) => {
                let (x1, y1) = viewport.page_to_screen(start.0, start.1);
                let (x2, y2) = viewport.page_to_screen(current.0, current.1);
                (
                    None,
                    Some((x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs())),
                    None,
                    None,
                )
            }
            Some(DrawioGesture::Connect { start, current, .. }) => {
                let from = viewport.page_to_screen(start.0, start.1);
                let to = viewport.page_to_screen(current.0, current.1);
                (None, None, Some((from, to)), None)
            }
            Some(DrawioGesture::Waypoint { current, .. })
            | Some(DrawioGesture::EdgeEnd { current, .. }) => {
                let at = viewport.page_to_screen(current.0, current.1);
                (None, None, None, Some(at))
            }
            _ => (None, None, None, None),
        };

        let mut board = div()
            .id("drawio-board")
            .relative()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .bg(rgb(p.surface));
        let content = self
            .drawio
            .as_ref()
            .and_then(|tab| tab.content_bounds())
            .unwrap_or(Rect::new(0.0, 0.0, 900.0, 600.0));
        let (render_w, render_h) = render
            .as_ref()
            .map(|r| (r.width as f32, r.height as f32))
            .unwrap_or((320.0, 180.0));
        if let Some(render) = render.as_ref() {
            let preview = Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                render.svg.clone().into_bytes(),
            ));
            let left_page = content.x - 12.0;
            let top_page = content.y - 12.0;
            let (left, top) = viewport.page_to_screen(left_page, top_page);
            let w = render_w * viewport.scale;
            let h = render_h * viewport.scale;
            board = board.child(
                img(preview)
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(w.max(1.0)))
                    .h(px(h.max(1.0)))
                    .object_fit(ObjectFit::Fill),
            );
        }
        // Overlay and measurement canvas above the page picture.
        let board_cell = Rc::clone(&self.drawio_board);
        let me = cx.entity_id();
        let accent = p.accent;
        let warning = p.warning;
        board = board.child(
            canvas(
                move |bounds, _window, cx| {
                    let measured = (
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    );
                    let known = board_cell.get();
                    if measured.2 > 1.0
                        && measured.3 > 1.0
                        && ((measured.0 - known.0).abs() > 0.5
                            || (measured.1 - known.1).abs() > 0.5
                            || (measured.2 - known.2).abs() > 0.5
                            || (measured.3 - known.3).abs() > 0.5)
                    {
                        board_cell.set(measured);
                        cx.notify(me);
                    }
                },
                move |bounds, _state, window, _cx| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    for (x, y, w, h) in &selection_rects {
                        paint_outline(window, ox, oy, *x, *y, *w, *h, accent, 1.5);
                    }
                    for route in &edge_overlay {
                        let mut path = PathBuilder::stroke(px(1.5));
                        let mut first = true;
                        for &(x, y) in route {
                            if first {
                                path.move_to(point(px(ox + x), px(oy + y)));
                                first = false;
                            } else {
                                path.line_to(point(px(ox + x), px(oy + y)));
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(accent));
                        }
                    }
                    for (x, y) in &connection_overlay {
                        paint_outline(window, ox, oy, x - 4.0, y - 4.0, 8.0, 8.0, accent, 1.0);
                    }
                    for (x, y) in &waypoint_overlay {
                        paint_outline(window, ox, oy, x - 4.0, y - 4.0, 8.0, 8.0, accent, 1.0);
                    }
                    for (first, last) in &edge_end_overlay {
                        paint_outline(
                            window,
                            ox,
                            oy,
                            first.0 - 4.0,
                            first.1 - 4.0,
                            8.0,
                            8.0,
                            accent,
                            1.0,
                        );
                        paint_outline(
                            window,
                            ox,
                            oy,
                            last.0 - 4.0,
                            last.1 - 4.0,
                            8.0,
                            8.0,
                            accent,
                            1.0,
                        );
                    }
                    if let Some(((x1, y1), (x2, y2))) = connect_ghost {
                        let mut path = PathBuilder::stroke(px(1.5));
                        path.move_to(point(px(ox + x1), px(oy + y1)));
                        path.line_to(point(px(ox + x2), px(oy + y2)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(accent));
                        }
                    }
                    if let Some((x, y)) = point_ghost {
                        paint_outline(window, ox, oy, x - 4.0, y - 4.0, 8.0, 8.0, warning, 1.5);
                    }
                    if let Some((x, y, w, h)) = ghost_rect {
                        paint_outline(window, ox, oy, x, y, w, h, warning, 1.5);
                    }
                    if let Some((x, y, w, h)) = marquee_rect {
                        paint_outline(window, ox, oy, x, y, w, h, accent, 1.0);
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        let board = board
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.drawio_board_press(ev, window, cx)
                }),
            )
            .on_mouse_move(
                cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                    this.drawio_board_move(ev, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| this.drawio_board_release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| this.drawio_board_release(cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.drawio_board_pan_start(ev)
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.drawio_cancel_gesture();
                    cx.notify();
                }),
            )
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                this.drawio_board_scroll(ev, cx)
            }));
        column = column.child(board).child(
            div()
                .px(px(12.))
                .py(px(3.))
                .border_t_1()
                .border_color(rgb(p.border))
                .text_size(TypeRole::Caption.size(&self.metrics))
                .child(status),
        );
        let _ = window;
        div()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .min_h(px(0.))
            .flex()
            .flex_row()
            .child(column)
            .child(panel)
            .into_any_element()
    }
}

fn drawio_style_label_key(key: &str) -> &'static str {
    match key {
        "fillColor" => "drawio.fill",
        "strokeColor" => "drawio.stroke",
        "strokeWidth" => "drawio.stroke_width",
        "opacity" => "drawio.opacity",
        "rotation" => "drawio.rotation",
        "fontSize" => "drawio.font_size",
        "fontColor" => "drawio.font_color",
        "edgeStyle" => "drawio.edge_style",
        "startArrow" => "drawio.start_arrow",
        "endArrow" => "drawio.end_arrow",
        "exitX" => "drawio.exit_x",
        "exitY" => "drawio.exit_y",
        "entryX" => "drawio.entry_x",
        "entryY" => "drawio.entry_y",
        _ => "drawio.property",
    }
}

/// Convert a window pointer to page coordinates through the measured board and the tab viewport.
fn tab_pointer_page(
    viewport: &crate::drawiotab::DrawioViewport,
    origin: (f32, f32),
    pointer: (f32, f32),
) -> Option<(f64, f64)> {
    let local = (pointer.0 - origin.0, pointer.1 - origin.1);
    (local.0.is_finite() && local.1.is_finite()).then(|| viewport.screen_to_page(local.0, local.1))
}

#[allow(clippy::too_many_arguments)]
fn paint_outline(
    window: &mut Window,
    ox: f32,
    oy: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    colour: u32,
    width: f32,
) {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(point(px(ox + x), px(oy + y)));
    path.line_to(point(px(ox + x + w), px(oy + y)));
    path.line_to(point(px(ox + x + w), px(oy + y + h)));
    path.line_to(point(px(ox + x), px(oy + y + h)));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(colour));
    }
}
