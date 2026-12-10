//! The canvas and the diagram tabs.
//!
//! The canvas is a card board; the diagram pays the Mermaid/Excalidraw/draw.io source and export
//! path. Both are tab views and keep their state on the tab, so they share this module.

use super::*;

impl RootView {
    /// Open the canvas as a first-class tab (item 12).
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
            panel: None,
            foreign: None,
            loose: None,
            view: TabView::Canvas,
            collapsed: BTreeSet::new(),
        });
        self.log.event("canvas", "opened the canvas");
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
                .gap_2()
                .px(px(12.))
                .py(px(3.))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_size(self.metrics.text(2))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(self.msgf("diagram.title", &[("kind", doc.label())])),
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
            .gap_2()
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(
                div()
                    .text_size(self.metrics.text(2))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.msgf("diagram.title", &[("kind", doc.label())])),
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
                    .gap_2()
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
                    .gap_2()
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

    /// Add a free-positioned card at the next grid slot (item 12).
    pub(super) fn canvas_add_card(&mut self, cx: &mut Context<Self>) {
        // MENU-2 item 6: the board is one window-wide state, so a row reached from a note would
        // otherwise change a board the user cannot see.
        if !self.surface_ready(TabView::Canvas, "add card") {
            return;
        }
        let n = self.canvas.next_id;
        let (col, row) = ((n % 4) as f32, (n / 4) as f32);
        self.canvas.cards.push(CanvasCard {
            id: n,
            x: 60.0 + col * 210.0,
            y: 60.0 + row * 130.0,
            text: format!("Card {}", n + 1),
        });
        self.canvas.next_id += 1;
        self.canvas.selected = Some(n);
        self.log.event("canvas", &format!("added card {}", n + 1));
        cx.notify();
    }

    /// Delete the selected card and every arrow that touches it (item 12).
    pub(super) fn canvas_delete_card(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "delete card") {
            return;
        }
        let Some(id) = self.canvas.selected else {
            return;
        };
        self.canvas.cards.retain(|c| c.id != id);
        self.canvas.arrows.retain(|a| a.from != id && a.to != id);
        self.canvas.selected = None;
        if self.canvas.link_from == Some(id) {
            self.canvas.link_from = None;
        }
        self.log
            .event("canvas", &format!("deleted card {}", id + 1));
        cx.notify();
    }

    /// Link the first selected card to the next one selected (item 12).
    pub(super) fn canvas_link(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "link cards") {
            return;
        }
        match self.canvas.link_from {
            None => {
                self.canvas.link_from = self.canvas.selected;
                if self.canvas.link_from.is_some() {
                    self.log.event("canvas", "link started");
                }
            }
            Some(from) => {
                if let Some(to) = self.canvas.selected
                    && from != to
                    && !self
                        .canvas
                        .arrows
                        .iter()
                        .any(|a| a.from == from && a.to == to)
                {
                    self.canvas.arrows.push(CanvasArrow { from, to });
                    self.log.event("canvas", "arrow added");
                }
                self.canvas.link_from = None;
            }
        }
        cx.notify();
    }

    /// The canvas view: draggable cards and the arrows between them (item 12).
    pub(super) fn canvas_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let cards: Vec<CanvasCard> = self.canvas.cards.clone();
        let arrows = self.canvas.arrows.clone();
        let selected = self.canvas.selected;
        let linking = self.canvas.link_from.is_some();
        let mut board = div()
            .id("canvas-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(rgb(p.background))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if let Some((id, sx, sy, cx0, cy0)) = this.canvas.drag {
                    let (x, y) = window_point(ev.position);
                    if let Some(card) = this.canvas.cards.iter_mut().find(|c| c.id == id) {
                        card.x = cx0 + x - sx;
                        card.y = cy0 + y - sy;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.canvas.drag.take().is_some() {
                        this.log.event("canvas", "card moved");
                        cx.notify();
                    }
                }),
            )
            // SURF-9 (D260): a double-click on the board adds a card (a card's own press stops here first).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if ev.click_count == 2 {
                        this.log.event("canvas", "double-click on the board");
                        this.canvas_add_card(cx);
                    }
                }),
            );
        // SURF-9 (D260): a 24 px dot grid in the subtle border colour, under everything.
        let dot = p.border_subtle;
        board = board.child(
            canvas(
                |_bounds, _window, _cx| (),
                move |bounds, _state, window, _cx| {
                    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    let mut y = 12.0;
                    while y < h {
                        let mut x = 12.0;
                        while x < w {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                                    size(px(2.), px(2.)),
                                ),
                                rgb(dot),
                            ));
                            x += 24.0;
                        }
                        y += 24.0;
                    }
                },
            )
            .absolute()
            .size_full(),
        );
        if cards.is_empty() {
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
        // Arrows first, so cards paint above their ends.
        let lines: Vec<(f32, f32, f32, f32)> = arrows
            .iter()
            .filter_map(|a| {
                let from = cards.iter().find(|c| c.id == a.from)?;
                let to = cards.iter().find(|c| c.id == a.to)?;
                Some((from.x + 75.0, from.y + 35.0, to.x + 75.0, to.y + 35.0))
            })
            .collect();
        if !lines.is_empty() {
            board = board.child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2) in lines.clone() {
                            let mut path = PathBuilder::stroke(px(2.));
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
        for card in &cards {
            let chosen = selected == Some(card.id);
            let linking_source = self.canvas.link_from == Some(card.id);
            let (x, y, id) = (card.x, card.y, card.id);
            let text = card.text.clone();
            board = board.child(
                div()
                    .id(("canvas-card", id))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(150.))
                    .h(px(70.))
                    .p_2()
                    .border_2()
                    .border_color(rgb(if linking_source {
                        0x00aa00
                    } else if chosen {
                        p.accent
                    } else {
                        p.border
                    }))
                    .bg(rgb(p.surface))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            // The board's double-click-to-add is for empty space only.
                            cx.stop_propagation();
                            let (px_, py) = window_point(ev.position);
                            this.canvas.selected = Some(id);
                            this.canvas.drag = Some((id, px_, py, x, y));
                            cx.notify();
                        }),
                    )
                    .child(text),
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
                    .gap_2()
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
                        ButtonState::disabled(self.canvas.selected.is_none()),
                        act(|this, _window, cx| this.canvas_delete_card(cx)),
                        cx,
                    )),
            )
            .child(board)
            .into_any_element()
    }
}
