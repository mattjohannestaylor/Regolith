//! The canvas and the diagram tabs.
//!
//! The canvas is a card board; the diagram pays the Mermaid/Excalidraw/draw.io source and export
//! path. Both are tab views and keep their state on the tab, so they share this module.

use super::*;

use regolith_markdown_diagram_view::canvas::{CanvasDoc, CanvasNode, CanvasRect, Side};

impl RootView {
    /// Open the canvas as a first-class tab (item 12). With no board open this is the unsaved board
    /// the Canvas command has always opened; creating a `.canvas` file is C4 (ticket §6, §17).
    pub(super) fn open_canvas_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Canvas {
            return;
        }
        if self.focus_existing_tab(TabView::Canvas, window, cx) {
            return;
        }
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
            canvas: None,
            panel: None,
            foreign: None,
            loose: None,
            view: TabView::Canvas,
            collapsed: BTreeSet::new(),
        });
        self.canvas = Some(CanvasTab::new(None, CanvasDoc::default()));
        self.log.event("canvas", "opened the canvas");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Open a `.canvas` board from the vault as a canvas tab (ticket §6, §17 C1). A board already
    /// open in another tab is focused instead of stacked, like a diagram (D180 audit). A read or
    /// parse failure logs the reason and opens nothing: a damaged file is never shown as an empty
    /// board, which would invite a save over it.
    pub(super) fn open_canvas_file(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The active tab's board lives on the window, so it is checked before the tab payloads.
        let active_id = self.tabs.active().map(|tab| tab.id);
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == TabView::Canvas
                    && (if Some(tab.id) == active_id {
                        self.canvas.as_ref()
                    } else {
                        tab.payload.canvas.as_ref()
                    })
                    .and_then(|state| state.path.as_ref().map(|path| path.as_str()))
                        == Some(path.as_str())
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            if Some(id) != active_id {
                self.switch_tab(id, window, cx);
            }
            self.log
                .event("canvas", "focused the existing canvas board");
            return;
        }
        let text = match self.with_session(|session| session.read_file(path)) {
            Some(Ok(file)) => match String::from_utf8(file.bytes) {
                Ok(text) => text,
                Err(error) => {
                    self.log.event(
                        "canvas",
                        &format!(
                            "could not read {}: it is not UTF-8 text ({error})",
                            path.as_str()
                        ),
                    );
                    return;
                }
            },
            Some(Err(error)) => {
                self.log.event(
                    "canvas",
                    &format!("could not read {}: {error:?}", path.as_str()),
                );
                return;
            }
            None => {
                self.log
                    .event("canvas", &format!("no vault is open for {}", path.as_str()));
                return;
            }
        };
        let doc = match CanvasDoc::parse(&text) {
            Ok(doc) => doc,
            Err(error) => {
                self.log.event(
                    "canvas",
                    &format!("could not open {}: {error}", path.as_str()),
                );
                return;
            }
        };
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
            canvas: None,
            panel: None,
            foreign: None,
            loose: None,
            view: TabView::Canvas,
            collapsed: BTreeSet::new(),
        });
        let mut tab = CanvasTab::new(Some(path.clone()), doc);
        // The remembered view supersedes fit-on-open (D1 over D2): a stored entry
        // arrives already decided, so the pane's first-paint fit never runs over it.
        // Absent or unreadable store entries leave the tab undecided and it fits.
        if !self.vault_root.as_os_str().is_empty()
            && let Some(stored) = crate::foldstore::load_canvas_viewport(&self.vault_root, path)
        {
            tab.view = CanvasViewport::from_stored(stored);
            tab.view_ready = true;
        }
        self.canvas = Some(tab);
        self.log
            .event("canvas", &format!("opened the board {}", path.as_str()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Open a native diagram document as a first-class tab (D151, D163, D164). The source is kept in
    /// the tab so switching away and back does not lose edits.
    pub(super) fn open_diagram_tab(
        &mut self,
        doc: DiagramDoc,
        source: String,
        path: Option<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = match doc {
            DiagramDoc::Mermaid => TabView::MermaidEditor,
            DiagramDoc::Excalidraw => TabView::Excalidraw,
            DiagramDoc::Drawio => TabView::Drawio,
        };
        if self.tab().view == view {
            return;
        }
        // D180 audit: opening the same diagram twice focuses the tab instead of stacking copies.
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload.view == view
                    && tab
                        .payload
                        .diagram
                        .as_ref()
                        .and_then(|state| state.path.as_deref())
                        == path.as_ref().map(|path| path.as_str())
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            self.switch_tab(id, window, cx);
            self.log.event(
                "diagram",
                &format!("focused the existing {} tab", doc.label()),
            );
            return;
        }
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        // D161: the standalone Excalidraw tab is the real gpui-excalidraw editor. Other kinds keep
        // using the pure-Rust model in diagram-view.
        let excalidraw_editor = if doc == DiagramDoc::Excalidraw {
            let mut scene = gpui_excalidraw::Editor::new();
            if let Err(error) = scene.load_scene_json(&source) {
                self.log
                    .event("diagram", &format!("could not read the scene: {error}"));
            }
            Some(cx.new(|_| scene))
        } else {
            None
        };
        let id = self.tabs.open(NoteTab {
            open: None,
            editor,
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
            loose: None,
            view,
            collapsed: BTreeSet::new(),
        });
        if let Some(scene) = excalidraw_editor {
            self.excalidraw_editors.insert(id, scene);
        }
        let mut state = DiagramState::new(doc, source);
        state.path = path.map(|path| path.as_str().to_string());
        self.diagram = Some(state);
        self.log
            .event("diagram", &format!("opened the {} editor", doc.label()));
        if doc == DiagramDoc::Excalidraw {
            self.log.event("diagram", "gpui-excalidraw editor is live");
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Apply a visual edit to the open Mermaid source (the view side of two-way sync, D164).
    pub(super) fn diagram_apply(
        &mut self,
        edit: regolith_markdown_mermaid_editor::Edit,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.diagram.as_mut() else {
            return;
        };
        match state.apply(&edit) {
            Ok(description) => {
                self.log.event("diagram", &description);
            }
            Err(error) => {
                state.message = error.to_string();
                self.log.event("diagram", &format!("edit refused: {error}"));
            }
        }
        if let Some(input) = self.diagram_source_input.as_ref() {
            let source = self
                .diagram
                .as_ref()
                .map(|s| s.source.clone())
                .unwrap_or_default();
            input.update(cx, |box_, cx| box_.set_text(&source, cx));
        }
        cx.notify();
    }

    /// Add a node with the next free id (MENU-2 item 3). The toolbar button and the View → Mermaid
    /// row both run this, so the two paths cannot drift; the row's greyed state is the same surface,
    /// so the guard and [`RootView::menu_leaf_surface`] agree.
    pub(super) fn diagram_add_node(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "add node") {
            return;
        }
        let edit = regolith_markdown_mermaid_editor::Edit::AddNode {
            id: format!(
                "n{}",
                self.diagram
                    .as_ref()
                    .map_or(0, |s| s.diagram().map_or(0, |d| d.nodes.len()))
            ),
            label: "New node".to_string(),
            shape: regolith_markdown_mermaid_editor::NodeShape::Rectangle,
        };
        self.diagram_apply(edit, cx);
    }

    /// Link the first node to the last, as the toolbar's Add edge button does (MENU-2 item 3).
    pub(super) fn diagram_add_edge(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "add edge") {
            return;
        }
        let (from, to) = self
            .diagram
            .as_ref()
            .and_then(|s| s.diagram().ok())
            .map(|d| {
                (
                    d.nodes.first().map(|n| n.id.clone()).unwrap_or_default(),
                    d.nodes.last().map(|n| n.id.clone()).unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::AddEdge {
                from,
                to,
                label: None,
            },
            cx,
        );
    }

    /// Delete the selected node (MENU-2 item 3); nothing happens when no node is selected.
    pub(super) fn diagram_delete_node(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "delete node") {
            return;
        }
        let Some(id) = self.diagram.as_ref().and_then(|s| s.selected.clone()) else {
            return;
        };
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::DeleteNode { id },
            cx,
        );
    }

    /// Set the diagram's flow direction (MENU-2 item 3); the toolbar button asks for left-to-right.
    pub(super) fn diagram_set_direction(
        &mut self,
        direction: regolith_markdown_mermaid_editor::Direction,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::MermaidEditor, "set direction") {
            return;
        }
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::SetDirection { direction },
            cx,
        );
    }

    /// Apply a change typed into the source box (the source side of two-way sync, D164).
    pub(super) fn diagram_set_source(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self
            .diagram_source_input
            .as_ref()
            .map(|input| input.read(cx).text(cx))
        else {
            return;
        };
        if let Some(state) = self.diagram.as_mut()
            && let Err(error) = state.set_source(source)
        {
            self.log
                .event("diagram", &format!("source refused: {error}"));
        } else {
            self.log.event("diagram", "source updated the diagram");
        }
        cx.notify();
    }

    /// Rename the selected node from the property box (D164).
    pub(super) fn diagram_rename(&mut self, cx: &mut Context<Self>) {
        let (id, label) = {
            let Some(input) = self.diagram_property_input.as_ref() else {
                return;
            };
            let Some(state) = self.diagram.as_ref() else {
                return;
            };
            let Some(id) = state.selected.clone() else {
                return;
            };
            (id, input.read(cx).text(cx))
        };
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::RenameNode { id, label },
            cx,
        );
    }

    /// Keep the tab's scene text in step with the live editor, so an export or a tab switch never
    /// uses a stale copy of what the person drew (D161).
    pub(super) fn sync_excalidraw_source(&mut self, cx: &mut Context<Self>) {
        if !self
            .diagram
            .as_ref()
            .is_some_and(|state| state.doc == DiagramDoc::Excalidraw)
        {
            return;
        }
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return;
        };
        let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
            return;
        };
        if let Ok(json) = editor.read(cx).scene_json()
            && let Some(state) = self.diagram.as_mut()
        {
            state.source = json;
        }
    }

    /// Save the live gpui-excalidraw scene as a real `.excalidraw` file in the vault (D161).
    /// A fresh file for a new diagram. Never overwrite an unrelated file with a fixed name (INV-NOWRITE,
    /// D179 audit); a scene opened from a vault path is written back to that path instead.
    pub(super) fn diagram_output_path(&self, stem: &str, extension: &str) -> PathBuf {
        let candidate = |name: String| self.vault_root.join(name);
        let name = format!("{stem}.{extension}");
        if !candidate(name.clone()).exists() {
            return candidate(name);
        }
        for n in 2..1000 {
            let name = format!("{stem}-{n}.{extension}");
            if !candidate(name.clone()).exists() {
                return candidate(name);
            }
        }
        candidate(name)
    }

    /// Where a diagram's source came from, or the default stem when it was created in the app.
    pub(super) fn diagram_stem(&self) -> String {
        self.diagram
            .as_ref()
            .and_then(|state| state.path.as_deref())
            .and_then(|path| {
                PathBuf::from(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "diagram".to_string())
    }

    /// Closes the active tab only when it is this diagram kind (MENU-2 item 6). The three Close
    /// rows used to close whatever tab was active, so Mermaid → Close on a note closed the note.
    pub(super) fn diagram_close_tab(
        &mut self,
        kind: TabView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(kind, "close diagram") {
            return;
        }
        self.close_active_tab(window, cx);
    }

    /// The menu's Export rows: the toolbar's export, but only on the editor the row names. With
    /// Excalidraw open, Mermaid → Export SVG used to export the Excalidraw scene instead.
    pub(super) fn diagram_export_for(&mut self, kind: TabView, png: bool, cx: &mut Context<Self>) {
        if !self.surface_ready(kind, "export diagram") {
            return;
        }
        self.diagram_export(png, cx);
    }

    /// The menu's "Save .excalidraw" row, guarded the same way (MENU-2 item 6).
    pub(super) fn diagram_save_scene_for(&mut self, kind: TabView, cx: &mut Context<Self>) {
        if !self.surface_ready(kind, "save scene") {
            return;
        }
        self.diagram_save_scene(cx);
    }

    /// Closes the canvas tab (MENU-2 item 6); the row is drawn on every tab.
    pub(super) fn canvas_close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "close canvas") {
            return;
        }
        self.close_active_tab(window, cx);
    }

    pub(super) fn diagram_save_scene(&mut self, cx: &mut Context<Self>) {
        self.sync_excalidraw_source(cx);
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return;
        };
        let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
            return;
        };
        let json = match editor.read(cx).scene_json() {
            Ok(json) => json,
            Err(error) => {
                self.diagram_message(error, cx);
                return;
            }
        };
        // D179 audit: save back to the file this scene was opened from; a new scene gets a fresh name.
        let path = self
            .diagram
            .as_ref()
            .and_then(|state| state.path.as_deref())
            .map(|source| self.vault_root.join(source))
            .unwrap_or_else(|| self.diagram_output_path("scene", "excalidraw"));
        match std::fs::write(&path, json.as_bytes()) {
            Ok(()) => {
                let message = format!("saved {}", path.display());
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
            Err(error) => {
                let message = format!("save failed: {error}");
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
        }
    }

    /// Export the visible diagram to a real file in the vault, so export is more than a caption (D164).
    /// For Excalidraw the bytes come from the real editor's own exporters (D161).
    pub(super) fn diagram_export(&mut self, png: bool, cx: &mut Context<Self>) {
        self.sync_excalidraw_source(cx);
        let Some(doc) = self.diagram.as_ref().map(|state| state.doc) else {
            return;
        };
        let (name, bytes): (String, Vec<u8>) = if doc == DiagramDoc::Excalidraw {
            let Some(id) = self.tabs.active().map(|tab| tab.id) else {
                return;
            };
            let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
                return;
            };
            let result = {
                let editor = editor.read(cx);
                if png {
                    editor
                        .export_png_bytes(2.0)
                        .map(|bytes| ("diagram.png".to_string(), bytes))
                } else {
                    Ok((
                        "diagram.svg".to_string(),
                        editor.export_svg_string().into_bytes(),
                    ))
                }
            };
            match result {
                Ok(exported) => exported,
                Err(error) => {
                    self.diagram_message(error, cx);
                    return;
                }
            }
        } else if png {
            match self.diagram.as_ref().expect("checked").png(1280, 720) {
                Ok(bytes) => ("diagram.png".to_string(), bytes),
                Err(error) => {
                    self.diagram_message(error.to_string(), cx);
                    return;
                }
            }
        } else {
            match self.diagram.as_ref().expect("checked").svg() {
                Ok(svg) => ("diagram.svg".to_string(), svg.into_bytes()),
                Err(error) => {
                    self.diagram_message(error.to_string(), cx);
                    return;
                }
            }
        };
        // D179 audit: export beside the scene's own file with its stem, never a fixed name that
        // could overwrite an unrelated file.
        let extension = name.rsplit('.').next().unwrap_or("svg");
        let path = self.diagram_output_path(&self.diagram_stem(), extension);
        match std::fs::write(&path, &bytes) {
            Ok(()) => {
                let message = format!("exported {}", path.display());
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
            Err(error) => {
                let message = format!("export failed: {error}");
                self.diagram_message(message.clone(), cx);
                self.log.event("diagram", &message);
            }
        }
    }

    pub(super) fn diagram_message(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(state) = self.diagram.as_mut() {
            state.message = message;
        }
        cx.notify();
    }

    /// Build the box used to type a fresh Mermaid source. Submitting applies it to the diagram.
    pub(super) fn diagram_open_source_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // MENU-2 item 3: the View → Mermaid row reaches this without the toolbar, so it is guarded
        // like every other row whose surface must be open.
        if !self.surface_ready(TabView::MermaidEditor, "edit source") {
            return;
        }
        self.log.event("diagram", "opened the source editor");
        let source = self
            .diagram
            .as_ref()
            .map(|s| s.source.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| TextBox::new("Mermaid source", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&source, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.diagram_set_source(cx);
                }
            },
        )
        .detach();
        self.diagram_source_input = Some(input.clone());
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// Build the property box for the selected node's label.
    pub(super) fn diagram_open_property_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // MENU-2 item 3: reached from the View → Mermaid row as well as the toolbar.
        if !self.surface_ready(TabView::MermaidEditor, "node properties") {
            return;
        }
        self.log.event("diagram", "opened the property editor");
        let label = self
            .diagram
            .as_ref()
            .and_then(|s| {
                s.selected
                    .as_ref()
                    .and_then(|id| s.diagram().ok()?.node(id).map(|n| n.label.clone()))
            })
            .unwrap_or_default();
        let input = cx.new(|cx| TextBox::new("Node label", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&label, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.diagram_rename(cx);
                }
            },
        )
        .detach();
        self.diagram_property_input = Some(input.clone());
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// The native diagram view: a drawn canvas, a source box and the controls that edit it (D151, D163, D164).
    pub(super) fn diagram_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.diagram.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let doc = state.doc;
        let status = state.message.clone();
        if doc == DiagramDoc::Excalidraw {
            // D161: the real gpui-excalidraw canvas, not an SVG picture. The Mermaid-only node
            // canvas below is not used for this kind; the editor owns its own tools and undo.
            let excalidraw_editor = self
                .tabs
                .active()
                .and_then(|tab| self.excalidraw_editors.get(&tab.id))
                .cloned();
            let mut toolbar = div()
                .id("diagram-toolbar")
                .flex()
                .flex_row()
                // D254: the pane is narrower beside the 260 px sidebar; wrap rather than clip.
                .flex_wrap()
                .items_center()
                .gap(self.metrics.space(2))
                .px(px(12.))
                .py(px(3.))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_size(TypeRole::SectionTitle.size(&self.metrics))
                        .font_weight(TypeRole::SectionTitle.weight())
                        .child(
                            self.msgf("diagram.title", &[("kind", doc.label())])
                                .to_uppercase(),
                        ),
                );
            toolbar = toolbar
                .child(self.button(
                    "diagram-export-svg",
                    Content::Label(self.msg("diagram.export_svg").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_export(false, cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-export-png",
                    Content::Label(self.msg("diagram.export_png").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_export(true, cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-save-scene",
                    Content::Label(self.msg("diagram.save_scene").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_save_scene(cx)),
                    cx,
                ));
            let body = if let Some(editor) = excalidraw_editor {
                div()
                    .id("excalidraw-editor")
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .child(editor)
            } else {
                div()
                    .id("excalidraw-editor")
                    .flex_1()
                    .p_6()
                    .child(self.msg("panel.none_open"))
            };
            return div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(body)
                .child(
                    div()
                        .px(px(12.))
                        .py(px(3.))
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .child(status),
                )
                .into_any_element();
        }
        let selected = state.selected.clone();
        // Take a snapshot of the geometry so the closure below has no borrow of `self`.
        let parsed = state.diagram().ok();
        let nodes: Vec<(String, String, f32, f32, f32, f32)> = parsed
            .as_ref()
            .map(|d| {
                d.nodes
                    .iter()
                    .map(|n| {
                        (
                            n.id.clone(),
                            n.label.clone(),
                            n.rect.x,
                            n.rect.y,
                            n.rect.width,
                            n.rect.height,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let edges: Vec<(f32, f32, f32, f32)> = parsed
            .as_ref()
            .map(|d| {
                d.edges
                    .iter()
                    .flat_map(|e| {
                        e.points
                            .windows(2)
                            .map(|w| (w[0].x, w[0].y, w[1].x, w[1].y))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let board_w = parsed
            .as_ref()
            .map(|d| d.width + 40.0)
            .unwrap_or(900.0)
            .max(640.0);
        let board_h = parsed
            .as_ref()
            .map(|d| d.height + 40.0)
            .unwrap_or(540.0)
            .max(420.0);
        let is_mermaid = doc == DiagramDoc::Mermaid;
        // Excalidraw and draw.io have no Mermaid node model: draw their SVG directly, as the attachment
        // tab does. Mermaid uses the hit-testable node/edge canvas below.
        let preview: Option<Arc<Image>> = if is_mermaid {
            None
        } else {
            state
                .svg()
                .ok()
                .map(|svg| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())))
        };
        let source_input = self.diagram_source_input.clone();
        let property_input = self.diagram_property_input.clone();

        let mut toolbar = div()
            .id("diagram-toolbar")
            .flex()
            .flex_row()
            // D254: the pane is narrower beside the 260 px sidebar; wrap rather than clip.
            .flex_wrap()
            .items_center()
            .gap(self.metrics.space(2))
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(
                div()
                    .text_size(TypeRole::SectionTitle.size(&self.metrics))
                    .font_weight(TypeRole::SectionTitle.weight())
                    .child(
                        self.msgf("diagram.title", &[("kind", doc.label())])
                            .to_uppercase(),
                    ),
            );
        toolbar = toolbar
            .child(self.button(
                "diagram-export-svg",
                Content::Label(self.msg("diagram.export_svg").to_string()),
                Variant::Secondary,
                Size::Md,
                ButtonState::default(),
                act(move |this, _window, cx| this.diagram_export(false, cx)),
                cx,
            ))
            .child(self.button(
                "diagram-export-png",
                Content::Label(self.msg("diagram.export_png").to_string()),
                Variant::Secondary,
                Size::Md,
                ButtonState::default(),
                act(move |this, _window, cx| this.diagram_export(true, cx)),
                cx,
            ));
        if is_mermaid {
            // MENU-2 item 3: the toolbar and the View → Mermaid rows run the same methods.
            use regolith_markdown_mermaid_editor::Direction;
            toolbar = toolbar
                .child(self.button(
                    "diagram-add-node",
                    Content::Label(self.msg("diagram.add_node").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_add_node(cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-add-edge",
                    Content::Label(self.msg("diagram.add_edge").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_add_edge(cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-delete-node",
                    Content::Label(self.msg("diagram.delete_node").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| this.diagram_delete_node(cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-direction",
                    Content::Label(self.msg("diagram.direction_lr").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, _window, cx| {
                        this.diagram_set_direction(Direction::LeftRight, cx)
                    }),
                    cx,
                ))
                .child(self.button(
                    "diagram-source",
                    Content::Label(self.msg("diagram.edit_source").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, window, cx| this.diagram_open_source_input(window, cx)),
                    cx,
                ))
                .child(self.button(
                    "diagram-properties",
                    Content::Label(self.msg("diagram.properties").to_string()),
                    Variant::Secondary,
                    Size::Md,
                    ButtonState::default(),
                    act(move |this, window, cx| this.diagram_open_property_input(window, cx)),
                    cx,
                ));
        }

        // SURF-8 (D260): the board fills the pane, never smaller than the diagram needs.
        let mut board = div()
            .id("diagram-board")
            .relative()
            .flex_1()
            .w_full()
            .min_w(px(board_w))
            .min_h(px(board_h))
            .overflow_hidden()
            .bg(rgb(p.surface))
            .child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2) in edges.clone() {
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                            path.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(p.accent));
                            }
                            // SURF-8 (D260): an 8 px filled arrowhead at the target end, along the edge.
                            if let Some(tri) = crate::diagramtab::arrowhead((x1, y1), (x2, y2), 8.0)
                            {
                                let at = |(x, y): (f32, f32)| {
                                    point(bounds.origin.x + px(x), bounds.origin.y + px(y))
                                };
                                let mut head = PathBuilder::fill();
                                head.move_to(at(tri[0]));
                                head.line_to(at(tri[1]));
                                head.line_to(at(tri[2]));
                                head.close();
                                if let Ok(head) = head.build() {
                                    window.paint_path(head, rgb(p.accent));
                                }
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        let has_preview = preview.is_some();
        if let Some(preview) = preview {
            board = board.child(
                img(preview)
                    .absolute()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        if nodes.is_empty() && !has_preview {
            board = board.child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top(px(20.))
                    .child(format!("No nodes to draw. {status}")),
            );
        }
        for (id, label, x, y, w, h) in nodes {
            let chosen = selected.as_deref() == Some(id.as_str());
            board = board.child(
                self.clickable(
                    SharedString::from(format!("diagram-node-{id}")),
                    act(move |this, _window, cx| {
                        if let Some(state) = this.diagram.as_mut() {
                            state.selected = Some(id.clone());
                            state.message = format!("selected {}", id);
                        }
                        this.log.event("diagram", &format!("selected node {}", id));
                        cx.notify();
                    }),
                    cx,
                )
                .role(Role::ListItem)
                .aria_label(label.clone())
                .aria_selected(chosen)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(24.0)))
                .h(px(h.max(18.0)))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(rgb(if chosen { p.accent } else { p.border_strong }))
                .bg(rgb(p.surface))
                .cursor_pointer()
                .child(label),
            );
        }

        let mut column = div()
            .flex_1()
            .h_full()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(toolbar);
        column = column.child(
            div()
                .id("diagram-canvas-scroll")
                .flex_1()
                // The board keeps its size and scrolls; the source and label rows below must stay
                // on screen (found once the 260 px sidebar showed on this tab, D254).
                .min_h(px(0.))
                .overflow_scroll()
                .p_4()
                .child(board),
        );
        if let Some(input) = source_input {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .px(px(12.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("diagram.source"))
                    .child(input)
                    .child(self.button(
                        "diagram-source-apply",
                        Content::Label(self.msg("diagram.apply_source").to_string()),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| this.diagram_set_source(cx)),
                        cx,
                    )),
            );
        }
        if let Some(input) = property_input {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .px(px(12.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("diagram.label"))
                    .child(input)
                    .child(self.button(
                        "diagram-rename",
                        Content::Label(self.msg("diagram.rename").to_string()),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| this.diagram_rename(cx)),
                        cx,
                    )),
            );
        }
        let _ = window;
        column.into_any_element()
    }

    /// A board change just happened: the board is unsaved (the tab's dot and the status bar read
    /// that from the document itself), and the autosave or instant-save timer is re-armed so the
    /// board follows the same save setting a note does (ticket §17 C2, Q10).
    pub(super) fn canvas_changed(&mut self, cx: &mut Context<Self>) {
        self.schedule_autosave(cx);
        cx.notify();
    }

    /// Finish a resize the way every finisher does (board mouse-up, mouse-up-out and Esc —
    /// D12 commits the preview): on a real resize, the `card resized {id}` log line and the
    /// save arming `canvas_changed` does. `finish_resize` takes the gesture, so back-to-back
    /// finishers (up then up-out, Esc after the release) cannot double-log.
    pub(super) fn canvas_finish_resize(&mut self, cx: &mut Context<Self>) -> bool {
        let id = self
            .canvas
            .as_ref()
            .and_then(|state| state.resize.as_ref().map(|resize| resize.id.clone()));
        let finished = self.canvas.as_mut().is_some_and(CanvasTab::finish_resize);
        if finished {
            if let Some(id) = id {
                self.log.event("canvas", &format!("card resized {id}"));
            }
            self.canvas_changed(cx);
        }
        finished
    }

    /// Add a free-positioned text card at the next grid slot (item 12). The card is a `text` node
    /// in the board's document; the log line stays `added card {n}`.
    pub(super) fn canvas_add_card(&mut self, cx: &mut Context<Self>) {
        // MENU-2 item 6: the board belongs to the canvas tab, so a row reached from a note would
        // otherwise change a board the user cannot see.
        if !self.surface_ready(TabView::Canvas, "add card") {
            return;
        }
        // An open card editor holds uncommitted text: write it into its node first, so the new
        // card's snapshot (and any undo) starts from the board as the user last saw it (§2.6).
        self.canvas_close_card_editor(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let number = state.add_card();
        self.log.event("canvas", &format!("added card {number}"));
        self.canvas_changed(cx);
    }

    /// Delete the selected node and every edge that touches it (item 12).
    pub(super) fn canvas_delete_card(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "delete card") {
            return;
        }
        // Commit an open card editor first (see `canvas_add_card`): deleting the very node being
        // edited then works naturally — its text is written, then the node and its edges go.
        self.canvas_close_card_editor(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(id) = state.delete_selected() else {
            return;
        };
        self.log.event("canvas", &format!("deleted card {id}"));
        self.canvas_changed(cx);
    }

    /// Link the first selected node to the next one selected (item 12).
    pub(super) fn canvas_link(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "link cards") {
            return;
        }
        // Commit an open card editor first (see `canvas_add_card`), so a link never starts from a
        // board whose visible card text is still only in the editor.
        self.canvas_close_card_editor(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        match state.link() {
            CanvasLink::Started => self.log.event("canvas", "link started"),
            CanvasLink::Added => {
                self.log.event("canvas", "arrow added");
                // Remembering which card the link starts from changes no document; adding the edge
                // does, so only that one arms a save.
                self.canvas_changed(cx);
                return;
            }
            CanvasLink::Ignored => {}
        }
        cx.notify();
    }

    /// Undo or redo one structural change on the active board (ticket §19 Q9). The history is the
    /// tab's own, so this never reaches a note's undo, and a board that is not the active tab cannot
    /// be changed from here.
    pub(super) fn canvas_undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, if redo { "redo" } else { "undo" }) {
            return;
        }
        // Commit first (§2.4): the commit takes its own snapshot, so the undo below steps back
        // over the text edit itself instead of stranding the editor over a restored document.
        // `CanvasTab::restore` also clears `editing`, so no editor can outlive its document.
        self.canvas_close_card_editor(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let changed = if redo {
            state.can_redo() && state.redo()
        } else {
            state.can_undo() && state.undo()
        };
        if !changed {
            // Nothing to restore: the log line stays the one a performed undo writes.
            self.log.event(
                "canvas",
                if redo {
                    "nothing to redo"
                } else {
                    "nothing to undo"
                },
            );
            cx.notify();
            return;
        }
        self.log.event("canvas", if redo { "redo" } else { "undo" });
        self.canvas_changed(cx);
    }

    /// Zoom the active board by one keyboard step about the client centre (D10). The
    /// editor is not closed or committed first: zoom writes no document, and the panel
    /// re-anchors from its card's live rect each frame. While a card editor is open the
    /// chords are suppressed outright — they stay the editor's own business (it binds no
    /// zoom chord, so its `ctrl+=` does what it did before this binding existed).
    fn canvas_zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "zoom canvas") {
            return;
        }
        if self
            .canvas
            .as_ref()
            .is_some_and(|state| state.editing.is_some())
        {
            return;
        }
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if !state.zoom_step_centre(factor) {
            return;
        }
        let percent = state.view.percent();
        self.log.event("canvas", &format!("zoom {:.0}%", percent));
        cx.notify();
    }

    /// `ctrl+=`: one step in (D10).
    pub(super) fn canvas_zoom_in(&mut self, cx: &mut Context<Self>) {
        self.canvas_zoom_by(CANVAS_ZOOM_STEP, cx);
    }

    /// `ctrl+-`: one step out (D10).
    pub(super) fn canvas_zoom_out(&mut self, cx: &mut Context<Self>) {
        self.canvas_zoom_by(1.0 / CANVAS_ZOOM_STEP, cx);
    }

    /// `ctrl+0`: fit the board to the window (D10), suppressed while a card editor is
    /// open exactly like the steps (see `canvas_zoom_by`).
    pub(super) fn canvas_zoom_fit(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "fit canvas") {
            return;
        }
        if self
            .canvas
            .as_ref()
            .is_some_and(|state| state.editing.is_some())
        {
            return;
        }
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if !state.fit_to_window() {
            return;
        }
        let percent = state.view.percent();
        self.log.event("canvas", &format!("zoom {:.0}%", percent));
        cx.notify();
    }

    /// The active board's zoom as a percentage, for the readout the toolbar-alignment
    /// slice draws (the PDF readout's source shape). 100 % with no board open.
    #[allow(dead_code)] // the zoom readout lands with that slice; the log line uses `view.percent`
    pub(super) fn canvas_zoom_percent(&self) -> f32 {
        self.canvas
            .as_ref()
            .map_or(100.0, |state| state.view.percent())
    }

    /// Open the floating text editor on card `id` (ticket §7 Q3, §17 C2's editor half). Only
    /// `text` nodes open one; a file, link, group or unknown card's double-click stays a no-op in
    /// this slice. Opening another card commits the one already open first; opening the card
    /// already being edited only refocuses its editor.
    pub(super) fn canvas_open_card_editor(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use regolith_markdown_editor_core::EditorMode;
        // The node's text as the board holds it now. A card that is gone, or is not a text card,
        // has nothing to edit here.
        let Some(text) = self.canvas.as_ref().and_then(|state| {
            state
                .doc
                .nodes
                .iter()
                .find(|node| node.id() == id)
                .and_then(|node| match node {
                    CanvasNode::Text(card) => Some(card.text.clone()),
                    _ => None,
                })
        }) else {
            return;
        };
        let already_editing = self
            .canvas
            .as_ref()
            .and_then(|state| state.editing.as_ref())
            .filter(|edit| edit.id == id)
            .map(|edit| edit.editor.clone());
        if let Some(editor) = already_editing {
            editor.update(cx, |ed, cx| ed.focus(window, cx));
            return;
        }
        // Another card is being edited: its text goes into its node before this one opens.
        self.canvas_close_card_editor(cx);
        // Build the editor directly, not through `new_tab_editor`: that subscribes
        // `EditorEvent::Changed` to the session (`push_editor_edits`, outline, autosave), all
        // three wrong for a card, whose text reaches the board only when the editor closes
        // (§2.1, §2.2). Only its setup half is replicated here.
        let placeholder = self.placeholder.clone();
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        let (mode, style) = (self.editor_mode, self.markdown_style.clone());
        editor.update(cx, |ed, cx| {
            // The editor keeps its own undo stack: with host history off, `ctrl-z` inside the card
            // undoes the card's own typing and never reaches the board's history (§2.4).
            ed.set_host_history(false);
            ed.set_normalize_math_on_edit(false);
            ed.set_read_only(mode == EditorMode::Reading, cx);
            if mode != EditorMode::Source {
                ed.set_markdown_style(style, cx);
            } else {
                ed.clear_markdown_style(cx);
            }
        });
        // The same block provider tab editors get, so a table, chart or maths block typed into a
        // card renders as it does in a note (§2.2).
        let (queue, views, hosts) = (
            self.blocks.clone(),
            self.block_views.clone(),
            self.block_hosts.clone(),
        );
        editor.update(cx, |ed, _| {
            ed.set_block_provider(move |kind, source, width| {
                let id =
                    queue
                        .borrow_mut()
                        .request(kind, source, f32::from(width).max(1.0) as u32)?;
                {
                    let mut hosts = hosts.borrow_mut();
                    record_block_host(&mut hosts, &id, BlockHost::CardEditor);
                }
                let views = views.borrow();
                views.get(&id).map(|(v, h)| (v.clone(), px(*h)))
            });
        });
        editor.update(cx, |ed, cx| {
            // Load the card's raw Markdown as it stands in the document: there is no session
            // document behind a card, so no `sync::editor_text` conversion applies, and untouched
            // text writes back byte-for-byte (§2.2).
            ed.set_text(text, cx);
            // The load is not an edit: nothing was typed, so nothing is queued.
            let _ = ed.take_edits();
            ed.focus(window, cx);
        });
        // No event subscription: with commit-on-close, `Changed` needs no handler, and link clicks
        // inside a card editor are dropped in this slice (§2.2).
        if let Some(state) = self.canvas.as_mut() {
            state.editing = Some(CanvasCardEdit {
                id: id.to_string(),
                editor,
                scroll: ScrollHandle::new(),
            });
        }
        cx.notify();
    }

    /// Close the floating card editor, writing its text into its node: one board undo step when
    /// the text changed, none when it did not (§2.2). This is the only path that writes card
    /// text, and it writes through the model (`CanvasTab::set_card_text`) only — never through a
    /// session, which a card has none of. Takes no `window`: callers that have one refocus the
    /// root themselves, since leaving a tab or saving has no window to refocus with.
    pub(super) fn canvas_close_card_editor(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(edit) = state.editing.take() else {
            return;
        };
        // Focus returns to the root on the next frame (see `canvas_refocus_root`):
        // without it, where focus lands when the editor unmounts is a race.
        self.canvas_refocus_root = true;
        let text = edit.editor.read(cx).text().to_string();
        let changed = state.set_card_text(&edit.id, &text);
        // The borrow of `self.canvas` ends above; the log and the save arming below need `self`.
        if changed {
            self.log
                .event("canvas", &format!("card text updated {}", edit.id));
            // Dirty by derivation plus autosave arming, exactly like a structural change (§2.2).
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("card text unchanged {}", edit.id));
            cx.notify();
        }
    }

    /// Whether a space keydown landed within the auto-repeat grace (300 ms — several
    /// repeat periods; measured flicker at integration, D305). The press consults this
    /// beside the held record so a repeat pair escaping GPUI's filter cannot flicker
    /// space-drag off mid-hold; a genuine release ages out of the grace in 300 ms.
    pub(super) fn canvas_space_recent_down(&self) -> bool {
        self.canvas_space_last_down
            .is_some_and(|at| at.elapsed() < Duration::from_millis(300))
    }

    /// Space counts as down for a press: held, or a keydown inside the repeat grace.
    pub(super) fn canvas_space_is_down(&self) -> bool {
        self.canvas_space_held || self.canvas_space_recent_down()
    }

    /// Whether space-drag pan may start from a left press now (D4). Two guards, both from
    /// evidence: a card editor open owns space as text (and the brief suppresses pan
    /// while it is open outright), and only the root focus may pan — when any other
    /// handle is focused (the note or card editor, a text box, a button that space
    /// would activate) the keyboard belongs to it. The root capture handler records
    /// space-down in `canvas_space_held`; this reads that record at press time, so a
    /// space typed into a field is never intercepted (the record is not acted on, and
    /// nothing stops its propagation).
    fn canvas_space_pan_allowed(&self, window: &Window) -> bool {
        let Some(state) = self.canvas.as_ref() else {
            return false;
        };
        if state.editing.is_some()
            || self.rename.is_some()
            || self.settings_open
            || self.tab().view != TabView::Canvas
        {
            return false;
        }
        self.focus.is_focused(window)
    }

    /// Begin a space pan from a left press, if one is allowed: `true` when the press was
    /// taken as a pan and the caller must not also treat it as a card press (no select,
    /// no drag, no double-click editor — a space-held press starts a pan even over a card).
    fn canvas_space_pan_press(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if ev.button != MouseButton::Left {
            return false;
        }
        if !self.canvas_space_is_down() || !self.canvas_space_pan_allowed(window) {
            return false;
        }
        let pointer = window_point(ev.position);
        if let Some(state) = self.canvas.as_mut() {
            state.begin_pan(pointer, true);
        }
        cx.notify();
        true
    }

    /// One press on a canvas card: commit another card's open editor, select this card, then
    /// either arm its SE-handle resize (an already-selected card's handle press, slice 3, which
    /// beats both branches below), arm its drag, or — on a text card's double-click — open the
    /// floating editor. Shared
    /// by the card's own bubble handler and a face's capture handler (spike): a press the face
    /// capture stops never reaches the bubble phase, so the capture handler runs this itself.
    /// The `stop_propagation` first line is the board guard both paths relied on (a double-click
    /// on a card must not add a card). A space-held press is taken as a pan before any of it
    /// (D4, see `canvas_space_pan_press`).
    pub(super) fn canvas_card_press(
        &mut self,
        press_id: &str,
        ev: &MouseDownEvent,
        is_text: bool,
        drag_ok: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        // Space+left-drag pans even from a card (D4): it is not a select, a drag start or a
        // double-click, and it never commits an open editor (suppressed while one is open).
        if self.canvas_space_pan_press(ev, window, cx) {
            return;
        }
        let pointer = window_point(ev.position);
        // A press on another card while one is being edited is outside its panel, so it commits
        // that editor first (§2.2); the panel itself occludes the card being edited, so this
        // press cannot land there.
        let editing_other = self.canvas.as_ref().is_some_and(|state| {
            state
                .editing
                .as_ref()
                .is_some_and(|edit| edit.id.as_str() != press_id)
        });
        if editing_other {
            self.canvas_close_card_editor(cx);
        }
        let mut open_editor = false;
        if let Some(state) = self.canvas.as_mut() {
            // The SE resize handle (slice 3), tested before the selection moves: it answers
            // only for the already-selected card, so the selecting press itself can never
            // resize, and a handle press beats the double-click editor below and the drag.
            // Inactive while a link is pending or this card's editor is open (D6; the panel
            // occludes its own card anyway) — `resize_handle_hit` carries those guards. An
            // open editor on ANOTHER card was committed above, as for every press.
            let resize_press = state.resize_handle_hit(press_id, pointer);
            state.selected = Some(press_id.to_string());
            if resize_press {
                // As the double-click branch below: a stale unmoved drag never survives a
                // press that means something else.
                state.drag = None;
                state.begin_resize(press_id, pointer);
            } else if ev.click_count == 2 && is_text {
                // The first click armed a drag that never moved (no snapshot was pushed): clear
                // it and open the editor instead (§2.5).
                state.drag = None;
                open_editor = true;
            } else if drag_ok {
                state.begin_drag(press_id, pointer);
            }
        }
        if open_editor {
            self.canvas_open_card_editor(press_id, window, cx);
        }
        cx.notify();
    }

    /// One left press inside a card face, routed by what it landed on. The face wrapper's
    /// capture handler calls this instead of `canvas_card_press` because the capture stop
    /// that keeps the face editor from taking caret/focus also suppresses the editor's own
    /// bubble mouse-down — the path a note uses to emit `OpenWikiLink`/`OpenLink` — so no
    /// editor event ever fires for a face press. The presentation-only editor reports the
    /// hit from its painted geometry (`presentation_hit_at`, the same precedence its own
    /// mouse-down uses), and this routes it:
    ///
    /// - task checkbox (single click): the flipped card text writes through
    ///   `set_card_text` as one board undo step — unless Reading mode, where a read-only
    ///   note editor refuses its checkbox too, so the press is an ordinary card press.
    /// - link (single click, no shift/control, as in a note): followed through the note
    ///   paths (`follow_wiki_link` / `follow_link_url`), which commit any open card
    ///   editor first via `leave_active_tab`. The press is consumed, as a note's link
    ///   press places no caret.
    /// - block overlay: not consumed here. The press bubbles to the face twin's row
    ///   handlers (queuing an origin-tagged action) and then, last, to the card's own
    ///   bubble press as the backstop — a press over a block is never a dead zone.
    /// - anything else, and every double-click: `canvas_card_press` (select / drag /
    ///   double-click-to-edit), exactly as a press on the raw label always behaved.
    ///
    /// Deviations from note semantics, recorded: a double-click on a link opens the card
    /// editor instead of selecting the word (the face's established double-click
    /// gesture); a shift/control press is a plain card press (a face has no selection to
    /// extend); a checkbox toggle does not select the card.
    pub(super) fn canvas_face_press(
        &mut self,
        press_id: &str,
        editor: &Entity<EditorState>,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use regolith_markdown_editor_core::EditorMode;
        // Space+left-drag pans from a face too (D4), before any link/checkbox routing: the
        // press belongs to the board, not to what the face painted under it.
        if self.canvas_space_pan_press(ev, window, cx) {
            return;
        }
        // The SE resize handle is painted over the face's corner (slice 3), and this capture
        // handler runs before the card's bubble press — GPUI dispatch is capture (back-to-
        // front) then bubble, each gated on its own hitbox, so a handle press on a faced card
        // reaches here first and a checkbox/link under the corner must not steal it. Delegate
        // to the one press path, which re-tests the handle after committing any other editor.
        let handle_press = self
            .canvas
            .as_ref()
            .is_some_and(|state| state.resize_handle_hit(press_id, window_point(ev.position)));
        if handle_press {
            self.canvas_card_press(press_id, ev, true, true, window, cx);
            return;
        }
        if ev.click_count != 1 || ev.modifiers.shift || ev.modifiers.control {
            self.canvas_card_press(press_id, ev, true, true, window, cx);
            return;
        }
        let hit = editor.read(cx).presentation_hit_at(ev.position);
        match hit {
            Some(PresentationHit::Checkbox(text)) => {
                if !face_checkbox_may_write(self.editor_mode == EditorMode::Reading) {
                    self.canvas_card_press(press_id, ev, true, true, window, cx);
                    return;
                }
                cx.stop_propagation();
                let changed = self
                    .canvas
                    .as_mut()
                    .is_some_and(|state| state.set_card_text(press_id, &text));
                if changed {
                    self.log
                        .event("canvas", &format!("card face checkbox toggled {press_id}"));
                    self.canvas_changed(cx);
                } else {
                    cx.notify();
                }
            }
            Some(PresentationHit::WikiLink(target)) => {
                cx.stop_propagation();
                self.log
                    .event("canvas", &format!("card face followed wiki-link {target}"));
                self.follow_wiki_link(&target, cx);
            }
            Some(PresentationHit::UrlLink(url)) => {
                cx.stop_propagation();
                self.log
                    .event("canvas", &format!("card face followed link {url}"));
                self.follow_link_url(&url, cx);
            }
            // Let it bubble: twin row handlers first, the card press last (backstop).
            Some(PresentationHit::Block) => {}
            None => self.canvas_card_press(press_id, ev, true, true, window, cx),
        }
    }

    /// Spike: keep one read-only rendered face per non-empty text card in step with its node.
    /// A missing face is built from the floating editor's setup half (`canvas_open_card_editor`)
    /// minus the focus and the subscription, with a display-only block provider (below), and
    /// is always read-only; a stale face is reloaded with `set_text` (never through a session
    /// — there is none behind a card, P2). Source mode drops every face: the pane then draws
    /// the raw label, as today. Runs at the top of `canvas_pane`, which now takes the window
    /// for exactly this.
    pub(super) fn canvas_sync_faces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        if self.editor_mode == EditorMode::Source {
            if let Some(state) = self.canvas.as_mut() {
                state.faces.clear();
            }
            return;
        }
        let style = self.markdown_style.clone();
        // The zoom faces sync at (D8): taken with the wanted ids so the borrow ends
        // before any editor is built or reloaded.
        let scale = self
            .canvas
            .as_ref()
            .map_or(1.0, |state| state.view.scale_or_one());
        // The wanted ids, taken out so the document borrow ends before any editor is built or
        // reloaded; each id's text comes from the model's own decision below.
        let wanted: Vec<String> = match self.canvas.as_ref() {
            Some(state) => face_wanted_ids(&state.doc),
            None => return,
        };
        if let Some(state) = self.canvas.as_mut() {
            state.retain_faces();
        }
        for id in wanted {
            // A face in step is skipped; a missing or stale one falls through with the node's
            // text to load.
            let Some(text) = self
                .canvas
                .as_ref()
                .and_then(|state| state.face_needs_sync(&id))
            else {
                // Text in step, but the zoom may have moved (D8): the face inherits its
                // size from the card div, so it re-measures at the new size with no
                // reload — recording the scale is the whole sync.
                if self
                    .canvas
                    .as_ref()
                    .is_some_and(|state| state.face_scale_needs_sync(&id))
                    && let Some(state) = self.canvas.as_mut()
                {
                    state.mark_face_scale_synced(&id);
                }
                continue;
            };
            let existing = self
                .canvas
                .as_ref()
                .and_then(|state| state.faces.get(&id))
                .map(|face| face.editor.clone());
            match existing {
                Some(editor) => {
                    editor.update(cx, |ed, cx| {
                        ed.set_text(text.clone(), cx);
                        let _ = ed.take_edits();
                    });
                    if let Some(state) = self.canvas.as_mut()
                        && let Some(face) = state.faces.get_mut(&id)
                    {
                        face.synced_text = text;
                        face.synced_scale = scale;
                    }
                    self.log.event("canvas", &format!("card face updated {id}"));
                }
                None => {
                    // No placeholder: a face exists only for non-blank text, so there is no
                    // empty-card prompt to show. No focus call either — the face must never
                    // become the keyboard target; its wrapper stops its presses in capture.
                    let editor = cx.new(|cx| EditorState::new(window, cx));
                    // Block provider as in a note, but through the face twins: a fenced
                    // block draws through the same queue and cards, and its row clicks
                    // queue origin-tagged actions (`from_face`) the window performs under
                    // the canvas-tab guards — the wrapper lets block presses bubble to
                    // the twin (see `canvas_face_press`). A `[TOC]` is refused outright: `BlockViews`
                    // holds one outline, the active tab editor's (`refresh_outline`), so a
                    // face would show another document's headings — and its rows would jump
                    // that dormant editor. The raw line shows instead.
                    let (queue, views, hosts, face_host) = (
                        self.blocks.clone(),
                        self.face_block_views.clone(),
                        self.block_hosts.clone(),
                        BlockHost::Face(id.clone()),
                    );
                    editor.update(cx, |ed, _| {
                        ed.set_block_provider(move |kind, source, width| {
                            if kind == TOC_KIND {
                                return None;
                            }
                            let card_id = queue.borrow_mut().request(
                                kind,
                                source,
                                f32::from(width).max(1.0) as u32,
                            )?;
                            {
                                let mut hosts = hosts.borrow_mut();
                                record_block_host(&mut hosts, &card_id, face_host.clone());
                            }
                            let views = views.borrow();
                            views.get(&card_id).map(|(v, h)| (v.clone(), px(*h)))
                        });
                    });
                    editor.update(cx, |ed, cx| {
                        ed.set_host_history(false);
                        ed.set_normalize_math_on_edit(false);
                        ed.set_read_only(true, cx);
                        // Presentation-only (engine flag, default off — tab and floating
                        // editors never set it): no caret/focus/selection by any path, the
                        // block overlays stop occluding so presses over blocks reach the
                        // wrapper below, and no I-beam/multiline-input a11y node. The
                        // wrapper routes presses from `presentation_hit_at` instead.
                        ed.set_presentation_only(true, cx);
                        ed.set_markdown_style(style.clone(), cx);
                        ed.set_text(text.clone(), cx);
                        let _ = ed.take_edits();
                    });
                    if let Some(state) = self.canvas.as_mut() {
                        state.faces.insert(
                            id.clone(),
                            CanvasCardFace {
                                synced_text: text,
                                synced_scale: scale,
                                editor,
                                scroll: ScrollHandle::new(),
                            },
                        );
                    }
                    self.log.event("canvas", &format!("card face updated {id}"));
                }
            }
        }
    }

    /// The canvas view: the board's nodes and the edges between them (item 12). C2 draws a `.canvas`
    /// document and edits its text cards (add, move, delete, link, per-tab undo); pan and zoom are
    /// gestures over the slice-1 viewport (middle/space-drag, wheel, `ctrl+=`/`ctrl+-`/`ctrl+0`),
    /// and SE-handle resizing of the selected card (slice 3, every frame kind). Saving the board
    /// is the window's (`save_canvas`), because it goes through the session like a note's.
    pub(super) fn canvas_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        {
            let Some(state) = self.canvas.as_ref() else {
                return div()
                    .flex_1()
                    .p_6()
                    .child(self.msg("canvas.none_open"))
                    .into_any_element();
            };
            // A damaged board is a readable message, never a panic and never a silently empty board.
            if let Some(error) = state.error.as_ref() {
                return div()
                    .flex_1()
                    .p_6()
                    .child(self.msgf("canvas.unshowable", &[("error", error)]))
                    .into_any_element();
            }
        }
        // First paint with a measured surface decides the first view (D2): fit to the
        // window, capped at 100 %, unless the store already decided it (D1). Runs before
        // the faces sync, so faces are created at the fitted zoom.
        if let Some(state) = self.canvas.as_mut() {
            state.fit_view_if_needed();
        }
        // Spike: build/resync the rendered faces before drawing. This is the window-taking step
        // face creation needs; it runs before the immutable borrow the drawing below reads.
        self.canvas_sync_faces(window, cx);
        let state = self.canvas.as_ref().expect("checked above");
        let nodes = state.doc.nodes.clone();
        let edges = state.doc.edges.clone();
        let selected = state.selected.clone();
        let link_from = state.link_from.clone();
        let linking = link_from.is_some();
        // The floating editor's panel, with its card's frame: re-derived every frame from the
        // node's live rect, so it follows the card if a later viewport replaces the shift hack
        // below (§2.5). Extracted here because the panel is drawn after the node loop.
        let editing_panel: Option<(Entity<EditorState>, ScrollHandle, f32, f32, f32, f32)> =
            state.editing.as_ref().and_then(|edit| {
                let rect = nodes
                    .iter()
                    .find(|node| node.id() == edit.id)
                    .and_then(CanvasNode::rect)?;
                Some((
                    edit.editor.clone(),
                    edit.scroll.clone(),
                    rect.x as f32,
                    rect.y as f32,
                    rect.width.max(24) as f32,
                    rect.height.max(18) as f32,
                ))
            });
        // The board's pan and zoom (pan/zoom slice 1): every board coordinate below goes
        // through this one transform — `screen = board * scale + pan` — replacing the
        // 1:1 shift hack that used to lift negative-coordinate boards into view. A
        // restored or fitted view already accounts for negative boards (D1/D2); the
        // identity view is only what the very first, unmeasured frame draws.
        let view = state.view;
        // An edge ends where its node's side says, or at the node's centre when no side is named.
        let endpoint = |node_id: &str, side: Option<&Side>| -> Option<(f32, f32)> {
            let rect = nodes
                .iter()
                .find(|node| node.id() == node_id)
                .and_then(CanvasNode::rect)?;
            let (x, y) = (rect.x as f32, rect.y as f32);
            let (w, h) = (rect.width as f32, rect.height as f32);
            let (board_x, board_y) = match side {
                Some(Side::Top) => (x + w / 2.0, y),
                Some(Side::Right) => (x + w, y + h / 2.0),
                Some(Side::Bottom) => (x + w / 2.0, y + h),
                Some(Side::Left) => (x, y + h / 2.0),
                _ => (x + w / 2.0, y + h / 2.0),
            };
            Some(view.to_screen(board_x, board_y))
        };
        let lines: Vec<(f32, f32, f32, f32)> = edges
            .iter()
            .filter_map(|edge| {
                let (x1, y1) = endpoint(&edge.from_node, edge.from_side.as_ref())?;
                let (x2, y2) = endpoint(&edge.to_node, edge.to_side.as_ref())?;
                Some((x1, y1, x2, y2))
            })
            .collect();
        // The wheel guard's rects for this frame (D3): the faced cards and the open
        // panel, in board-local screen pixels. GPUI's own scroll listeners do not stop
        // propagation, so a wheel over a face reaches this board's handler too — the
        // ruling in `canvas_wheel_action` is what keeps the board still there.
        let faced_rects = state.faced_card_rects();
        let panel_rect = state.editing_panel_rect();
        let mut board = div()
            .id("canvas-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(rgb(p.background))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                let pointer = window_point(ev.position);
                if let Some(state) = this.canvas.as_mut() {
                    // A pan in progress owns the move (middle or space segment); a card
                    // drag never runs under one, and vice versa (the presses that start
                    // each are exclusive, see `canvas_space_pan_press`). A resize owns the
                    // move over a drag likewise: the handle press armed it instead of a drag.
                    if state.pan_to(pointer) || state.resize_to(pointer) || state.drag_to(pointer) {
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    let mut moved_card = false;
                    let mut panned = false;
                    if let Some(state) = this.canvas.as_mut() {
                        moved_card = state.finish_drag();
                        panned = state.finish_space_pan();
                    }
                    // A resize release logs and arms the save inside the finish (shared with
                    // the up-out and Esc finishers); the three gestures are exclusive here, so
                    // at most one branch below also runs.
                    let resized = this.canvas_finish_resize(cx);
                    if !resized && moved_card {
                        this.log.event("canvas", "card moved");
                        // The move changed the document: save it by the save setting (Q10).
                        this.canvas_changed(cx);
                    } else if !resized && panned {
                        // A pan moves no document: log it once and repaint, never save.
                        this.log.event("canvas", "panned");
                        cx.notify();
                    }
                }),
            )
            // A space pan (or a resize, slice 3) released off the board ends the same way
            // (the card drag keeps its existing board-only finish above). The resize finish
            // is take-idempotent, so an up-out after the up cannot double-log.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.canvas_finish_resize(cx) {
                        return;
                    }
                    if this
                        .canvas
                        .as_mut()
                        .is_some_and(CanvasTab::finish_space_pan)
                    {
                        this.log.event("canvas", "panned");
                        cx.notify();
                    }
                }),
            )
            // Middle-drag pan (D4): the press begins it here on empty board and on
            // non-face cards (their presses are left-only and bubble), the face wrapper
            // begins it in capture over a face, and moves/release finish it above.
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    let pointer = window_point(ev.position);
                    if let Some(state) = this.canvas.as_mut() {
                        state.begin_pan(pointer, false);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.canvas.as_mut().is_some_and(CanvasTab::finish_pan) {
                        this.log.event("canvas", "panned");
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.canvas.as_mut().is_some_and(CanvasTab::finish_pan) {
                        this.log.event("canvas", "panned");
                        cx.notify();
                    }
                }),
            )
            // The wheel (D3): ctrl/cmd zooms at the cursor, plain/shift pans — unless a
            // face or the panel under the cursor owns the wheel (see `faced_rects`).
            .on_scroll_wheel(
                cx.listener(move |this, ev: &ScrollWheelEvent, _window, cx| {
                    let pointer = window_point(ev.position);
                    let (origin_x, origin_y, client_w, client_h) = match this.canvas.as_ref() {
                        Some(state) => state.client.get(),
                        None => return,
                    };
                    if client_w <= 1.0 || client_h <= 1.0 {
                        return;
                    }
                    let local = (pointer.0 - origin_x, pointer.1 - origin_y);
                    let over_face = faced_rects
                        .iter()
                        .any(|rect| screen_rect_contains(*rect, local.0, local.1));
                    let over_panel =
                        panel_rect.is_some_and(|rect| screen_rect_contains(rect, local.0, local.1));
                    let delta = ev.delta.pixel_delta(px(16.));
                    let action = canvas_wheel_action(
                        ev.modifiers.control || ev.modifiers.platform,
                        ev.modifiers.shift,
                        f32::from(delta.x),
                        f32::from(delta.y),
                        over_face,
                        over_panel,
                    );
                    match action {
                        CanvasWheelAction::ScrollableOnly => {}
                        CanvasWheelAction::Pan { dx, dy } => {
                            if let Some(state) = this.canvas.as_mut() {
                                state.wheel_pan(dx, dy);
                            }
                            cx.notify();
                        }
                        CanvasWheelAction::Zoom(factor) => {
                            if factor == 1.0 {
                                return;
                            }
                            let Some(state) = this.canvas.as_mut() else {
                                return;
                            };
                            state.zoom_at_pointer(factor, pointer.0, pointer.1);
                            let percent = state.view.percent();
                            this.log.event("canvas", &format!("zoom {:.0}%", percent));
                            cx.notify();
                        }
                    }
                }),
            )
            // SURF-9 (D260): a double-click on the board adds a card (a card's own press stops here first).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    // Space+left-drag pans from empty board too (D4), and must not commit
                    // the editor or arm the double-click below.
                    if this.canvas_space_pan_press(ev, window, cx) {
                        return;
                    }
                    // A press outside the open card editor's panel commits and closes it (§2.2);
                    // the press that closes it does not also add a card.
                    let was_editing = this
                        .canvas
                        .as_ref()
                        .is_some_and(|state| state.editing.is_some());
                    if was_editing {
                        this.canvas_close_card_editor(cx);
                        this.focus.focus(window, cx);
                    }
                    if ev.click_count == 2 && !was_editing {
                        this.log.event("canvas", "double-click on the board");
                        this.canvas_add_card(cx);
                    }
                }),
            );
        // SURF-9 (D260): a dot grid in the subtle border colour, under everything. The
        // grid rides the viewport now: dots sit on board points 12 px past each 24 px
        // multiple, so at 100 % with no pan they land exactly where the screen-space
        // grid always put them (12, 36, 60…). The prepaint also records the board
        // surface (origin and size, window pixels) into the tab's `client` cell — the
        // graph's `map_size` pattern: when it changes, notify once so the next frame
        // fits (first paint) and the panel clamp sees the true size.
        let dot = p.border_subtle;
        let client = Rc::clone(&state.client);
        let me = cx.entity_id();
        board = board.child(
            canvas(
                move |bounds, _window, cx| {
                    let measured = (
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    );
                    let known = client.get();
                    if measured.2 > 1.0
                        && measured.3 > 1.0
                        && ((measured.0 - known.0).abs() > 0.5
                            || (measured.1 - known.1).abs() > 0.5
                            || (measured.2 - known.2).abs() > 0.5
                            || (measured.3 - known.3).abs() > 0.5)
                    {
                        client.set(measured);
                        cx.notify(me);
                    }
                },
                move |bounds, _state, window, _cx| {
                    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    let spacing = 24.0 * view.scale_or_one();
                    // Below ~6 px the dots merge into a solid field; the grid is
                    // decoration, so it simply stops (the plan's proposed fade).
                    if spacing < 6.0 {
                        return;
                    }
                    let first_x = (12.0 * view.scale_or_one() + view.pan_x).rem_euclid(spacing);
                    let first_y = (12.0 * view.scale_or_one() + view.pan_y).rem_euclid(spacing);
                    let mut y = first_y;
                    while y < h {
                        let mut x = first_x;
                        while x < w {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                                    size(px(2.), px(2.)),
                                ),
                                rgb(dot),
                            ));
                            x += spacing;
                        }
                        y += spacing;
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        if nodes.is_empty() {
            board = board.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.msg("canvas.empty_hint")),
            );
        }
        // Edges first, so cards paint above their ends.
        if !lines.is_empty() {
            board = board.child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2) in lines.clone() {
                            // Stroke in board units (D8): 2 board px at every zoom, so
                            // 100 % keeps today's px(2.) exactly.
                            let mut path = PathBuilder::stroke(px(2.0 * view.scale_or_one()));
                            path.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                            path.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(p.accent));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        // Array order is z-order: the first node is the bottom-most, which puts a group behind the
        // cards it holds without a second pass.
        for (index, node) in nodes.iter().enumerate() {
            if let CanvasNode::Unknown(value) = node {
                let number = |key: &str, fallback: i64| {
                    value
                        .get(key)
                        .and_then(|v| v.as_f64())
                        .map(|v| v.round() as i64)
                        .unwrap_or(fallback)
                };
                let rect = CanvasRect::new(
                    number("x", 0),
                    number("y", 0),
                    number("width", CANVAS_CARD_WIDTH),
                    number("height", CANVAS_CARD_HEIGHT),
                );
                let kind = value
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                let id = node.id();
                let label = if id.is_empty() {
                    format!("Unknown {kind} node")
                } else {
                    format!("Unknown {kind} node {id}")
                };
                // A neutral placeholder kept on save: it is never turned into editable data.
                let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
                let (width, height) =
                    view.size(rect.width.max(60) as f32, rect.height.max(30) as f32);
                board = board.child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .p_2()
                        .border_1()
                        .border_color(rgb(p.border_subtle))
                        .bg(rgb(p.surface))
                        .text_size(TypeRole::Caption.size(&self.metrics) * view.scale_or_one())
                        .text_color(rgb(p.muted))
                        .overflow_hidden()
                        .child(label),
                );
                continue;
            }
            let Some(rect) = node.rect() else {
                continue;
            };
            let id = node.id().to_string();
            let chosen = selected.as_deref() == Some(id.as_str());
            let source = link_from.as_deref() == Some(id.as_str());
            let (label, is_group, drag_ok, is_text) = match node {
                CanvasNode::Text(card) => (
                    if card.text.trim().is_empty() {
                        "(empty card)".to_string()
                    } else {
                        card.text.clone()
                    },
                    false,
                    true,
                    true,
                ),
                // Every framed kind drags and resizes now (D6, slice 3); only text opens the
                // floating editor on a double-click. Unknown nodes never reach here.
                CanvasNode::File(card) => (
                    card.file
                        .rsplit('/')
                        .next()
                        .unwrap_or(card.file.as_str())
                        .to_string(),
                    false,
                    true,
                    false,
                ),
                CanvasNode::Link(card) => (card.url.clone(), false, true, false),
                CanvasNode::Group(card) => (
                    card.label.clone().unwrap_or_else(|| "Group".to_string()),
                    true,
                    true,
                    false,
                ),
                // Unknown nodes were drawn above.
                CanvasNode::Unknown(_) => continue,
            };
            let border = if source {
                0x00aa00
            } else if chosen {
                p.accent
            } else if is_group {
                p.border_subtle
            } else {
                p.border
            };
            let press_id = id;
            // Spike face: a non-empty text card draws its read-only face editor instead of the
            // raw label (Source mode has no faces — the map is cleared there — and the card
            // being edited keeps the label, hidden under its occluding panel). The card's own
            // styles below still set size and colour; the face inherits the text size.
            let face = if is_text
                && !state
                    .editing
                    .as_ref()
                    .is_some_and(|edit| edit.id.as_str() == press_id.as_str())
            {
                state.face_for(&press_id)
            } else {
                None
            };
            let face_press_id = press_id.clone();
            let face_editor = face.as_ref().map(|(editor, _)| editor.clone());
            // The element id is the node's draw index, not its document id: the inventory gate
            // reads this family (`canvas-card`) and the press carries the document id below.
            let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
            let (width, height) = view.size(rect.width.max(24) as f32, rect.height.max(18) as f32);
            let mut card = div()
                .id(("canvas-card", index))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .p_2()
                .border_2()
                .border_color(rgb(border))
                .bg(rgb(if is_group {
                    mix(p.background, p.surface, 0.5)
                } else {
                    p.surface
                }))
                // Text in board units (D8): the card's size times the zoom, so a face
                // inherits a size that scales with its card instead of overflowing a
                // fitted-down card at window size. At 100 % this is today's size
                // exactly. The floating editor panel below is chrome and does not scale.
                .text_size(
                    (if is_group {
                        TypeRole::Caption.size(&self.metrics)
                    } else {
                        self.metrics.text(1)
                    }) * view.scale_or_one(),
                )
                .text_color(rgb(if is_group { p.muted } else { p.text }))
                .when(is_group, |card| card.flex().items_start().justify_start())
                .overflow_hidden()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.canvas_card_press(&press_id, ev, is_text, drag_ok, window, cx);
                    }),
                );
            card = if let Some((editor, scroll)) = face {
                // The face's scroll wrapper (the floating panel's pattern, bounded to the card
                // interior): long text scrolls inside the card instead of painting over it.
                // Its capture handler stops a press before it can reach the face editor —
                // GPUI dispatch runs capture first and a stop there skips the whole bubble
                // phase, auto-focus included — and routes the press itself
                // (`canvas_face_press`: card press, link follow, checkbox toggle; block
                // presses alone bubble through, now that presentation mode de-occludes the
                // editor's block overlays). A middle press begins a board pan here (D4);
                // other non-left presses are stopped inert: a right-click must not
                // focus the face either.
                card.child(
                    div()
                        .id(("canvas-card-face", index))
                        .capture_any_mouse_down(cx.listener(
                            move |this, ev: &MouseDownEvent, window, cx| {
                                if ev.button == MouseButton::Left {
                                    // A face exists whenever this handler is drawn, so the
                                    // editor clone is present; the fallback is the plain
                                    // card press the wrapper ran before interactive faces.
                                    match &face_editor {
                                        Some(editor) => this.canvas_face_press(
                                            &face_press_id,
                                            editor,
                                            ev,
                                            window,
                                            cx,
                                        ),
                                        None => this.canvas_card_press(
                                            &face_press_id,
                                            ev,
                                            true,
                                            true,
                                            window,
                                            cx,
                                        ),
                                    }
                                } else if ev.button == MouseButton::Middle {
                                    // Middle-drag pan (D4) begins here: the capture stop
                                    // keeps the board's own middle handler from also
                                    // seeing the press, and keeps focus off the face.
                                    cx.stop_propagation();
                                    let pointer = window_point(ev.position);
                                    if let Some(state) = this.canvas.as_mut() {
                                        state.begin_pan(pointer, false);
                                    }
                                    cx.notify();
                                } else {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .track_scroll(&scroll)
                        .size_full()
                        .min_h(px(0.))
                        .overflow_y_scroll()
                        .child(div().child(editor)),
                )
            } else {
                card.child(label)
            };
            // The SE resize handle (slice 3, D5): a fixed window-pixel square inside the
            // selected card's bottom-right corner, painted last so it sits over the face.
            // It carries no press routing of its own — the press is tested in the card's one
            // `on_mouse_down` (`canvas_card_press`, and the face capture's delegation) — the
            // inert `on_mouse_down` only names it for the control inventory
            // (`scripts/inventory_controls.py` reads an id plus a press handler; an empty
            // handler stops nothing, so the press still bubbles to the card's test). Absent
            // while a link is pending (D6: inactive then), and on an unselected card there
            // is no handle to paint.
            if chosen && !linking {
                card = card.child(
                    div()
                        .id(("canvas-card-resize", index))
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .w(px(CANVAS_RESIZE_HANDLE_PX))
                        .h(px(CANVAS_RESIZE_HANDLE_PX))
                        .border_2()
                        .border_color(rgb(p.accent))
                        .bg(rgb(p.surface))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, _| {}),
                );
            }
            board = board.child(card);
        }
        // The floating card editor (§2.5): a panel anchored on its card's current rect
        // through the viewport, sized by the card's scaled footprint (D9) — minimum
        // 400x200 window px so the editor stays readable, maximum the board surface
        // less a 24 px margin so it never spills off the board it occludes. The editor
        // text inside stays window pixels: the panel is chrome, not board content. It
        // occludes the board, so a press inside it never starts a drag or adds a card;
        // a press outside commits (above). (`CanvasTab::editing_panel_rect` mirrors this
        // sizing for the wheel guard; keep the two in step.)
        if let Some((editor, scroll, x, y, w, h)) = editing_panel {
            let (anchor_x, anchor_y) = view.to_screen(x, y);
            let (foot_w, foot_h) = view.size(w, h);
            let (_, _, client_w, client_h) = state.client.get();
            let panel_w = foot_w.max(400.0).min(if client_w > 48.0 {
                client_w - 24.0
            } else {
                f32::INFINITY
            });
            let panel_h = foot_h.max(200.0).min(if client_h > 48.0 {
                client_h - 24.0
            } else {
                f32::INFINITY
            });
            board = board.child(
                div()
                    .id("canvas-card-editor")
                    .occlude()
                    .capture_any_mouse_down(
                        cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                    )
                    .absolute()
                    .left(px(anchor_x))
                    .top(px(anchor_y))
                    .w(px(panel_w))
                    .h(px(panel_h))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .bg(rgb(p.surface))
                    // A click inside the panel must not reach the board behind it.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(self.metrics.space(2))
                            .px(px(8.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(rgb(p.border_subtle))
                            .child(self.button(
                                "canvas-card-close",
                                Content::Label(self.msg("canvas.done")),
                                Variant::Secondary,
                                Size::Md,
                                ButtonState::default(),
                                act(|this, window, cx| {
                                    this.canvas_close_card_editor(cx);
                                    this.focus.focus(window, cx);
                                }),
                                cx,
                            )),
                    )
                    // Slice 4: the card editor's own formatting row, below the Done header and
                    // above the editor body. Built for the open card editor entity, so its toggle
                    // states read the card and its clicks dispatch through `run_format_button`
                    // (retargeted by `format_target`) onto the card. The room is the panel's own
                    // width (the `.w(px(panel_w))` above, less the same 16 + 40 the window
                    // bar subtracts): at 400 px the text, lists and blocks groups move to the
                    // `»` menu. The 400 px floor (raised from the slice-3 320 px at slice-4
                    // integration) is what overflow leaves behind plus the toggle: the history
                    // and heading groups never move (`overflow_groups`), and measured on the
                    // first slice-4 screenshot they plus their separators and the toggle draw
                    // ~360 px — wider than a 320 px panel, which spilled the toggle outside
                    // the panel border where it could not be clicked.
                    .children(self.formatting_bar_for(
                        &editor,
                        true,
                        (panel_w - 16.0 - 40.0).max(0.0),
                        cx,
                    ))
                    .child(
                        div()
                            .id("canvas-card-editor-scroll")
                            .track_scroll(&scroll)
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .child(div().px(px(10.)).py(px(8.)).child(editor)),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(self.metrics.space(2))
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(self.button(
                        "canvas-add",
                        Content::Label(self.msg("canvas.add_card")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(|this, _window, cx| this.canvas_add_card(cx)),
                        cx,
                    ))
                    .child(self.button(
                        "canvas-link",
                        Content::Label(if linking {
                            self.msg("canvas.link_pick_target")
                        } else {
                            self.msg("canvas.link")
                        }),
                        Variant::Toggle,
                        Size::Md,
                        ButtonState::on(linking),
                        act(|this, _window, cx| this.canvas_link(cx)),
                        cx,
                    ))
                    .child(self.button(
                        "canvas-delete",
                        Content::Label(self.msg("canvas.delete_card")),
                        Variant::Danger,
                        Size::Md,
                        ButtonState::disabled(selected.is_none()),
                        act(|this, _window, cx| this.canvas_delete_card(cx)),
                        cx,
                    )),
            )
            .child(board)
            .into_any_element()
    }
}
