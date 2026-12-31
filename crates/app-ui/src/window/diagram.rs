//! The canvas and the diagram tabs.
//!
//! The canvas is a card board; the diagram pays the Mermaid/Excalidraw/draw.io source and export
//! path. Both are tab views and keep their state on the tab, so they share this module.

use super::*;

use crate::inline_diagram::InlineDiagramTarget;
use regolith_markdown_diagram_view::canvas::{
    BackgroundStyle, CanvasDoc, CanvasNode, CanvasRect, EdgeEnd,
};

/// One edge as the pane paints it (C3): what the projection keeps of the document edge —
/// resolved colour, label and both ends' shapes, with endpoints already in board-local
/// screen pixels and the selection/hover answers folded in (the id itself is consumed
/// during projection, matching both). The old projection kept bare coordinates and dropped
/// exactly the fields this slice exists to draw.
struct CanvasEdgeLine {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    colour: u32,
    label: String,
    from_arrow: bool,
    to_arrow: bool,
    selected: bool,
    hovered: bool,
}

/// The picture elements a group's ready background draws behind its label (C6 groups, slice
/// 1b): one `img` of the cached PNG (the tree thumbnail's `Image::from_bytes` precedent, one
/// `Arc<Image>` shared by every element this call makes) fitted per `fit` into the group's
/// `box_w`×`box_h` screen rectangle. `Cover` fills the box and crops overflow (GPUI's
/// `ObjectFit::Cover`, centred — the `img` element paints only inside its own bounds, so the
/// crop is the box); `Ratio` fits the whole picture preserving aspect (`ObjectFit::Contain`,
/// centred, the group's plain fill showing in the letterbox); `Repeat` has no GPUI element
/// support, so it tiles: one filled `img` per [`group_background_tiles`] origin in a tile of
/// the picture's natural size (`png_size` of the cached PNG) times `scale`, the zoom — board
/// pixels are the format's natural size. An undecodable header or an over-cap grid answers no
/// elements, and the group keeps its plain fill. Every element is absolute inside the group
/// card (whose `overflow_hidden` clips a tile crossing its edge) and handler-free, so a press
/// over the picture still reaches the card's own press.
pub(super) fn group_background_elements(
    bytes: &Arc<Vec<u8>>,
    fit: GroupBackgroundFit,
    box_w: f32,
    box_h: f32,
    scale: f32,
) -> Vec<AnyElement> {
    let picture = Arc::new(Image::from_bytes(ImageFormat::Png, (**bytes).clone()));
    match fit {
        GroupBackgroundFit::Cover => vec![
            img(picture)
                .absolute()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
        ],
        GroupBackgroundFit::Ratio => vec![
            img(picture)
                .absolute()
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        ],
        GroupBackgroundFit::Repeat => {
            let Some((image_w, image_h)) = png_size(bytes) else {
                return Vec::new();
            };
            let (tile_w, tile_h) = (image_w as f32 * scale, image_h as f32 * scale);
            let Some(origins) = group_background_tiles(box_w, box_h, tile_w, tile_h) else {
                return Vec::new();
            };
            origins
                .into_iter()
                .map(|(x, y)| {
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(tile_w))
                        .h(px(tile_h))
                        .child(img(picture.clone()).size_full().object_fit(ObjectFit::Fill))
                        .into_any_element()
                })
                .collect()
        }
    }
}

impl RootView {
    /// Open-or-focus the canvas for the headless screenshot surface (item 12, ticket §6/§11, C4
    /// owner rulings 1/2/10). A canvas tab
    /// already open — in this pane, which is all `focus_existing_tab` searches, as before — is
    /// focused, pathless restored board included, and never replaced by the prompt. With no
    /// canvas tab open the command asks for a name (prefilled "Canvas", [`Self::canvas_open_create_prompt`]):
    /// Enter validates, writes the `.canvas` atomically at the vault root and opens it
    /// file-backed and clean; Esc cancels with no file and no tab. With no vault open there is
    /// nowhere to create the file, so the command refuses with a status reason and creates no
    /// pathless board (the pre-C4 fallback is gone from the command path; the model keeps the
    /// capability for direct construction in tests — see `req_canvas_2_an_unsaved_board_refuses_to_save`).
    #[cfg(feature = "screenshots")]
    pub(super) fn open_canvas_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Canvas {
            return;
        }
        if self.focus_existing_tab(TabView::Canvas, window, cx) {
            return;
        }
        self.new_canvas_file(window, cx);
    }

    /// New canvas (Canvas → New canvas): ask for a board name at the vault root, even when a
    /// canvas tab is already open, and refuse before the prompt when no vault is open.
    pub(super) fn new_canvas_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_canvas_file_in("", window, cx);
    }

    /// New canvas in `folder` (the files pane's folder menu): the same prompt, creating the
    /// board inside that folder instead of at the vault root.
    pub(super) fn new_canvas_file_in(
        &mut self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault_root.as_os_str().is_empty() || self.session_id.is_none() {
            self.log
                .event("canvas", "creation refused: no vault is open");
            self.status = self.msg("canvas.create_no_vault");
            cx.notify();
            return;
        }
        self.canvas_open_create_prompt(folder, window, cx);
    }

    /// Open the creation prompt (C4, ruling 1): a one-line text box prefilled "Canvas", following
    /// the sidebar property box's discipline exactly (`sidebar.rs` `start_property_edit` — create,
    /// `set_text`, subscribe Submit/Cancel, focus, store), with the D307 lessons applied: focus
    /// before the edit state is stored, and `focus_pending` so the next render refocuses the box
    /// if the press that opened it (a menu click, whose row unmounts on the same frame) dropped
    /// focus elsewhere. Re-pressing the command while the prompt is open only refocuses it.
    /// The bar itself is drawn at the top of the centre column (`canvas_create_bar`, mounted
    /// beside the rename bar): visible over any tab, anchored where the rename bar's error slot
    /// already taught the eye to look, with no board open to anchor a popover on.
    pub(super) fn canvas_open_create_prompt(
        &mut self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.canvas_create.as_mut() {
            state.folder = folder.to_string();
            state.focus_pending = true;
            let input = state.input.clone();
            input.update(cx, |b, cx| b.focus(window, cx));
            cx.notify();
            return;
        }
        let placeholder = self.msg("canvas.new_prompt");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        input.update(cx, |b, cx| b.set_text("Canvas", cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.canvas_submit_create_prompt(cx),
                TextBoxEvent::Cancel => this.canvas_cancel_create_prompt(cx),
                TextBoxEvent::Changed => {
                    // Typing after a refusal clears the error slot, as the rename bar does.
                    if let Some(state) = this.canvas_create.as_mut()
                        && state.error.is_some()
                    {
                        state.error = None;
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
        self.log.event("canvas", "create prompt opened");
        input.update(cx, |b, cx| b.focus(window, cx));
        self.canvas_create = Some(CanvasCreateState {
            input,
            folder: folder.to_string(),
            error: None,
            focus_pending: true,
        });
        // A commit elsewhere may have armed the root refocus; the box just focused must keep it.
        self.canvas_refocus_root = false;
        cx.notify();
    }

    /// Refuse the creation prompt's Enter (C4, ruling 2): the reason goes in the prompt's error
    /// slot, the prompt stays open with its text untouched, and the log line names the refusal.
    /// Nothing is written.
    pub(super) fn canvas_create_refuse(
        &mut self,
        message: String,
        log_line: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.canvas_create.as_mut() {
            state.error = Some(message);
        }
        self.log.event("canvas", log_line);
        cx.notify();
    }

    /// Enter in the creation prompt (C4, rulings 1/2/7): validate against the vault file list,
    /// then write the empty board atomically at the vault root and queue the file-backed tab to
    /// open on the next frame (the deferred hop, for the window `open_canvas_file` needs). A
    /// refusal — invalid name, collision, or a lost atomic-create race — keeps the prompt open
    /// with the reason in its error slot and writes nothing; no file is ever overwritten.
    pub(super) fn canvas_submit_create_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas_create.as_ref() else {
            return;
        };
        let raw = state.input.read(cx).text(cx);
        let folder = state.folder.clone();
        let existing: Vec<String> = self.files.iter().map(|p| p.as_str().to_string()).collect();
        let candidate = match new_canvas_name_in(&folder, &raw, &existing) {
            Ok(candidate) => candidate,
            Err(CanvasNewNameError::Empty) => {
                let message = self.msg("canvas.new_empty");
                self.canvas_create_refuse(message, "creation refused: empty name", cx);
                return;
            }
            Err(CanvasNewNameError::Invalid) => {
                let message = self.msg("canvas.new_invalid");
                let log_line = format!("creation refused {raw}: invalid name");
                self.canvas_create_refuse(message, &log_line, cx);
                return;
            }
            Err(CanvasNewNameError::AlreadyExists(name)) => {
                let message = self.msgf("canvas.new_exists", &[("name", &name)]);
                let log_line = format!("creation refused {name}: already exists");
                self.canvas_create_refuse(message, &log_line, cx);
                return;
            }
        };
        let Ok(path) = VaultPath::new(&candidate) else {
            let message = self.msg("canvas.new_invalid");
            let log_line = format!("creation refused {candidate}: invalid name");
            self.canvas_create_refuse(message, &log_line, cx);
            return;
        };
        let text = CanvasDoc::default().to_json_string();
        match create_canvas_file_atomic(&self.vault_root, &path, &text) {
            Ok(()) => {}
            Err(CanvasCreateError::AlreadyExists) => {
                // The backstop: the file appeared after the prompt's list check (or the list was
                // stale). Same inline refusal, prompt stays open, bytes untouched.
                let message = self.msgf("canvas.new_exists", &[("name", &candidate)]);
                let log_line = format!("creation refused {candidate}: already exists");
                self.canvas_create_refuse(message, &log_line, cx);
                return;
            }
            Err(CanvasCreateError::Io(reason)) => {
                let message = self.msgf(
                    "canvas.new_failed",
                    &[("name", &candidate), ("reason", &reason)],
                );
                let log_line = format!("creation failed {candidate}: {reason}");
                self.canvas_create_refuse(message, &log_line, cx);
                return;
            }
        }
        self.canvas_create = None;
        self.log.event("canvas", &format!("created {candidate}"));
        // The tree learns from the same fresh walk every other creation uses: `refresh_files`
        // lists the vault through the session, whose `list()` walks the disk, so the new board
        // is a tree row on the very next frame (and the watcher, which also polls, agrees).
        self.refresh_files();
        self.deferred.push(Deferred::OpenCreatedCanvas(path));
        cx.notify();
    }

    /// Esc in the creation prompt (C4, ruling 1): no file was written, no tab opens, and focus
    /// returns to the tab the prompt sat over on the next frame.
    pub(super) fn canvas_cancel_create_prompt(&mut self, cx: &mut Context<Self>) {
        if self.canvas_create.take().is_some() {
            self.canvas_create_refocus = true;
            self.log.event("canvas", "creation cancelled");
            cx.notify();
        }
    }

    /// The creation prompt bar (C4): the rename bar's mount and error slot, at the top of the
    /// centre column — the name label and box, then the hint, or the last refusal in the error
    /// colour while the prompt stays open. Mounted beside `rename_bar` in `view.rs`.
    pub(super) fn canvas_create_bar(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let state = self.canvas_create.as_ref()?;
        let p = self.palette;
        let (hint, error) = match &state.error {
            Some(error) => (error.clone(), true),
            None if state.folder.is_empty() => (self.msg("canvas.new_hint"), false),
            None => (self.msg("canvas.new_hint_folder"), false),
        };
        Some(
            div()
                .id("canvas-create-bar")
                .flex()
                .flex_col()
                .px(self.metrics.space(2))
                .py(self.metrics.space(1))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .text_color(rgb(p.text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(self.msg("canvas.new_prompt"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(28. * self.metrics.ui_scale))
                                .flex()
                                .items_center()
                                .px(px(8.))
                                .border_1()
                                .border_color(rgb(p.border_subtle))
                                .bg(rgb(p.background))
                                .track_focus(&state.input.read(cx).focus_handle(cx))
                                .focus(|s| s.border_color(rgb(p.focus)))
                                .child(state.input.clone()),
                        ),
                )
                .child(
                    div()
                        .text_color(rgb(if error { p.error } else { p.muted }))
                        .child(hint),
                ),
        )
    }

    /// Open the Add-link-card prompt (C6 link cards, D337): the create-canvas prompt's shape
    /// (`canvas_open_create_prompt`) carrying an address instead of a board name — an empty
    /// box (a prefilled `https://` would force select-all on every entry), focus before
    /// store, re-press refocuses. Guarded on the Canvas surface like every add (the palette
    /// reaches it without a menu), and commit-first at open so the board behind the bar is
    /// as last seen; the submit commits again before the add's own undo snapshot.
    pub(super) fn canvas_open_link_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "add link card") {
            return;
        }
        if let Some(state) = self.canvas_link_create.as_mut() {
            state.focus_pending = true;
            let input = state.input.clone();
            input.update(cx, |b, cx| b.focus(window, cx));
            cx.notify();
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let placeholder = self.msg("canvas.link_prompt");
        let input = cx.new(|cx| TextBox::new(placeholder, window, cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.canvas_submit_link_prompt(cx),
                TextBoxEvent::Cancel => this.canvas_cancel_link_prompt(cx),
                TextBoxEvent::Changed => {
                    // Typing after a refusal clears the error slot, as the creation prompt does.
                    if let Some(state) = this.canvas_link_create.as_mut()
                        && state.error.is_some()
                    {
                        state.error = None;
                        cx.notify();
                    }
                }
                _ => {}
            },
        )
        .detach();
        self.log.event("canvas", "link prompt opened");
        input.update(cx, |b, cx| b.focus(window, cx));
        self.canvas_link_create = Some(CanvasLinkCreateState {
            input,
            error: None,
            focus_pending: true,
        });
        // A commit elsewhere may have armed the root refocus; the box just focused must keep it.
        self.canvas_refocus_root = false;
        cx.notify();
    }

    /// Refuse the link prompt's Enter (D337): the reason goes in the prompt's error slot,
    /// the prompt stays open with its text untouched, and the log line names the refusal.
    /// Nothing is added to the board.
    pub(super) fn canvas_link_create_refuse(
        &mut self,
        message: String,
        log_line: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.canvas_link_create.as_mut() {
            state.error = Some(message);
        }
        self.log.event("canvas", log_line);
        cx.notify();
    }

    /// Enter in the link prompt (D337): validate the typed address against the same
    /// allowlist activation uses (`new_link_card_url`), then add the card at the visible
    /// centre as one board undo step, commit-first exactly like `canvas_add_group`. A
    /// refusal keeps the prompt open with the reason in its error slot.
    pub(super) fn canvas_submit_link_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas_link_create.as_ref() else {
            return;
        };
        let raw = state.input.read(cx).text(cx);
        let url = match new_link_card_url(&raw) {
            Ok(url) => url,
            Err(LinkCardUrlError::Empty) => {
                let message = self.msg("canvas.link_empty");
                self.canvas_link_create_refuse(message, "link creation refused: empty address", cx);
                return;
            }
            Err(LinkCardUrlError::Invalid) => {
                let message = self.msg("canvas.link_invalid");
                let log_line = format!("link creation refused {raw}: invalid address");
                self.canvas_link_create_refuse(message, &log_line, cx);
                return;
            }
        };
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let (x, y) = state.new_link_centre_top_left();
        let id = state.add_link_card(&url, x, y);
        self.canvas_link_create = None;
        self.log.event("canvas", &format!("link card added {id}"));
        self.canvas_changed(cx);
    }

    /// Esc in the link prompt (D337): no card was added, and focus returns to the tab the
    /// prompt sat over on the next frame.
    pub(super) fn canvas_cancel_link_prompt(&mut self, cx: &mut Context<Self>) {
        if self.canvas_link_create.take().is_some() {
            self.canvas_link_create_refocus = true;
            self.log.event("canvas", "link creation cancelled");
            cx.notify();
        }
    }

    /// The link prompt bar (D337): the creation prompt bar's mount and error slot, at the
    /// top of the centre column — the address label and box, then the hint, or the last
    /// refusal in the error colour while the prompt stays open.
    pub(super) fn canvas_link_create_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let state = self.canvas_link_create.as_ref()?;
        let p = self.palette;
        let (hint, error) = match &state.error {
            Some(error) => (error.clone(), true),
            None => (self.msg("canvas.link_hint"), false),
        };
        Some(
            div()
                .id("canvas-link-create-bar")
                .flex()
                .flex_col()
                .px(self.metrics.space(2))
                .py(self.metrics.space(1))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .text_color(rgb(p.text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(self.msg("canvas.link_prompt"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h(px(28. * self.metrics.ui_scale))
                                .flex()
                                .items_center()
                                .px(px(8.))
                                .border_1()
                                .border_color(rgb(p.border_subtle))
                                .bg(rgb(p.background))
                                .track_focus(&state.input.read(cx).focus_handle(cx))
                                .focus(|s| s.border_color(rgb(p.focus)))
                                .child(state.input.clone()),
                        ),
                )
                .child(
                    div()
                        .text_color(rgb(if error { p.error } else { p.muted }))
                        .child(hint),
                ),
        )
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
        self.open_diagram_tab_with(doc, source, path, None, window, cx);
    }

    /// Open the native editor for an inline diagram fence, or focus the tab already bound to it.
    pub(super) fn edit_inline_diagram(
        &mut self,
        kind: &str,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = (match kind {
            "mermaid" => Some(DiagramDoc::Mermaid),
            "excalidraw" => Some(DiagramDoc::Excalidraw),
            "drawio" => Some(DiagramDoc::Drawio),
            _ => None,
        }) else {
            self.log.event(
                "diagram",
                &format!("inline edit refused: unknown kind {kind}"),
            );
            return;
        };
        let Some(note_path) = self.open_ref().map(|open| open.path.as_str().to_string()) else {
            self.log
                .event("diagram", "inline edit refused: no note is open");
            self.status = "Open a note to edit its diagram".to_string();
            cx.notify();
            return;
        };
        let view = match doc {
            DiagramDoc::Mermaid => TabView::MermaidEditor,
            DiagramDoc::Excalidraw => TabView::Excalidraw,
            DiagramDoc::Drawio => TabView::Drawio,
        };
        let target = InlineDiagramTarget::new(note_path, kind, source);
        let active_id = self.tabs.active().map(|tab| tab.id);
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                if tab.payload.view != view {
                    return false;
                }
                let inline = match view {
                    TabView::Drawio if Some(tab.id) == active_id => {
                        self.drawio.as_ref().and_then(|state| state.inline.as_ref())
                    }
                    TabView::Drawio => tab
                        .payload
                        .drawio
                        .as_ref()
                        .and_then(|state| state.inline.as_ref()),
                    _ if Some(tab.id) == active_id => self
                        .diagram
                        .as_ref()
                        .and_then(|state| state.inline.as_ref()),
                    _ => tab
                        .payload
                        .diagram
                        .as_ref()
                        .and_then(|state| state.inline.as_ref()),
                };
                inline.is_some_and(|bound| bound.same_fence(&target))
            })
            .map(|tab| tab.id);
        if let Some(id) = existing {
            self.switch_tab(id, window, cx);
            self.log.event(
                "diagram",
                &format!("focused the existing inline {} editor", doc.label()),
            );
            return;
        }
        match doc {
            DiagramDoc::Mermaid | DiagramDoc::Excalidraw => {
                self.open_diagram_tab_with(doc, source.to_string(), None, Some(target), window, cx);
            }
            DiagramDoc::Drawio => {
                let parsed =
                    match regolith_markdown_drawio::model::DrawioDocument::parse(source.as_bytes())
                    {
                        Ok(parsed) => parsed,
                        Err(error) => {
                            self.log.event(
                                "diagram",
                                &format!("could not open the inline draw.io diagram: {error}"),
                            );
                            self.status = format!("Could not open the draw.io diagram: {error}");
                            cx.notify();
                            return;
                        }
                    };
                let mut tab = crate::drawiotab::DrawioTab::new(None, parsed);
                tab.inline = Some(target);
                self.open_drawio_tab(tab, window, cx);
                self.log
                    .event("diagram", "opened the inline draw.io editor");
            }
        }
    }

    fn open_diagram_tab_with(
        &mut self,
        doc: DiagramDoc,
        source: String,
        path: Option<VaultPath>,
        inline: Option<InlineDiagramTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = match doc {
            DiagramDoc::Mermaid => TabView::MermaidEditor,
            DiagramDoc::Excalidraw => TabView::Excalidraw,
            DiagramDoc::Drawio => TabView::Drawio,
        };
        // D180 audit: opening the same diagram twice focuses the tab instead of stacking copies.
        let active_id = self.tabs.active().map(|tab| tab.id);
        let existing = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| {
                if tab.payload.view != view {
                    return false;
                }
                let state = if Some(tab.id) == active_id {
                    self.diagram.as_ref()
                } else {
                    tab.payload.diagram.as_ref()
                };
                if let Some(target) = inline.as_ref() {
                    state
                        .and_then(|state| state.inline.as_ref())
                        .is_some_and(|bound| bound.same_fence(target))
                } else {
                    state.and_then(|state| state.inline.as_ref()).is_none()
                        && state.and_then(|state| state.path.as_deref())
                            == path.as_ref().map(|path| path.as_str())
                }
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
        // D161: the standalone Excalidraw tab is the real gpui-excalidraw editor. Other kinds keep
        // using the pure-Rust model in diagram-view.
        let excalidraw_editor = if doc == DiagramDoc::Excalidraw {
            let mut scene = gpui_excalidraw::Editor::new();
            if let Err(error) = scene.load_scene_json(&source) {
                // An empty editor over a file that could not be read would save an empty scene over it.
                self.report_failure("diagram.unreadable", "excalidraw scene", &error);
                cx.notify();
                return;
            }
            // D358: Regolith is dark only; the standalone editor follows the app theme instead
            // of its upstream light default.
            scene.set_theme(gpui_excalidraw::core::Theme::Dark);
            Some(cx.new(|_| scene))
        } else {
            None
        };
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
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
            view,
            collapsed: BTreeSet::new(),
        });
        let on_disk = path.as_ref().map(|_| source.clone().into_bytes());
        let mut state = DiagramState::new(doc, source);
        if let Some(scene) = excalidraw_editor {
            // The editor writes the scene its own way, so its first output is what later ones are
            // compared with, not the file.
            if let Ok(json) = scene.read(cx).scene_json() {
                state.kept = json.clone();
                state.source = json;
            }
            self.excalidraw_editors.insert(id, scene);
        }
        state.on_disk = on_disk;
        state.path = path.map(|path| path.as_str().to_string());
        state.inline = inline;
        let opened = match (doc, state.path.as_deref()) {
            (DiagramDoc::Mermaid, Some(path)) => {
                format!("opened the Mermaid editor for {path}")
            }
            _ => format!("opened the {} editor", doc.label()),
        };
        self.diagram = Some(state);
        self.log.event("diagram", &opened);
        if doc == DiagramDoc::Excalidraw {
            self.log.event("diagram", "gpui-excalidraw editor is live");
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Apply a visual edit to the open Mermaid source (the view side of two-way sync, D164).
    /// Returns whether the edit landed so callers can select a newly created node.
    pub(super) fn diagram_apply(
        &mut self,
        edit: regolith_markdown_mermaid_editor::Edit,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.diagram.as_mut() else {
            return false;
        };
        let applied = match state.apply(&edit) {
            Ok(description) => {
                self.log.event("diagram", &description);
                true
            }
            Err(error) => {
                state.message = error.to_string();
                self.log.event("diagram", &format!("edit refused: {error}"));
                false
            }
        };
        if let Some(input) = self.diagram_source_input.as_ref() {
            let source = self
                .diagram
                .as_ref()
                .map(|s| s.source.clone())
                .unwrap_or_default();
            // Setting the text moves the caret, so only when it is different.
            if input.read(cx).text(cx) != source {
                input.update(cx, |box_, cx| box_.set_text(&source, cx));
            }
        }
        cx.notify();
        applied
    }

    /// Select a diagram item and keep an open property box in step with it, without overwriting
    /// the status message that the edit just set.
    pub(super) fn diagram_select_node(&mut self, key: String, cx: &mut Context<Self>) {
        let form = {
            let Some(state) = self.diagram.as_mut() else {
                return;
            };
            state.set_selection(Some(key.clone()));
            state.selection_form(&key)
        };
        if self.diagram_property_input.is_some()
            && let Some(form) = form
        {
            let chosen = form
                .fields
                .iter()
                .find(|field| field.key == "label")
                .or_else(|| form.fields.first());
            let field_key = chosen
                .map(|field| field.key.clone())
                .unwrap_or_else(|| "label".to_string());
            let value = chosen.map(|field| field.value.clone()).unwrap_or_default();
            let values = form
                .fields
                .iter()
                .map(|field| (field.key.clone(), field.value.clone()))
                .collect();
            if let Some(state) = self.diagram.as_mut() {
                state.form = Some(crate::diagramtab::FormState {
                    target: Some(key),
                    values,
                    field_key: Some(field_key),
                });
            }
            if let Some(input) = self.diagram_property_input.as_ref() {
                input.update(cx, |box_, cx| box_.set_text(&value, cx));
            }
        }
        cx.notify();
    }

    /// Add a node with the next free id (MENU-2 item 3). When a node is selected on a kind that
    /// supports relations, the new node is created connected from it; otherwise it is a standalone
    /// node that the canvas socket can connect afterwards. The new node becomes the selection.
    /// The toolbar button and the Mermaid menu row both run this, so the two paths cannot drift;
    /// the row's greyed state is the same surface, so the guard and
    /// [`RootView::menu_leaf_surface`] agree.
    pub(super) fn diagram_add_node(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "add node") {
            return;
        }
        let edit = {
            let Some(state) = self.diagram.as_ref() else {
                return;
            };
            let Some(parsed) = state.parsed() else {
                return;
            };
            let selected = state.selected.as_deref();
            selected
                .and_then(|from| parsed.default_connected_add_edit(Some(from)))
                .or_else(|| parsed.default_add_edit(selected))
        };
        match edit {
            Some(edit) => {
                let new_id = match &edit {
                    regolith_markdown_mermaid_editor::Edit::AddConnectedNode { id, .. }
                    | regolith_markdown_mermaid_editor::Edit::AddNode { id, .. } => {
                        Some(id.clone())
                    }
                    _ => None,
                };
                if self.diagram_apply(edit, cx)
                    && let Some(id) = new_id
                {
                    self.diagram_select_node(id, cx);
                }
            }
            None => {
                if let Some(state) = self.diagram.as_mut() {
                    state.message =
                        "this diagram kind has no add action; edit the source".to_string();
                }
                self.log.event(
                    "diagram",
                    "add refused: no add action for this diagram kind",
                );
                cx.notify();
            }
        }
    }

    /// Arm the click-to-connect flow for the toolbar's Add edge action (MENU-2 item 3): with a
    /// node selected, the next clicked node is the target; otherwise the next two clicks choose
    /// the source and target. No edge is created between arbitrary nodes.
    pub(super) fn diagram_add_edge(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "add edge") {
            return;
        }
        let Some(state) = self.diagram.as_ref() else {
            return;
        };
        let Some(parsed) = state.parsed() else {
            return;
        };
        if !parsed.capabilities().add_relation {
            if let Some(state) = self.diagram.as_mut() {
                state.message =
                    "this diagram kind has no add-relationship action; edit the source".to_string();
            }
            self.log.event(
                "diagram",
                "add relation refused: no relationship action for this diagram kind",
            );
            cx.notify();
            return;
        }
        let selected = state
            .selected
            .clone()
            .filter(|key| parsed.node(key).is_some());
        match selected {
            Some(id) => {
                self.diagram_connect = Some(DiagramConnectMode::From(id.clone()));
                let message = self.msgf("diagram.connect_target", &[("id", &id)]);
                if let Some(state) = self.diagram.as_mut() {
                    state.message = message;
                }
                self.log
                    .event("diagram", &format!("connect armed from {id}"));
            }
            None => {
                self.diagram_connect = Some(DiagramConnectMode::PickSource);
                let message = self.msg("diagram.connect_source");
                if let Some(state) = self.diagram.as_mut() {
                    state.message = message;
                }
                self.log
                    .event("diagram", "connect armed: choose a source node");
            }
        }
        cx.notify();
    }

    /// A canvas node click: in the armed Add edge flow it chooses the source or completes the
    /// source→target edge; otherwise it selects the node as before.
    pub(super) fn diagram_node_clicked(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(mode) = self.diagram_connect.clone() {
            match mode {
                DiagramConnectMode::PickSource => {
                    self.diagram_connect = Some(DiagramConnectMode::From(id.clone()));
                    let message = self.msgf("diagram.connect_target", &[("id", &id)]);
                    if let Some(state) = self.diagram.as_mut() {
                        state.set_selection(Some(id.clone()));
                        state.message = message;
                    }
                    self.log
                        .event("diagram", &format!("connect source selected {id}"));
                    cx.notify();
                    return;
                }
                DiagramConnectMode::From(from) => {
                    if from == id {
                        let message = self.msg("diagram.connect_other_target");
                        if let Some(state) = self.diagram.as_mut() {
                            state.message = message;
                        }
                        self.log
                            .event("diagram", "connect refused: target is the source node");
                        cx.notify();
                        return;
                    }
                    self.diagram_connect = None;
                    self.diagram_apply(
                        regolith_markdown_mermaid_editor::Edit::AddEdge {
                            from,
                            to: id,
                            label: None,
                        },
                        cx,
                    );
                    return;
                }
            }
        }
        if let Some(state) = self.diagram.as_mut() {
            state.set_selection(Some(id.clone()));
            state.message = format!("selected node {id}");
        }
        self.log.event("diagram", &format!("selected node {id}"));
        cx.notify();
    }

    fn diagram_pointer_local(&self, window: (f32, f32)) -> (f32, f32) {
        let (origin_x, origin_y, _, _) = self.diagram_board.get();
        (window.0 - origin_x, window.1 - origin_y)
    }

    fn diagram_can_connect(&self, source: &str) -> bool {
        self.diagram.as_ref().is_some_and(|state| {
            state.doc == DiagramDoc::Mermaid
                && !state.source_invalid()
                && state.parsed().is_some_and(|parsed| {
                    parsed.node(source).is_some()
                        && parsed.capabilities().add_relation
                        && parsed.capabilities().add_item.is_some()
                })
        })
    }

    /// Press on a node's connection socket: begin a connection drag from that real node id.
    pub(super) fn diagram_connect_press(
        &mut self,
        source: &str,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.diagram_can_connect(source) {
            return;
        }
        let pointer = self.diagram_pointer_local(window_point(ev.position));
        self.diagram_drag = Some(DiagramConnectDrag::new(source, pointer));
        if let Some(state) = self.diagram.as_mut() {
            state.set_selection(Some(source.to_string()));
            state.message = format!("drag from {source} to a node or empty space");
        }
        self.log
            .event("diagram", &format!("started connecting from {source}"));
        cx.notify();
    }

    /// Track the pointer during a connection drag and highlight the node under it, if any.
    pub(super) fn diagram_connect_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.diagram_drag.is_none() {
            return;
        }
        let pointer = self.diagram_pointer_local(window_point(ev.position));
        let hover = {
            let Some(drag) = self.diagram_drag.as_ref() else {
                return;
            };
            self.diagram
                .as_ref()
                .and_then(|state| state.parsed())
                .and_then(|parsed| {
                    crate::diagramtab::diagram_connect_target_at(
                        parsed,
                        &drag.from,
                        regolith_markdown_mermaid_editor::Point {
                            x: pointer.0,
                            y: pointer.1,
                        },
                    )
                })
        };
        let changed = self
            .diagram_drag
            .as_mut()
            .is_some_and(|drag| drag.update(pointer, hover));
        if changed {
            cx.notify();
        }
    }

    /// Release a connection drag: another node links source→target with the real ids; empty
    /// canvas (or a click that stayed on the socket) spawns and selects a new connected node.
    pub(super) fn diagram_connect_finish(
        &mut self,
        up: (f32, f32),
        cancelled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.diagram_drag.take() else {
            return;
        };
        let pointer = self.diagram_pointer_local(up);
        let moved = drag.moved
            || (pointer.0 - drag.start.0).hypot(pointer.1 - drag.start.1)
                > DIAGRAM_CONNECT_DRAG_THRESHOLD_PX;
        if cancelled {
            self.log
                .event("diagram", "connect cancelled outside the canvas");
            if let Some(state) = self.diagram.as_mut() {
                state.message = "connect cancelled".to_string();
            }
            cx.notify();
            return;
        }
        let drop = self
            .diagram
            .as_ref()
            .and_then(|state| state.parsed())
            .and_then(|parsed| {
                crate::diagramtab::diagram_connect_drop(
                    parsed,
                    &drag.from,
                    regolith_markdown_mermaid_editor::Point {
                        x: pointer.0,
                        y: pointer.1,
                    },
                    moved,
                )
            });
        match drop {
            Some(crate::diagramtab::DiagramConnectDrop::Edge { from, to }) => {
                self.log
                    .event("diagram", &format!("connect dropped on {to}"));
                self.diagram_apply(
                    regolith_markdown_mermaid_editor::Edit::AddEdge {
                        from,
                        to,
                        label: None,
                    },
                    cx,
                );
            }
            Some(crate::diagramtab::DiagramConnectDrop::NewNode { from }) => {
                let edit = self
                    .diagram
                    .as_ref()
                    .and_then(|state| state.parsed())
                    .and_then(|parsed| parsed.default_connected_add_edit(Some(&from)));
                match edit {
                    Some(edit) => {
                        let new_id = match &edit {
                            regolith_markdown_mermaid_editor::Edit::AddConnectedNode {
                                id, ..
                            } => Some(id.clone()),
                            _ => None,
                        };
                        if self.diagram_apply(edit, cx)
                            && let Some(id) = new_id
                        {
                            self.diagram_select_node(id, cx);
                            self.diagram_open_property_input(window, cx);
                        }
                    }
                    None => {
                        if let Some(state) = self.diagram.as_mut() {
                            state.message =
                                "this diagram kind cannot create a connected node; edit the source"
                                    .to_string();
                        }
                        self.log
                            .event("diagram", "connect spawn refused: no connected-node action");
                        cx.notify();
                    }
                }
            }
            None => {
                if let Some(state) = self.diagram.as_mut() {
                    state.message = "connect cancelled: released on the source node".to_string();
                }
                self.log
                    .event("diagram", "connect cancelled: released on the source node");
                cx.notify();
            }
        }
    }

    /// Delete the selected node (MENU-2 item 3); nothing happens when no node is selected.
    pub(super) fn diagram_delete_node(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::MermaidEditor, "delete node") {
            return;
        }
        let Some(selected) = self.diagram.as_ref().and_then(|s| s.selected.clone()) else {
            if let Some(state) = self.diagram.as_mut() {
                state.message = "select an item first".to_string();
            }
            cx.notify();
            return;
        };
        let edit = self
            .diagram
            .as_ref()
            .and_then(|state| state.parsed())
            .and_then(|parsed| parsed.default_delete_edit(&selected));
        match edit {
            Some(edit) => {
                self.diagram_apply(edit, cx);
            }
            None => {
                if let Some(state) = self.diagram.as_mut() {
                    state.message =
                        "this selection cannot be deleted from the diagram view".to_string();
                }
                self.log.event(
                    "diagram",
                    "delete refused: the selected item cannot be deleted here",
                );
                cx.notify();
            }
        }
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
        if let Some(state) = self.diagram.as_mut() {
            match state.set_source(source) {
                Ok(()) => {
                    self.log.event("diagram", "source updated the diagram");
                }
                Err(error) => {
                    self.log
                        .event("diagram", &format!("source refused: {error}"));
                }
            }
        }
        cx.notify();
    }

    /// Apply the property/form box to the selected item (D164).
    pub(super) fn diagram_rename(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.diagram_property_input.as_ref() else {
            return;
        };
        let value = input.read(cx).text(cx);
        let form = self.diagram.as_ref().and_then(|state| state.form.clone());
        let selected = self
            .diagram
            .as_ref()
            .and_then(|state| state.selected.clone());
        if let (Some(form), Some(key)) = (form, selected.clone()) {
            let field_key = form
                .field_key
                .clone()
                .unwrap_or_else(|| "label".to_string());
            let mut values = form.values.clone();
            let mut found = false;
            for (name, current) in values.iter_mut() {
                if *name == field_key {
                    *current = value.clone();
                    found = true;
                }
            }
            if !found {
                values.push((field_key, value.clone()));
            }
            let outcome = self
                .diagram
                .as_mut()
                .map(|state| state.apply_form(&key, &values));
            match outcome {
                Some(Ok(description)) => {
                    self.log.event("diagram", &description);
                    if let Some(state) = self.diagram.as_mut() {
                        state.message = description;
                    }
                    if let Some(input) = self.diagram_source_input.as_ref() {
                        let source = self
                            .diagram
                            .as_ref()
                            .map(|s| s.source.clone())
                            .unwrap_or_default();
                        if input.read(cx).text(cx) != source {
                            input.update(cx, |box_, cx| box_.set_text(&source, cx));
                        }
                    }
                }
                Some(Err(error)) => {
                    if let Some(state) = self.diagram.as_mut() {
                        state.message = error.to_string();
                    }
                    self.log.event("diagram", &format!("edit refused: {error}"));
                }
                None => {}
            }
            cx.notify();
            return;
        }
        let Some(key) = selected else {
            return;
        };
        self.diagram_apply(
            regolith_markdown_mermaid_editor::Edit::RenameNode {
                id: key,
                label: value,
            },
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

    /// Bring every Excalidraw tab's source up to what its editor shows, in front or not.
    pub(super) fn sync_all_excalidraw_sources(&mut self, cx: &mut Context<Self>) {
        self.sync_excalidraw_source(cx);
        let active = self.tabs.active().map(|t| t.id);
        let scenes: Vec<(TabId, String)> = self
            .excalidraw_editors
            .iter()
            .filter(|(id, _)| Some(**id) != active)
            .filter_map(|(id, editor)| Some((*id, editor.read(cx).scene_json().ok()?)))
            .collect();
        for (id, json) in scenes {
            let payload = match self.tabs.get_mut(id) {
                Some(payload) => Some(payload),
                None => self.other.as_mut().and_then(|o| o.tabs.get_mut(id)),
            };
            if let Some(state) = payload.and_then(|p| p.diagram.as_mut()) {
                state.source = json;
            }
        }
    }

    /// The diagram of a tab: the one in front keeps it on the window.
    pub(super) fn diagram_of<'a>(&'a self, tab: &'a NoteTab) -> Option<&'a DiagramState> {
        match self.tabs.active() {
            Some(active) if std::ptr::eq(&active.payload, tab) => self.diagram.as_ref(),
            _ => tab.diagram.as_ref(),
        }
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

    /// Write one edited inline diagram back into its note fence through the session, then make
    /// every open view of the note show the change. Returns the reason it failed; the note and the
    /// diagram's dirty baseline are untouched on failure.
    fn write_inline_note_fence(
        &mut self,
        target: &InlineDiagramTarget,
        source: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(window_id) = self.window_id else {
            return Err(self.msg("status.no_vault_open"));
        };
        let note_path = VaultPath::new(&target.note_path)
            .map_err(|error| format!("the note path is invalid: {error:?}"))?;
        let editors: Vec<Entity<EditorState>> = self
            .all_tabs()
            .filter(|tab| tab.open.as_ref().is_some_and(|open| open.path == note_path))
            .map(|tab| tab.editor.clone())
            .collect();
        for editor in editors {
            let _ = self.push_editor_edits(&editor, cx);
        }
        let attached =
            self.with_session(|session| -> Result<(DocumentId, ViewId), WorkspaceError> {
                let doc = session.open_document(&note_path)?;
                let view = session.attach_view(window_id, doc)?;
                Ok((doc, view))
            });
        let (doc, view) = match attached {
            Some(Ok(opened)) => opened,
            Some(Err(error)) => return Err(self.failure_text(&error)),
            None => return Err(self.msg("status.no_vault_open")),
        };
        let old_text = self
            .with_session(|session| session.editor(doc).map(|editor| editor.text()))
            .flatten()
            .unwrap_or_default();
        let Some((range, replacement)) = crate::inline_diagram::replace_fence_source(
            &old_text,
            &target.kind,
            &target.fence_source,
            source,
        ) else {
            self.close_inline_view(view);
            return Err(
                "the diagram block changed in the note; refresh the note and try again".to_string(),
            );
        };
        let transaction = regolith_markdown_editor_core::Transaction::single(
            range,
            &replacement,
            Selection::caret(0),
            regolith_markdown_editor_core::Origin::Command,
        );
        let applied = match self.with_session(|session| session.apply(view, transaction)) {
            Some(Ok(applied)) => applied,
            Some(Err(error)) => {
                self.close_inline_view(view);
                return Err(self.failure_text(&error));
            }
            None => {
                self.close_inline_view(view);
                return Err(self.msg("status.no_vault_open"));
            }
        };
        let saved = self.with_session(|session| session.save(doc));
        match saved {
            Some(Ok(SaveResult::Saved | SaveResult::SavedAfterMerge | SaveResult::Unchanged)) => {
                self.show_applied(doc, &applied, Some(view), cx);
                self.close_inline_view(view);
                Ok(())
            }
            Some(Ok(SaveResult::Conflict)) => {
                self.show_applied(doc, &applied, Some(view), cx);
                self.close_inline_view(view);
                Err("the note changed on disk; the diagram was not written".to_string())
            }
            other => {
                // Show the applied edit, then undo it so the note text and the diagram's dirty
                // baseline stay untouched when the write failed.
                self.show_applied(doc, &applied, Some(view), cx);
                let undone = self.with_session(|session| session.undo(view));
                if let Some(Ok(Some(undone))) = undone {
                    self.show_applied(doc, &undone, Some(view), cx);
                }
                self.close_inline_view(view);
                Err(format!(
                    "could not save the note: {:?}",
                    other.map(|result| result.map(|_| ()))
                ))
            }
        }
    }

    /// Drop a temporary session view opened to write a note fence, without saving it again.
    fn close_inline_view(&mut self, view: ViewId) {
        let _ = self.with_session(|session| session.close_view(view, Some(UnsavedChoice::Discard)));
    }

    /// Write one inline diagram's source into its note fence and report the outcome in the log and
    /// status line.
    pub(super) fn write_inline_diagram_source(
        &mut self,
        target: &InlineDiagramTarget,
        source: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match self.write_inline_note_fence(target, source, cx) {
            Ok(()) => {
                let message = format!("saved inline {label} diagram into {}", target.note_path);
                self.log.event("diagram", &message);
                self.status = format!("Saved inline {label} diagram");
                self.sync_history_after_save(!self.save_is_automatic, cx);
                if self.graph.is_some() {
                    self.refresh_graph(cx);
                }
                cx.notify();
                Ok(())
            }
            Err(reason) => {
                self.log
                    .event("diagram", &format!("inline {label} save failed: {reason}"));
                self.status = format!("Could not save inline {label} diagram: {reason}");
                cx.notify();
                Err(reason)
            }
        }
    }

    /// Save one inline Mermaid or Excalidraw tab back to its note fence.
    pub(super) fn save_inline_diagram_state(
        &mut self,
        state: &mut DiagramState,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = state.inline.clone() else {
            return false;
        };
        if !state.unsaved() {
            state.message = "no changes to save".to_string();
            cx.notify();
            return true;
        }
        let source = state.source.clone();
        let label = state.doc.label();
        match self.write_inline_diagram_source(&target, &source, label, cx) {
            Ok(()) => {
                if let Some(bound) = state.inline.as_mut() {
                    bound.fence_source = source.clone();
                }
                state.kept = state.source.clone();
                state.message = format!("saved inline {label} diagram into {}", target.note_path);
                cx.notify();
                true
            }
            Err(reason) => {
                state.message = format!("save failed: {reason}");
                cx.notify();
                false
            }
        }
    }

    /// Save every inline Mermaid and Excalidraw tab in both panes, for window close.
    pub(super) fn save_all_inline_diagrams(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.tab().view,
            TabView::MermaidEditor | TabView::Excalidraw
        ) && self
            .diagram
            .as_ref()
            .is_some_and(|state| state.inline.is_some())
        {
            if self.tab().view == TabView::Excalidraw {
                self.sync_excalidraw_source(cx);
            }
            if let Some(mut state) = self.diagram.take() {
                if state.unsaved() {
                    let _ = self.save_inline_diagram_state(&mut state, cx);
                }
                self.diagram = Some(state);
            }
        }
        for _ in 0..2 {
            let ids: Vec<TabId> = self
                .tabs
                .tabs()
                .iter()
                .filter(|tab| {
                    matches!(
                        tab.payload.view,
                        TabView::MermaidEditor | TabView::Excalidraw
                    ) && tab
                        .payload
                        .diagram
                        .as_ref()
                        .is_some_and(|state| state.inline.is_some())
                })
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
        let shapes = editor.read(cx).document.scene.non_deleted().count();
        self.log
            .event("diagram", &format!("the scene holds {shapes} shapes"));
        if self
            .diagram
            .as_ref()
            .is_some_and(|state| state.inline.is_some())
        {
            if let Some(mut state) = self.diagram.take() {
                state.source = json;
                let _ = self.save_inline_diagram_state(&mut state, cx);
                self.diagram = Some(state);
            }
            cx.notify();
            return;
        }
        // D179 audit: save back to the file this scene was opened from; a new scene gets a fresh
        // name. When the file changed since it was read, both versions are kept (D7).
        let opened = self.diagram.as_ref().and_then(|state| {
            let path = self.vault_root.join(state.path.as_deref()?);
            Some((path, state.on_disk.clone()))
        });
        let bytes = json.into_bytes();
        let saved = match opened {
            Some((path, seen)) => match (std::fs::read(&path), seen) {
                (Ok(now), Some(seen)) if now != seen => {
                    let stem = format!("{} (my copy)", self.diagram_stem());
                    let dir = path.parent().unwrap_or(&self.vault_root).to_path_buf();
                    self.log
                        .event("diagram", "the file changed on disk; saving a copy");
                    crate::durable::write_beside(&dir, &stem, "excalidraw", &bytes)
                }
                _ => crate::durable::replace(&path, &bytes).map(|()| path),
            },
            None => crate::durable::write_beside(&self.vault_root, "scene", "excalidraw", &bytes),
        };
        match saved {
            Ok(path) => {
                if let Some(state) = self.diagram.as_mut() {
                    // Later saves go to the file this one wrote.
                    state.path = path
                        .strip_prefix(&self.vault_root)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned());
                    state.on_disk = Some(bytes);
                    state.kept = state.source.clone();
                }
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
        let stem = self.diagram_stem();
        match crate::durable::write_beside(&self.vault_root, &stem, extension, &bytes) {
            Ok(path) => {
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

    /// Undo or redo one diagram edit in the active tab's own history: the gpui-excalidraw editor's
    /// native Ctrl+Z / Ctrl+Shift+Z for Excalidraw, the pure diagram model for Mermaid.
    pub(super) fn diagram_undo_redo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Excalidraw {
            if !self.surface_ready(TabView::Excalidraw, if redo { "redo" } else { "undo" }) {
                return;
            }
            let Some(id) = self.tabs.active().map(|tab| tab.id) else {
                return;
            };
            let Some(editor) = self.excalidraw_editors.get(&id).cloned() else {
                return;
            };
            let modifiers = gpui::Modifiers {
                control: true,
                shift: redo,
                ..Default::default()
            };
            let handled = editor.update(cx, |editor, _| {
                editor.handle_key("z", None, modifiers, (0.0, 0.0))
            });
            let message = if handled {
                if redo {
                    "excalidraw redo"
                } else {
                    "excalidraw undo"
                }
            } else if redo {
                "nothing to redo on this excalidraw drawing"
            } else {
                "nothing to undo on this excalidraw drawing"
            };
            self.log.event("diagram", message);
            self.sync_excalidraw_source(cx);
            cx.notify();
            return;
        }
        if !self.surface_ready(TabView::MermaidEditor, if redo { "redo" } else { "undo" }) {
            return;
        }
        let result = if let Some(state) = self.diagram.as_mut() {
            if redo { state.redo() } else { state.undo() }
        } else {
            None
        };
        if let Some(description) = result {
            let source = self
                .diagram
                .as_ref()
                .map(|state| state.source.clone())
                .unwrap_or_default();
            if let Some(input) = self.diagram_source_input.as_ref()
                && input.read(cx).text(cx) != source
            {
                input.update(cx, |box_, cx| box_.set_text(&source, cx));
            }
            if let Some(state) = self.diagram.as_mut() {
                state.form = None;
            }
            if let Some(input) = self.diagram_property_input.as_ref()
                && let Some(state) = self.diagram.as_ref()
                && let Some(selected) = state.selected.as_ref()
                && let Some(form) = state.selection_form(selected)
            {
                let value = form
                    .fields
                    .iter()
                    .find(|field| field.key == "label")
                    .or_else(|| form.fields.first())
                    .map(|field| field.value.clone())
                    .unwrap_or_default();
                input.update(cx, |box_, cx| box_.set_text(&value, cx));
            }
            let message = if redo {
                format!("redo diagram edit: {description}")
            } else {
                format!("undo diagram edit: {description}")
            };
            if let Some(state) = self.diagram.as_mut() {
                state.message = message.clone();
            }
            self.log.event("diagram", &message);
        } else {
            self.log.event(
                "diagram",
                if redo {
                    "nothing to redo on this diagram"
                } else {
                    "nothing to undo on this diagram"
                },
            );
        }
        cx.notify();
    }

    /// Save a file-backed Mermaid tab back to its own path (`.mermaid` or legacy `.mmd`), or a new
    /// Mermaid tab as `.mermaid`, with the same D179 on-disk conflict/copy handling as the
    /// Excalidraw scene save.
    pub(super) fn diagram_save_mermaid(&mut self, cx: &mut Context<Self>) {
        let doc = self.diagram.as_ref().map(|state| state.doc);
        if doc != Some(DiagramDoc::Mermaid) {
            return;
        }
        if self
            .diagram
            .as_ref()
            .is_some_and(|state| state.inline.is_some())
        {
            if let Some(mut state) = self.diagram.take() {
                let _ = self.save_inline_diagram_state(&mut state, cx);
                self.diagram = Some(state);
            }
            cx.notify();
            return;
        }
        let Some(state) = self.diagram.as_ref() else {
            return;
        };
        let source = state.source.clone();
        let default_extension = state.extension().to_string();
        let opened = state.path.as_deref().map(|path| {
            let disk_path = self.vault_root.join(path);
            let extension = path
                .rsplit_once('.')
                .map(|(_, ext)| ext.to_string())
                .unwrap_or_else(|| default_extension.clone());
            (disk_path, state.on_disk.clone(), extension)
        });
        let bytes = source.clone().into_bytes();
        let saved = match opened {
            Some((path, seen, extension)) => {
                let changed = match (std::fs::read(&path), seen) {
                    (Ok(now), Some(seen)) => now != seen,
                    _ => false,
                };
                if changed {
                    let stem = format!("{} (my copy)", self.diagram_stem());
                    let dir = path.parent().unwrap_or(&self.vault_root).to_path_buf();
                    self.log.event(
                        "diagram",
                        &format!("the .{extension} file changed on disk; saving a copy"),
                    );
                    crate::durable::write_beside(&dir, &stem, &extension, &bytes)
                } else {
                    crate::durable::replace(&path, &bytes).map(|()| path)
                }
            }
            None => {
                let stem = self.diagram_stem();
                crate::durable::write_beside(&self.vault_root, &stem, &default_extension, &bytes)
            }
        };
        match saved {
            Ok(path) => {
                if let Some(state) = self.diagram.as_mut() {
                    state.path = path
                        .strip_prefix(&self.vault_root)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned());
                    state.on_disk = Some(bytes);
                    state.kept = state.source.clone();
                }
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

    /// Build the box used to type a fresh Mermaid source. Submitting applies it to the diagram.
    pub(super) fn diagram_open_source_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // MENU-2 item 3: the Mermaid menu row reaches this without the toolbar, so it is guarded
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
        if let Some(state) = self.diagram.as_mut() {
            state.source_open = true;
        }
        if let Some(input) = self.diagram_source_input.clone() {
            if input.read(cx).text(cx) != source {
                input.update(cx, |box_, cx| box_.set_text(&source, cx));
            }
            input.update(cx, |box_, cx| box_.focus(window, cx));
            cx.notify();
            return;
        }
        let input = cx.new(|cx| TextBox::many_lines("Mermaid source", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&source, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                // The picture follows the typing; a source that does not parse yet keeps the box and
                // says why (U59).
                if matches!(event, TextBoxEvent::Changed) {
                    this.diagram_set_source(cx);
                }
            },
        )
        .detach();
        self.diagram_source_input = Some(input.clone());
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// Build the generic form box for the selected item (Flowchart's label box is the same widget).
    pub(super) fn diagram_open_property_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // MENU-2 item 3: reached from the Mermaid menu row as well as the toolbar.
        if !self.surface_ready(TabView::MermaidEditor, "node properties") {
            return;
        }
        self.log.event("diagram", "opened the property editor");
        let selected = self.diagram.as_ref().and_then(|s| s.selected.clone());
        let mut field_key = "label".to_string();
        let mut label = String::new();
        let mut form_values = Vec::new();
        if let Some(key) = selected.as_deref() {
            if let Some(form) = self
                .diagram
                .as_ref()
                .and_then(|state| state.selection_form(key))
            {
                let chosen = form
                    .fields
                    .iter()
                    .find(|field| field.key == "label")
                    .or_else(|| form.fields.first());
                if let Some(field) = chosen {
                    field_key = field.key.clone();
                    label = field.value.clone();
                }
                form_values = form
                    .fields
                    .iter()
                    .map(|field| (field.key.clone(), field.value.clone()))
                    .collect();
            } else if let Some(node_label) = self
                .diagram
                .as_ref()
                .and_then(|state| state.parsed())
                .and_then(|parsed| parsed.node(key).map(|node| node.label.clone()))
            {
                label = node_label;
                form_values.push(("label".to_string(), label.clone()));
            }
        }
        if let Some(state) = self.diagram.as_mut() {
            state.form = selected.as_ref().map(|key| crate::diagramtab::FormState {
                target: Some(key.clone()),
                values: form_values,
                field_key: Some(field_key.clone()),
            });
        }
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

    /// Per-mode groups of the shared wrapped formatting bar for a diagram tab: the diagram's own
    /// export, edit and source controls, moved from the old per-pane toolbar (D151, D163, D164).
    /// Mermaid's kind-specific actions stay conditional on its capabilities exactly as before; the
    /// wrapped flow may split the group across the two rows, repeating its label.
    pub(super) fn diagram_toolbar_groups(
        &self,
        mode: ToolbarMode,
        cx: &mut Context<Self>,
    ) -> Vec<ModeToolbarGroup> {
        let Some(state) = self.diagram.as_ref() else {
            return Vec::new();
        };
        let doc = state.doc;
        let source_invalid = state.source_invalid();
        let button = |this: &Self,
                      id: &'static str,
                      label: String,
                      state: ButtonState,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            this.fill_button(
                id,
                Content::Label(label),
                Variant::Secondary,
                Size::Sm,
                state,
                action,
                cx,
            )
        };
        if mode == ToolbarMode::Excalidraw || doc == DiagramDoc::Excalidraw {
            let items = vec![
                button(
                    self,
                    "diagram-export-svg",
                    self.msg("diagram.export_svg"),
                    ButtonState::disabled(source_invalid),
                    act(|this, _window, cx| this.diagram_export(false, cx)),
                    cx,
                ),
                button(
                    self,
                    "diagram-export-png",
                    self.msg("diagram.export_png"),
                    ButtonState::disabled(source_invalid),
                    act(|this, _window, cx| this.diagram_export(true, cx)),
                    cx,
                ),
                button(
                    self,
                    "diagram-save-scene",
                    self.msg("diagram.save_scene"),
                    ButtonState::default(),
                    act(|this, _window, cx| this.diagram_save_scene(cx)),
                    cx,
                ),
            ];
            return vec![ModeToolbarGroup {
                label_key: "toolbar.group.excalidraw",
                items,
            }];
        }
        let capabilities = state.parsed.as_ref().map(|d| d.capabilities().clone());
        let kind_is_flowchart = state
            .parsed
            .as_ref()
            .is_some_and(|d| d.kind == regolith_markdown_mermaid_editor::DiagramKind::Flowchart);
        let parsed_present = state.parsed.is_some();
        let mut items = vec![
            button(
                self,
                "diagram-export-svg",
                self.msg("diagram.export_svg"),
                ButtonState::disabled(source_invalid),
                act(|this, _window, cx| this.diagram_export(false, cx)),
                cx,
            ),
            button(
                self,
                "diagram-export-png",
                self.msg("diagram.export_png"),
                ButtonState::disabled(source_invalid),
                act(|this, _window, cx| this.diagram_export(true, cx)),
                cx,
            ),
        ];
        if doc == DiagramDoc::Mermaid {
            let show_add = !source_invalid
                && capabilities
                    .as_ref()
                    .is_some_and(|caps| caps.add_item.is_some());
            let show_relation =
                !source_invalid && capabilities.as_ref().is_some_and(|caps| caps.add_relation);
            let show_delete = !source_invalid
                && capabilities
                    .as_ref()
                    .is_some_and(|caps| caps.delete_selection);
            let show_direction = !source_invalid
                && capabilities
                    .as_ref()
                    .is_some_and(|caps| caps.direction.is_some());
            let show_properties = !source_invalid && parsed_present;
            let add_label = capabilities
                .as_ref()
                .and_then(|caps| caps.add_item.as_ref())
                .map(|action| self.msg(&action.label_key))
                .unwrap_or_else(|| self.msg("diagram.add_node"));
            let relation_label = if kind_is_flowchart {
                self.msg("diagram.add_edge")
            } else {
                self.msg("diagram.add_relation")
            };
            let delete_label = if kind_is_flowchart {
                self.msg("diagram.delete_node")
            } else {
                self.msg("diagram.delete_selection")
            };
            if show_add {
                items.push(button(
                    self,
                    "diagram-add-node",
                    add_label,
                    ButtonState::default(),
                    act(|this, _window, cx| this.diagram_add_node(cx)),
                    cx,
                ));
            }
            if show_relation {
                items.push(button(
                    self,
                    "diagram-add-edge",
                    relation_label,
                    ButtonState::default(),
                    act(|this, _window, cx| this.diagram_add_edge(cx)),
                    cx,
                ));
            }
            if show_delete {
                items.push(button(
                    self,
                    "diagram-delete-node",
                    delete_label,
                    ButtonState::default(),
                    act(|this, _window, cx| this.diagram_delete_node(cx)),
                    cx,
                ));
            }
            if show_direction {
                items.push(button(
                    self,
                    "diagram-direction",
                    self.msg("diagram.direction_lr"),
                    ButtonState::default(),
                    act(|this, _window, cx| {
                        this.diagram_set_direction(
                            regolith_markdown_mermaid_editor::Direction::LeftRight,
                            cx,
                        )
                    }),
                    cx,
                ));
            }
            items.push(button(
                self,
                "diagram-source",
                self.msg("diagram.edit_source"),
                ButtonState::default(),
                act(|this, window, cx| this.diagram_open_source_input(window, cx)),
                cx,
            ));
            if show_properties {
                items.push(button(
                    self,
                    "diagram-properties",
                    self.msg("diagram.properties"),
                    ButtonState::default(),
                    act(|this, window, cx| this.diagram_open_property_input(window, cx)),
                    cx,
                ));
            }
        }
        vec![ModeToolbarGroup {
            label_key: "toolbar.group.diagram",
            items,
        }]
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
        let is_mermaid = doc == DiagramDoc::Mermaid;
        let file_path = state.path.clone();
        let status = state.message.clone();
        let source_invalid = state.source_invalid();
        let parse_error_text = state
            .parse_error
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        let capabilities = state.parsed.as_ref().map(|d| d.capabilities().clone());
        let form = state.form.clone();
        let source_only = capabilities
            .as_ref()
            .map(|caps| caps.source_only_features.clone())
            .unwrap_or_default();
        let parsed_diagram = state.parsed.clone();
        let list_items = parsed_diagram
            .as_ref()
            .map(|d| d.details().items())
            .unwrap_or_default();
        let kind_is_flowchart = parsed_diagram
            .as_ref()
            .is_some_and(|d| d.kind == regolith_markdown_mermaid_editor::DiagramKind::Flowchart);
        if doc == DiagramDoc::Excalidraw {
            // D161: the real gpui-excalidraw canvas, not an SVG picture. The Mermaid-only node
            // canvas below is not used for this kind; the editor owns its own tools and undo.
            let excalidraw_editor = self
                .tabs
                .active()
                .and_then(|tab| self.excalidraw_editors.get(&tab.id))
                .cloned();
            // The drawing takes the keyboard when nothing but the window itself has it. A box over
            // it, or a note beside it, keeps what is typed; letters are tools in a drawing.
            if let Some(editor) = &excalidraw_editor {
                let elsewhere = window
                    .focused(cx)
                    .is_some_and(|focused| focused != self.focus);
                editor.update(cx, |editor, _| editor.set_keyboard_elsewhere(elsewhere));
            }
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
        let parsed = parsed_diagram.clone();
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
        // Each edge as its pieces; only the last one ends in the arrowhead.
        let edges: Vec<(f32, f32, f32, f32, bool)> = parsed
            .as_ref()
            .map(|d| {
                d.edges
                    .iter()
                    .flat_map(|e| {
                        let last = e.points.len().saturating_sub(2);
                        e.points
                            .windows(2)
                            .enumerate()
                            .map(move |(i, w)| (w[0].x, w[0].y, w[1].x, w[1].y, i == last))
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
        let can_connect = is_mermaid
            && parsed.as_ref().is_some_and(|diagram| {
                diagram.capabilities().add_relation && diagram.capabilities().add_item.is_some()
            });
        let drag_preview = self.diagram_drag.as_ref().map(|drag| {
            let (from_x, from_y) = parsed
                .as_ref()
                .and_then(|diagram| diagram.node(&drag.from))
                .map(|node| {
                    (
                        node.rect.x + node.rect.width / 2.0,
                        node.rect.y + node.rect.height,
                    )
                })
                .unwrap_or(drag.start);
            (
                from_x,
                from_y,
                drag.pointer.0,
                drag.pointer.1,
                drag.hover_target.clone(),
            )
        });
        let board_surface = Rc::clone(&self.diagram_board);
        let drag_paint = drag_preview.clone();

        // SURF-8 (D260): the board fills the pane, never smaller than the diagram needs.
        let mut board = div()
            .id("diagram-board")
            .relative()
            .flex_1()
            .w_full()
            // A picture is fitted to the pane; only the boxes need room of their own.
            .when(preview.is_none(), |board| {
                board.min_w(px(board_w)).min_h(px(board_h))
            })
            .overflow_hidden()
            .bg(rgb(p.surface))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.diagram_connect_move(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.diagram_connect_finish(window_point(ev.position), false, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    if this.diagram_drag.is_some() {
                        this.diagram_connect_finish(window_point(ev.position), true, window, cx);
                    }
                }),
            )
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        board_surface.set((
                            f32::from(bounds.origin.x),
                            f32::from(bounds.origin.y),
                            f32::from(bounds.size.width),
                            f32::from(bounds.size.height),
                        ));
                    },
                    move |bounds, _state, window, _cx| {
                        for (x1, y1, x2, y2, last) in edges.clone() {
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                            path.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(p.accent));
                            }
                            // SURF-8 (D260): an 8 px filled arrowhead at the target end, along the edge.
                            if last
                                && let Some(tri) =
                                    crate::diagramtab::arrowhead((x1, y1), (x2, y2), 8.0)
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
                        if let Some((from_x, from_y, to_x, to_y, target)) = drag_paint.clone() {
                            let colour = if target.is_some() {
                                p.success
                            } else {
                                p.accent
                            };
                            let start =
                                point(bounds.origin.x + px(from_x), bounds.origin.y + px(from_y));
                            let end = point(bounds.origin.x + px(to_x), bounds.origin.y + px(to_y));
                            let mut path = PathBuilder::stroke(px(2.));
                            path.move_to(start);
                            path.line_to(end);
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(colour));
                            }
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    point(end.x - px(4.), end.y - px(4.)),
                                    size(px(8.), px(8.)),
                                ),
                                rgb(colour),
                            ));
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
            let hover_target = drag_preview
                .as_ref()
                .and_then(|(_, _, _, _, target)| target.as_deref())
                == Some(id.as_str());
            let node_w = w.max(24.0);
            let node_h = h.max(18.0);
            let click_id = id.clone();
            let mut node = self
                .clickable(
                    SharedString::from(format!("diagram-node-{id}")),
                    act(move |this, _window, cx| this.diagram_node_clicked(click_id.clone(), cx)),
                    cx,
                )
                .role(Role::ListItem)
                .aria_label(label.clone())
                .aria_selected(chosen)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(node_w))
                .h(px(node_h))
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(rgb(if hover_target {
                    p.success
                } else if chosen {
                    p.accent
                } else {
                    p.border_strong
                }))
                .bg(rgb(p.surface))
                .cursor_pointer()
                .child(label);
            if can_connect && !source_invalid {
                let socket_source = id.clone();
                node = node.child(
                    div()
                        .id(SharedString::from(format!("diagram-socket-{id}")))
                        .absolute()
                        .left(px(node_w / 2.0 - 7.0))
                        .top(px(node_h - 7.0))
                        .w(px(14.))
                        .h(px(14.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(p.accent))
                        .bg(rgb(p.surface))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                                cx.stop_propagation();
                                this.diagram_connect_press(&socket_source, ev, cx);
                            }),
                        )
                        .child(div().w(px(4.)).h(px(4.)).rounded_full().bg(rgb(p.accent))),
                );
            }
            board = board.child(node);
        }
        if let Some((_, _, to_x, to_y, target)) = drag_preview.as_ref()
            && target.is_none()
            && is_mermaid
        {
            let (to_x, to_y) = (*to_x, *to_y);
            board = board.child(
                div()
                    .absolute()
                    .left(px(to_x - 38.))
                    .top(px(to_y - 12.))
                    .w(px(76.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(self.metrics.radius())
                    .border_1()
                    .border_color(rgb(p.success))
                    .bg(rgb(p.surface))
                    .text_color(rgb(p.success))
                    .child(self.msg("diagram.new_node")),
            );
        }

        if source_invalid {
            board = board.child(
                div()
                    .absolute()
                    .left(px(12.))
                    .top(px(12.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(self.metrics.radius())
                    .border_1()
                    .border_color(rgb(p.warning))
                    .bg(rgb(p.surface))
                    .child(format!(
                        "Source invalid — showing the last valid preview. Fix the source to edit: {parse_error_text}"
                    )),
            );
        }
        let mut column = div().flex_1().h_full().min_h(px(0.)).flex().flex_col();
        if is_mermaid && let Some(path) = file_path.as_ref() {
            let path = path.to_string();
            let label = self.msgf("diagram.file_path", &[("path", &path)]);
            column = column.child(
                div()
                    .id("diagram-file-path")
                    .flex_none()
                    .px(px(12.))
                    .py(px(4.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .text_color(rgb(p.muted))
                    .child(label),
            );
        }
        column = column.child(
            div()
                .id("diagram-canvas-scroll")
                .flex_1()
                // The board keeps its size and scrolls; the source and label rows below must stay
                // on screen (found once the 260 px sidebar showed on this tab, D254).
                .min_h(px(0.))
                .overflow_scroll()
                .p_4()
                // A column, so the board can grow to the height of the pane.
                .flex()
                .flex_col()
                .child(board),
        );
        if !list_items.is_empty() {
            let mut list = div()
                .id("diagram-list")
                .flex_none()
                .max_h(px(150.))
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(4.))
                .border_t_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col()
                .gap(px(1.));
            for item in list_items.iter().take(300) {
                let key = item.key.clone();
                let click_key = key.clone();
                let chosen = selected.as_deref() == Some(key.as_str());
                let row_label = if item.label.is_empty() {
                    key.clone()
                } else {
                    format!("{}: {}", item.item_kind, item.label.replace('\n', " "))
                };
                list = list.child(
                    self.clickable(
                        SharedString::from(format!("diagram-list-row-{key}")),
                        act(move |this, _window, cx| {
                            if let Some(state) = this.diagram.as_mut() {
                                state.set_selection(Some(click_key.clone()));
                                state.message = format!("selected item {}", click_key);
                            }
                            this.log
                                .event("diagram", &format!("selected item {}", click_key));
                            cx.notify();
                        }),
                        cx,
                    )
                    .role(Role::ListItem)
                    .aria_label(row_label.clone())
                    .aria_selected(chosen)
                    .px(px(6.))
                    .py(px(2.))
                    .cursor_pointer()
                    .when(chosen, |row| row.bg(rgb(p.selection)))
                    .child(row_label),
                );
            }
            column = column.child(list);
        }
        if source_invalid {
            column = column.child(
                div()
                    .id("diagram-invalid-banner")
                    .flex_none()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(format!(
                        "Source invalid: {parse_error_text}. Editing and export are disabled until the source parses."
                    )),
            );
        }
        let show_source_only = !source_only.is_empty()
            && ((is_mermaid && !kind_is_flowchart)
                || source_only
                    .iter()
                    .any(|feature| feature.key.starts_with("detected-")));
        if show_source_only && !source_invalid {
            let mut banner = div()
                .id("diagram-source-only-banner")
                .flex_none()
                .px(px(12.))
                .py(px(4.))
                .border_t_1()
                .border_color(rgb(p.border))
                .flex()
                .flex_col();
            for feature in &source_only {
                banner = banner.child(format!("Source only: {}", feature.description));
            }
            column = column.child(banner);
        }
        if let Some(input) = source_input {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .items_end()
                    .gap(self.metrics.space(2))
                    .px(px(12.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(self.msg("diagram.source"))
                    .child(
                        div()
                            .id("diagram-source-box")
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(160. * self.metrics.ui_scale))
                            .p(px(6.))
                            .border_1()
                            .rounded(self.metrics.radius())
                            .border_color(rgb(p.border_subtle))
                            .overflow_y_scroll()
                            // The box itself fills its parent and would clip; let it grow instead.
                            .child(div().w_full().child(input)),
                    )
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
                    .child(if kind_is_flowchart {
                        self.msg("diagram.label").to_string()
                    } else {
                        form.as_ref()
                            .and_then(|form| form.field_key.clone())
                            .map(|key| format!("{key}:"))
                            .unwrap_or_else(|| self.msg("diagram.label").to_string())
                    })
                    .child(input)
                    .child(self.button(
                        "diagram-rename",
                        Content::Label(if kind_is_flowchart {
                            self.msg("diagram.rename").to_string()
                        } else {
                            self.msg("diagram.form_apply").to_string()
                        }),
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
        // An open edge popover's label commits the same way (C3).
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let number = state.add_card();
        self.log.event("canvas", &format!("added card {number}"));
        self.canvas_changed(cx);
    }

    /// Add a group centred on the visible board (C6 groups, slice 1a): the Canvas menu row
    /// `menu.canvas_add_group` and, through the one menu table, the same-named palette command.
    /// No toolbar button in this slice — the proven XTEST toolbar anchors must not move; a
    /// button can come later with re-measured anchors. Guarded and commit-first exactly like
    /// `canvas_add_card` (an open card or group-label editor and an open edge popover commit
    /// as their own undo steps before the add's snapshot), one undo step for the group itself,
    /// selected on creation, and saved through `canvas_changed` like every other add. Where
    /// it lands is [`CanvasTab::new_group_centre_top_left`]: the visible centre through the
    /// current view at the default 300x200, geometrically nested in whatever group already
    /// contains that centre.
    pub(super) fn canvas_add_group(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "add group") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let (x, y) = state.new_group_centre_top_left();
        let id = state.add_group(x, y);
        self.log.event("canvas", &format!("group added {id}"));
        self.canvas_changed(cx);
    }

    /// Set the selected group's background (C6 groups, slice 1b): the Canvas menu row
    /// `menu.canvas_group_background` and, through the one menu table, the same-named palette
    /// command. Guarded and commit-first exactly like `canvas_add_file_card` (an open card
    /// or group-label editor and an open edge popover commit as their own undo steps before
    /// the picker opens over the board as last seen), then the image picker
    /// (`OverlayKind::GroupBackground`, the C4 all-files picker's rows through the decoder
    /// filter) with the selected group captured on the overlay state — the choice writes to
    /// that group at `cover` when the deferred drain lands it, one board undo step. With no
    /// group selected the picker never opens: `group background set refused: no group is
    /// selected`. Style editing in-app is out of this slice; the set always writes `cover`.
    pub(super) fn canvas_set_group_background(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::Canvas, "set group background") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let group = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_group().map(ToString::to_string));
        let Some(group) = group else {
            self.log.event(
                "canvas",
                "group background set refused: no group is selected",
            );
            cx.notify();
            return;
        };
        self.open_overlay(OverlayKind::GroupBackground, window, cx);
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.group_background_for = Some(group);
        }
        // The commits above arm the root refocus, which would steal focus from the picker's
        // box on the next frame (the D307 race `canvas_add_file_card` clears the same way).
        self.canvas_refocus_root = false;
    }

    /// A background chosen in the Set-group-background picker (C6 groups, slice 1b), drained
    /// beside `AddCanvasFile` where the window is. Commit-first (the insert helpers' paths
    /// commit again here, a no-op after the picker's own commits), then the captured group
    /// gets the picked path at `cover` as one undo step (`CanvasTab::set_group_background`)
    /// and the save is armed. A group that left the board between the pick and the drain
    /// refuses with its log line and writes nothing; an unchanged choice (the same picture
    /// already at `cover`) takes no step.
    pub(super) fn canvas_set_group_background_chosen(
        &mut self,
        group: &str,
        path: &VaultPath,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::Canvas, "set group background") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let is_group = self.canvas.as_ref().is_some_and(|state| {
            matches!(
                state.doc.nodes.iter().find(|node| node.id() == group),
                Some(CanvasNode::Group(_))
            )
        });
        if !is_group {
            self.log.event(
                "canvas",
                &format!("group background set refused {group}: no such group"),
            );
            cx.notify();
            return;
        }
        let changed = self
            .canvas
            .as_mut()
            .is_some_and(|state| state.set_group_background(group, path.as_str()));
        if changed {
            self.log.event(
                "canvas",
                &format!("group background set {group} {}", path.as_str()),
            );
            self.canvas_changed(cx);
        } else {
            self.log.event(
                "canvas",
                &format!("group background unchanged {group} {}", path.as_str()),
            );
            cx.notify();
        }
    }

    /// Open the Locate picker for a broken file card (C6 broken cards, D340; ticket §8/Q7):
    /// a broken card's double-click routes here instead of `click_file` (which today does
    /// extension-dependent nonsense on a missing file). Guarded and commit-first exactly
    /// like `canvas_set_group_background`, then the all-files picker
    /// (`OverlayKind::LocateFile`) with the card captured on the overlay state — the choice
    /// rewrites the card's `file` (subpath preserved) when the deferred drain lands it, one
    /// board undo step. A card that is not a broken file card never opens the picker:
    /// `card locate refused {id}: no such broken file card`.
    pub(super) fn canvas_locate_file(
        &mut self,
        card_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::Canvas, "locate file") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let broken = self.canvas.as_ref().is_some_and(|state| {
            matches!(
                state.doc.nodes.iter().find(|node| node.id() == card_id),
                Some(CanvasNode::File(card)) if canvas_file_broken(&self.files, &card.file)
            )
        });
        if !broken {
            self.log.event(
                "canvas",
                &format!("card locate refused {card_id}: no such broken file card"),
            );
            cx.notify();
            return;
        }
        self.open_overlay(OverlayKind::LocateFile, window, cx);
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.locate_for = Some(card_id.to_string());
        }
        // The commits above arm the root refocus, which would steal focus from the picker's
        // box on the next frame (the D307 race `canvas_add_file_card` clears the same way).
        self.canvas_refocus_root = false;
    }

    /// A file chosen in the Locate picker (C6 broken cards, D340), drained beside
    /// `SetGroupBackground` where the window is. Commit-first, then the captured card gets
    /// the picked path as one undo step (`CanvasTab::set_card_file_path`, subpath preserved)
    /// and the save is armed. A card that left the board or stopped being a file card
    /// between the pick and the drain refuses with its log line and writes nothing; an
    /// unchanged choice takes no step.
    pub(super) fn canvas_locate_file_chosen(
        &mut self,
        card: &str,
        path: &VaultPath,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::Canvas, "locate file") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let old_path = self.canvas.as_ref().and_then(|state| {
            state
                .doc
                .nodes
                .iter()
                .find(|node| node.id() == card)
                .and_then(|node| match node {
                    CanvasNode::File(f) => Some(f.file.clone()),
                    _ => None,
                })
        });
        let Some(old_path) = old_path else {
            self.log.event(
                "canvas",
                &format!("card locate refused {card}: no such broken file card"),
            );
            cx.notify();
            return;
        };
        let changed = self
            .canvas
            .as_mut()
            .is_some_and(|state| state.set_card_file_path(card, path.as_str()));
        if changed {
            self.log.event(
                "canvas",
                &format!("card located {card} {old_path} -> {}", path.as_str()),
            );
            self.canvas_changed(cx);
        } else {
            self.log.event(
                "canvas",
                &format!("card locate unchanged {card} {}", path.as_str()),
            );
            cx.notify();
        }
    }

    /// Clear the selected group's background (C6 groups, slice 1b): the Canvas menu row
    /// `menu.canvas_group_background_clear` and the same-named palette command. Guarded and
    /// commit-first like the set, then `CanvasTab::clear_group_background` removes path and
    /// style as one undo step, saved through `canvas_changed`. With no group selected it
    /// refuses with `group background clear refused: no group is selected`; on a group that
    /// already has no background it logs the unchanged line and takes no step.
    pub(super) fn canvas_clear_group_background(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "clear group background") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let group = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_group().map(ToString::to_string));
        let Some(group) = group else {
            self.log.event(
                "canvas",
                "group background clear refused: no group is selected",
            );
            cx.notify();
            return;
        };
        let changed = self
            .canvas
            .as_mut()
            .is_some_and(|state| state.clear_group_background(&group));
        if changed {
            self.log
                .event("canvas", &format!("group background cleared {group}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("group background unchanged {group}"));
            cx.notify();
        }
    }

    /// Set the selected group's background style (C6 groups, D344): the three Canvas-menu
    /// rows `menu.canvas_group_background_cover` / `_ratio` / `_repeat` and their palette
    /// commands, one parameterized handler modelled on `canvas_clear_group_background`.
    /// Guarded and commit-first; with no group selected it refuses with `group background
    /// style refused: no group is selected`; a real change logs `group background style set
    /// {group} {style}` through `canvas_changed`, an already-that-style group logs the
    /// unchanged line and takes no step.
    pub(super) fn canvas_set_group_background_style(
        &mut self,
        style: BackgroundStyle,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(TabView::Canvas, "set group background style") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let group = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_group().map(ToString::to_string));
        let Some(group) = group else {
            self.log.event(
                "canvas",
                "group background style refused: no group is selected",
            );
            cx.notify();
            return;
        };
        let style_name = style.as_str().to_string();
        let changed = self
            .canvas
            .as_mut()
            .is_some_and(|state| state.set_group_background_style(&group, style));
        if changed {
            self.log.event(
                "canvas",
                &format!("group background style set {group} {style_name}"),
            );
            self.canvas_changed(cx);
        } else {
            self.log.event(
                "canvas",
                &format!("group background style unchanged {group} {style_name}"),
            );
            cx.notify();
        }
    }

    /// Add-file-card entry (C4, ticket §7): a toolbar button and a Canvas-menu row. Guarded
    /// like `canvas_add_card`, commits any open card editor / edge popover first (so the picker
    /// opens over the board as the user last saw it, and the drain's commit is then a no-op),
    /// and opens the all-files picker (`OverlayKind::AllFiles`). The commits arm the root
    /// refocus, which would steal focus from the picker's box on the next frame (the D307 race),
    /// so it is cleared after the overlay focuses its input — the edge popover's own discipline.
    pub(super) fn canvas_add_file_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "add file card") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        self.open_overlay(OverlayKind::AllFiles, window, cx);
        self.canvas_refocus_root = false;
    }

    /// A file chosen in the Add-file-card picker (C4), drained beside `OpenFile` where the
    /// window is available. Commit-first (the insert helper does it), then the card lands
    /// centred on the visible board (ruling 4) as one undo step, and the save is armed through
    /// `canvas_changed`. Duplicates and the open board itself are allowed — the picker offered
    /// them and the model dedupes nothing.
    ///
    /// Unresolved at drain (the file vanished between the picker's refresh and this frame):
    /// placed anyway. The picker's list was the vault's files when it refreshed, the drain runs
    /// on the next frame, and the model holds any path string — a card pointing at a gone file
    /// is the broken-card state C6 renders with its reason, where silently dropping the user's
    /// pick would read as the button doing nothing. Recorded in the C4 report.
    pub(super) fn canvas_add_file_card_chosen(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "add file card") {
            return;
        }
        let Some((x, y)) = self
            .canvas
            .as_ref()
            .map(|state| state.new_file_centre_top_left())
        else {
            return;
        };
        self.canvas_insert_file_card(path.as_str(), x, y, cx);
    }

    /// Place a file card at a board top-left: commit-first (an open card editor's text and an
    /// open edge popover's label land as their own undo steps before the structural add, the
    /// D307 paths every other add uses), one undo step for the card itself, `canvas   card added
    /// {id} {path}`, and the save armed. Shared by the picker drain (centre) and the tree-drag
    /// drop (the pointer). The caller has already guarded its surface.
    fn canvas_insert_file_card(&mut self, path: &str, x: i64, y: i64, cx: &mut Context<Self>) {
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let id = state.add_file_card(path, x, y);
        self.log.event("canvas", &format!("card added {id} {path}"));
        self.canvas_changed(cx);
    }

    /// A press on a tree file row (C4, ruling 6): record the pending drag — path, basename and
    /// press point captured now, so a virtualized row unmounting mid-drag strands nothing — and
    /// clear the stale click suppression from any earlier drag. Below the 8 px threshold the
    /// press stays a click and the row's own click opens the file; past it, the drag layer
    /// takes the pointer (see `canvas_tree_drag_layer`). Folder rows never call this.
    pub(super) fn tree_press(&mut self, path: &str, name: &str, ev: &MouseDownEvent) {
        self.tree_drag_suppress_click = None;
        let start = window_point(ev.position);
        self.tree_drag = Some(TreeCanvasDrag::new(path, name, start));
    }

    /// Pointer motion while a tree press is pending: track the pointer and latch the arm past
    /// the threshold (the tab tear-off rule). Runs from the tree row, from the root (the press
    /// started in the sidebar, so early motion is over the sidebar and its own rows), and from
    /// the drag layer once armed. Notifies only while a drag is pending and moving.
    pub(super) fn tree_drag_move(&mut self, pointer: (f32, f32), cx: &mut Context<Self>) {
        let Some(drag) = self.tree_drag.as_mut() else {
            return;
        };
        if drag.pointer == pointer {
            return;
        }
        drag.pointer = pointer;
        let past = tree_drag_past_threshold(drag.start, pointer);
        drag.armed |= past;
        cx.notify();
    }

    /// The tree file row's click (C4, ruling 6): a press that became a drag never opens its
    /// file — suppressed by the latched arm, and by the finish that already ran (GPUI fires
    /// the click in the mouse-up's bubble phase, after the layer's and root's up handlers).
    /// A plain click clears the pending press and opens through the tree's own dispatch,
    /// logging the tree click's own line first, as the row always has.
    pub(super) fn tree_file_clicked(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tree_drag_suppress_click.as_deref() == Some(path) {
            self.tree_drag_suppress_click = None;
            self.tree_drag = None;
            cx.notify();
            return;
        }
        if self
            .tree_drag
            .as_ref()
            .is_some_and(|drag| drag.path == path && drag.armed)
        {
            self.tree_drag = None;
            self.tree_drag_suppress_click = Some(path.to_string());
            cx.notify();
            return;
        }
        self.tree_drag = None;
        self.log.event("click", &format!("file {path}"));
        self.click_file(path, window, cx);
    }

    /// The left release of a tree press (C4, ruling 6), from the drag layer and from the root:
    /// take the pending drag once, so the second finisher is a no-op. Below the threshold there
    /// is nothing to finish — the release is the row's click, which opens the file. Past it the
    /// release is a drop: on the active canvas board the card's top-left is the drop point
    /// (`CanvasTab::drop_point`, overlap allowed, the new card topmost); anywhere else — the
    /// toolbar, the tree, another tab, an unmeasured surface — it cancels with the status reason
    /// and no card. Either way the release click on the row is suppressed for this file.
    /// The threshold is re-read at the release point, so a drag whose moves were coalesced
    /// (one jump from row to board) still drops where it lands.
    pub(super) fn finish_tree_drag(&mut self, up: (f32, f32), cx: &mut Context<Self>) {
        let Some(drag) = self.tree_drag.take() else {
            return;
        };
        let past = drag.armed || tree_drag_past_threshold(drag.start, up);
        if !past {
            return;
        }
        self.tree_drag_suppress_click = Some(drag.path.clone());
        let drop = if self.tab().view == TabView::Canvas {
            self.canvas
                .as_ref()
                .and_then(|state| state.drop_point(up.0, up.1))
        } else {
            None
        };
        if let Some((x, y)) = drop {
            self.canvas_insert_file_card(&drag.path, x, y, cx);
            return;
        }
        self.canvas_tree_drag_cancelled("outside a canvas board", cx);
    }

    /// Cancel a tree drag without placing anything (Esc, and the outside-board drop's tail):
    /// the status reason names the remedy, the log names the cause, and the pending press is
    /// gone. The release that follows an Esc is still suppressed for this file, so putting the
    /// button down on the row and pressing Esc cannot open it by accident.
    pub(super) fn cancel_tree_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.tree_drag.take() else {
            return;
        };
        self.tree_drag_suppress_click = Some(drag.path);
        self.canvas_tree_drag_cancelled("escape", cx);
    }

    /// The cancelled tree drag's refusal: status text and log line, nothing placed.
    fn canvas_tree_drag_cancelled(&mut self, why: &str, cx: &mut Context<Self>) {
        self.status = self.msg("canvas.drag_cancelled");
        self.log.event("canvas", &format!("drag cancelled {why}"));
        cx.notify();
    }

    /// The tree-drag layer (C4, ruling 6): drawn above everything but the Settings modal only
    /// while a tree drag is armed, in the divider drag layer's shape — a full-window occluding
    /// div that owns move/up tracking outside the press element. That occlusion is the pointer
    /// discipline while dragging: the board under it receives no hover, pan or card-drag moves
    /// (and the board's own move handler also stands down while armed), so the gestures cannot
    /// fight. The ghost is a label with the dragged file's basename, following the pointer at
    /// (+12, +12) — no GPUI drag-and-drop exists in this app to reuse (audit §3.1). Its id
    /// follows the divider layer's `pane-drag-layer` precedent: move/up handlers only, so the
    /// control inventory (which reads click/press ids) does not count it as a clickable.
    pub(super) fn canvas_tree_drag_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let drag = self.tree_drag.as_ref()?;
        if !drag.armed {
            return None;
        }
        let p = self.palette;
        let (x, y) = drag.pointer;
        Some(
            div()
                .id("canvas-tree-drag-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                    this.tree_drag_move(window_point(ev.position), cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                        this.finish_tree_drag(window_point(ev.position), cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                        this.finish_tree_drag(window_point(ev.position), cx);
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(x + 12.0))
                        .top(px(y + 12.0))
                        .px(px(8.))
                        .py(px(4.))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .bg(rgb(p.surface))
                        .text_size(TypeRole::Caption.size(&self.metrics))
                        .text_color(rgb(p.text))
                        .child(drag.name.clone()),
                )
                .into_any_element(),
        )
    }

    /// Delete whatever is selected — the node (and every edge touching it, item 12) or the
    /// edge (C3) — for the toolbar button and the menu row. The choice is recorded: one Delete
    /// action for both, because the selection is one enum; the button's label follows the
    /// variant (see the toolbar paint).
    pub(super) fn canvas_delete_card(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "delete card") {
            return;
        }
        // Commit an open card editor first (see `canvas_add_card`): deleting the very node being
        // edited then works naturally — its text is written, then the node and its edges go.
        // An open edge popover commits the same way (C3): its label lands as its own undo step,
        // then the selection it named is deleted.
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        self.canvas_delete_selection_now(cx);
    }

    /// The Delete key on the canvas (C3): bound contextless before the editor's keys like
    /// canvas undo, so it reaches here only where no editor owns the key; the guards below are
    /// the second lock. It runs only on the canvas surface, with no card editor and no edge
    /// popover open (both own Delete as text), and only when the root itself is focused — the
    /// `canvas_space_pan_allowed` family — so Delete in any text box still deletes text.
    /// Backspace is deliberately not bound: it is the editor's text key everywhere.
    pub(super) fn canvas_delete_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Drawio {
            self.drawio_delete_key(window, cx);
            return;
        }
        if self.tab().view != TabView::Canvas {
            return;
        }
        let Some(state) = self.canvas.as_ref() else {
            return;
        };
        if state.editing.is_some() || state.edge_edit.is_some() || state.node_edit.is_some() {
            return;
        }
        if !self.focus.is_focused(window) {
            return;
        }
        self.canvas_delete_selection_now(cx);
    }

    /// Delete the current selection, whatever variant it is, and log it by kind. The shared
    /// tail of the toolbar/menu delete (which commits editors first) and the Delete key
    /// (which refuses while one is open).
    fn canvas_delete_selection_now(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(deleted) = state.delete_selection() else {
            return;
        };
        match deleted {
            CanvasSelection::Node(id) => {
                self.log.event("canvas", &format!("deleted card {id}"));
            }
            CanvasSelection::Edge(id) => {
                self.log.event("canvas", &format!("edge deleted {id}"));
            }
        }
        self.canvas_changed(cx);
    }

    /// Link the first selected node to the next one selected (item 12).
    pub(super) fn canvas_link(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "link cards") {
            return;
        }
        // Commit an open card editor first (see `canvas_add_card`), so a link never starts from a
        // board whose visible card text is still only in the editor. An open edge popover's
        // label commits the same way (C3).
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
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
        if self.tab().view == TabView::Base {
            self.base_undo_redo(redo, cx);
            return;
        }
        if self.tab().view == TabView::Drawio {
            self.drawio_undo_redo(redo, cx);
            return;
        }
        if self.tab().view == TabView::MermaidEditor {
            self.diagram_undo_redo(redo, cx);
            return;
        }
        if !self.surface_ready(TabView::Canvas, if redo { "redo" } else { "undo" }) {
            return;
        }
        // Commit first (§2.4): the commit takes its own snapshot, so the undo below steps back
        // over the text edit itself instead of stranding the editor over a restored document.
        // `CanvasTab::restore` also clears `editing`, so no editor can outlive its document.
        // An open edge popover commits the same way (C3; restore clears it too).
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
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
    /// zoom chord, so its `ctrl+=` does what it did before this binding existed). An open
    /// edge popover suppresses them the same way (C3): its text boxes are editors too, and
    /// this guard is the one place that must learn about the second popover field.
    fn canvas_zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Drawio {
            self.drawio_zoom(factor, cx);
            return;
        }
        if !self.surface_ready(TabView::Canvas, "zoom canvas") {
            return;
        }
        if self.canvas.as_ref().is_some_and(|state| {
            state.editing.is_some() || state.edge_edit.is_some() || state.node_edit.is_some()
        }) {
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
        if self.tab().view == TabView::Drawio {
            self.drawio_zoom_fit(cx);
            return;
        }
        if !self.surface_ready(TabView::Canvas, "fit canvas") {
            return;
        }
        if self.canvas.as_ref().is_some_and(|state| {
            state.editing.is_some() || state.edge_edit.is_some() || state.node_edit.is_some()
        }) {
            return;
        }
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if !state.fit_to_window() {
            return;
        }
        let percent = state.view.percent();
        self.log
            .event("canvas", &format!("fit zoom {:.0}%", percent));
        cx.notify();
    }

    /// The active board's zoom as a percentage, for the toolbar readout (C4 alignment, the PDF
    /// readout's source shape). 100 % with no board open.
    pub(super) fn canvas_zoom_percent(&self) -> f32 {
        self.canvas
            .as_ref()
            .map_or(100.0, |state| state.view.percent())
    }

    /// Per-mode groups of the shared wrapped formatting bar for a Canvas tab: add, edit, group,
    /// view and file controls. They are moved from the old per-pane canvas bar, so the wrapped
    /// two-row flow carries every board action on every `.canvas` tab. Universal Undo/Redo route
    /// to `canvas_undo_redo`; selection-dependent controls are disabled with the menu's catalog
    /// reason until their card, node or group is selected. The live zoom readout stays between
    /// the zoom-out and zoom-in buttons (not a control).
    pub(super) fn canvas_toolbar_groups(&self, cx: &mut Context<Self>) -> Vec<ModeToolbarGroup> {
        let Some(state) = self.canvas.as_ref() else {
            return Vec::new();
        };
        let selected = state.selected.is_some();
        let node_selected = state.selected_node().is_some();
        let group_selected = state.selected_group().is_some();
        let edge_selected = state.selected_edge().is_some();
        let linking = state.link_from.is_some();
        let card_why = self.msg("menu.reason.no_card");
        let group_why = self.msg("menu.reason.no_group");
        let node_state = |this: &Self, label_key: &'static str| -> ButtonState {
            let tip = this.msg(label_key);
            if node_selected {
                ButtonState::default().tip(tip)
            } else {
                ButtonState::disabled(true).tip(format!("{tip} ({card_why})"))
            }
        };
        let group_state = |this: &Self, label_key: &'static str| -> ButtonState {
            let tip = this.msg(label_key);
            if group_selected {
                ButtonState::default().tip(tip)
            } else {
                ButtonState::disabled(true).tip(format!("{tip} ({group_why})"))
            }
        };
        let delete_label = if edge_selected {
            self.msg("canvas.delete_edge")
        } else {
            self.msg("canvas.delete_card")
        };
        let delete_state = if selected {
            ButtonState::default().tip(delete_label)
        } else {
            ButtonState::disabled(true)
                .tip(format!("{} ({card_why})", self.msg("canvas.delete_card")))
        };
        let link_tip = if linking {
            self.msg("canvas.link_pick_target")
        } else {
            self.msg("canvas.link")
        };
        let link_state = if node_selected || linking {
            ButtonState {
                on: linking,
                tooltip: Some(link_tip),
                ..Default::default()
            }
        } else {
            ButtonState::disabled(true).tip(format!("{} ({card_why})", self.msg("canvas.link")))
        };
        let item = |this: &Self,
                    id: &'static str,
                    label_key: &'static str,
                    variant: Variant,
                    state: ButtonState,
                    action: OnClick,
                    cx: &mut Context<Self>| {
            let state = if state.tooltip.is_none() {
                state.tip(this.msg(label_key))
            } else {
                state
            };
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
        let add = vec![
            item(
                self,
                "canvas-add",
                "canvas.add_card",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.canvas_add_card(cx)),
                cx,
            ),
            item(
                self,
                "canvas-add-file",
                "canvas.add_file_card",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, window, cx| this.canvas_add_file_card(window, cx)),
                cx,
            ),
            item(
                self,
                "canvas-add-link",
                "canvas.add_link_card",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, window, cx| this.canvas_open_link_prompt(window, cx)),
                cx,
            ),
            item(
                self,
                "canvas-add-group",
                "canvas.add_group",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.canvas_add_group(cx)),
                cx,
            ),
        ];
        let edit = vec![
            item(
                self,
                "canvas-link",
                "canvas.link",
                Variant::Toggle,
                link_state,
                act(|this, _window, cx| this.canvas_link(cx)),
                cx,
            ),
            item(
                self,
                "canvas-delete",
                "canvas.delete_card",
                Variant::Danger,
                delete_state,
                act(|this, _window, cx| this.canvas_delete_card(cx)),
                cx,
            ),
            item(
                self,
                "canvas-set-node-colour",
                "canvas.node_colour_action",
                Variant::Secondary,
                node_state(self, "canvas.node_colour_action"),
                act(|this, window, cx| this.canvas_set_node_colour(window, cx)),
                cx,
            ),
            item(
                self,
                "canvas-bring-front",
                "canvas.bring_to_front",
                Variant::Secondary,
                node_state(self, "canvas.bring_to_front"),
                act(|this, _window, cx| this.canvas_bring_to_front(cx)),
                cx,
            ),
            item(
                self,
                "canvas-send-back",
                "canvas.send_to_back",
                Variant::Secondary,
                node_state(self, "canvas.send_to_back"),
                act(|this, _window, cx| this.canvas_send_to_back(cx)),
                cx,
            ),
        ];
        let group = vec![
            item(
                self,
                "canvas-group-background",
                "canvas.group_background",
                Variant::Secondary,
                group_state(self, "canvas.group_background"),
                act(|this, window, cx| this.canvas_set_group_background(window, cx)),
                cx,
            ),
            item(
                self,
                "canvas-group-background-cover",
                "canvas.group_background_cover",
                Variant::Secondary,
                group_state(self, "canvas.group_background_cover"),
                act(|this, _window, cx| {
                    this.canvas_set_group_background_style(BackgroundStyle::Cover, cx)
                }),
                cx,
            ),
            item(
                self,
                "canvas-group-background-ratio",
                "canvas.group_background_ratio",
                Variant::Secondary,
                group_state(self, "canvas.group_background_ratio"),
                act(|this, _window, cx| {
                    this.canvas_set_group_background_style(BackgroundStyle::Ratio, cx)
                }),
                cx,
            ),
            item(
                self,
                "canvas-group-background-repeat",
                "canvas.group_background_repeat",
                Variant::Secondary,
                group_state(self, "canvas.group_background_repeat"),
                act(|this, _window, cx| {
                    this.canvas_set_group_background_style(BackgroundStyle::Repeat, cx)
                }),
                cx,
            ),
            item(
                self,
                "canvas-group-background-clear",
                "canvas.group_background_clear",
                Variant::Secondary,
                group_state(self, "canvas.group_background_clear"),
                act(|this, _window, cx| this.canvas_clear_group_background(cx)),
                cx,
            ),
        ];
        let unit = self.metrics.ui_scale;
        let zoom_readout = div()
            .id("canvas-zoom-readout")
            .flex_1()
            .min_w(px(0.))
            .h(px(crate::FORMAT_BAR_BUTTON_SIZE * unit))
            .px(px(4. * unit))
            .flex()
            .items_center()
            .justify_center()
            .text_size(TypeRole::Row.size(&self.metrics))
            .text_color(rgb(self.palette.text))
            .whitespace_nowrap()
            .child(format!("{:.0}%", self.canvas_zoom_percent()))
            .into_any_element();
        let view = vec![
            item(
                self,
                "canvas-zoom-out",
                "canvas.zoom_out",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.canvas_zoom_out(cx)),
                cx,
            ),
            zoom_readout,
            item(
                self,
                "canvas-zoom-in",
                "canvas.zoom_in",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.canvas_zoom_in(cx)),
                cx,
            ),
            item(
                self,
                "canvas-zoom-fit",
                "canvas.zoom_fit",
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.canvas_zoom_fit(cx)),
                cx,
            ),
        ];
        let file = vec![item(
            self,
            "canvas-export-png",
            "canvas.export_png",
            Variant::Secondary,
            ButtonState::default(),
            act(|this, _window, cx| this.canvas_export_png(cx)),
            cx,
        )];
        vec![
            ModeToolbarGroup {
                label_key: "toolbar.group.canvas_add",
                items: add,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.canvas_edit",
                items: edit,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.canvas_group",
                items: group,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.canvas_view",
                items: view,
            },
            ModeToolbarGroup {
                label_key: "toolbar.group.canvas_file",
                items: file,
            },
        ]
    }

    /// Open the floating text editor on card `id` (ticket §7 Q3, §17 C2's editor half). `text`
    /// nodes open one for their Markdown; `group` nodes open the same editor for their
    /// one-line label (C6 groups, slice 1a — the label loads as the editor's text and commits
    /// through `CanvasTab::set_group_label` on close, flattened and trimmed there, with the
    /// formatting bar hidden for it in the pane). A file, link or unknown card's double-click
    /// stays a no-op here. Opening another card commits the one already open first; opening
    /// the card already being edited only refocuses its editor.
    pub(super) fn canvas_open_card_editor(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use regolith_markdown_editor_core::EditorMode;
        // The node's text as the board holds it now: a text card's Markdown, or a group's
        // label (empty when the group carries none). A card that is gone, or is neither,
        // has nothing to edit here.
        let Some(text) = self.canvas.as_ref().and_then(|state| {
            state
                .doc
                .nodes
                .iter()
                .find(|node| node.id() == id)
                .and_then(|node| match node {
                    CanvasNode::Text(card) => Some(card.text.clone()),
                    CanvasNode::Group(group) => Some(group.label.clone().unwrap_or_default()),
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
            self.canvas_refocus_root = false;
            return;
        }
        // Another card is being edited: its text goes into its node before this one opens.
        // An open edge popover's label commits the same way (C3): the two floating editors
        // never coexist.
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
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
        // C5a: the board embed provider at depth 1 (the card sits one board deep), so an
        // embed line typed into a card draws its miniature while the caret is elsewhere,
        // exactly as in a note. Read-only there as everywhere (C5a); the raw line returns
        // on caret by the engine's own rule.
        self.install_canvas_embed_provider(&editor, super::embed::EmbedHost::CardEditor, 1, cx);
        // D353 (slice 8): inline images in a card editor draw exactly as in a note.
        self.install_editor_image_provider(&editor, super::embed::EmbedHost::CardEditor, cx);
        self.install_math_provider(&editor, super::embed::EmbedHost::CardEditor, cx);
        self.install_code_colors(&editor, cx);
        cx.subscribe_in(
            &editor,
            window,
            |this: &mut RootView, source, event: &EditorEvent, window, cx| {
                if let EditorEvent::EditMath {
                    range,
                    source: latex,
                    inline,
                    ..
                } = event
                {
                    let old = Some((latex.to_string(), !inline));
                    this.formula_dialog(source.clone(), range.clone(), old, window, cx);
                }
            },
        )
        .detach();
        editor.update(cx, |ed, cx| {
            // Load the card's raw Markdown as it stands in the document: there is no session
            // document behind a card, so no `sync::editor_text` conversion applies, and untouched
            // text writes back byte-for-byte (§2.2).
            ed.set_text(text, cx);
            // The load is not an edit: nothing was typed, so nothing is queued.
            let _ = ed.take_edits();
            ed.focus(window, cx);
        });
        // No other event is heard: with commit-on-close, `Changed` needs no handler, and link clicks
        // inside a card editor are dropped in this slice (§2.2).
        if let Some(state) = self.canvas.as_mut() {
            state.editing = Some(CanvasCardEdit {
                id: id.to_string(),
                editor,
                scroll: ScrollHandle::new(),
            });
        }
        // The commits above set `canvas_refocus_root`; clear it so the next render does not
        // steal focus from the editor just focused (C3, the popover-open race).
        self.canvas_refocus_root = false;
        cx.notify();
    }

    /// Close the floating card editor, writing its text into its node: one board undo step when
    /// the text changed, none when it did not (§2.2). This is the only path that writes card
    /// text, and it writes through the model (`CanvasTab::set_card_text`) only — never through a
    /// session, which a card has none of. Takes no `window`: callers that have one refocus the
    /// root themselves, since leaving a tab or saving has no window to refocus with.
    ///
    /// A group label rides the same editor and the same close (C6 groups, slice 1a): the
    /// commit branches on the node's kind to `CanvasTab::set_group_label` — still one board
    /// undo step, empty text clearing the label — and logs `group label …` instead. Done,
    /// a press outside the panel and every commit-first caller (add, link, undo/redo, save,
    /// leaving the tab) all come through here, so the label has exactly the card text's
    /// commit rules; Esc stays the editor's own (its menus), as D297 settled for cards.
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
        let is_group = matches!(
            state.doc.nodes.iter().find(|node| node.id() == edit.id),
            Some(CanvasNode::Group(_))
        );
        let changed = if is_group {
            state.set_group_label(&edit.id, &text)
        } else {
            state.set_card_text(&edit.id, &text)
        };
        // The borrow of `self.canvas` ends above; the log and the save arming below need `self`.
        if changed {
            self.log.event(
                "canvas",
                &format!(
                    "{}updated {}",
                    if is_group {
                        "group label "
                    } else {
                        "card text "
                    },
                    edit.id
                ),
            );
            // Dirty by derivation plus autosave arming, exactly like a structural change (§2.2).
            self.canvas_changed(cx);
        } else {
            self.log.event(
                "canvas",
                &format!(
                    "{}unchanged {}",
                    if is_group {
                        "group label "
                    } else {
                        "card text "
                    },
                    edit.id
                ),
            );
            cx.notify();
        }
    }

    /// Open the floating edge popover on edge `id` (C3): a one-line label box at the edge's
    /// midpoint, with colour and end controls beside it (the paint is in `canvas_pane`). The
    /// sidebar property box's discipline (sidebar.rs `start_property_edit`): Enter submits,
    /// Esc cancels, the box takes focus, and nothing reaches the document until a commit
    /// writes through `CanvasTab::set_edge_label`. Opening it selects the edge; opening it
    /// while another popover is open commits that one first, and a card editor open is
    /// committed defensively (the board press that opens a popover already closed it).
    pub(super) fn canvas_open_edge_popover(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((label, colour)) = self.canvas.as_ref().and_then(|state| {
            state
                .doc
                .edges
                .iter()
                .find(|edge| edge.id == id)
                .map(|edge| {
                    (
                        edge.label.clone().unwrap_or_default(),
                        edge.color.clone().unwrap_or_default(),
                    )
                })
        }) else {
            return;
        };
        let already = self
            .canvas
            .as_ref()
            .and_then(|state| state.edge_edit.as_ref())
            .filter(|edit| edit.id == id)
            .map(|edit| edit.label_input.clone());
        if let Some(input) = already {
            input.update(cx, |b, cx| b.focus(window, cx));
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let label_input = cx.new(|cx| TextBox::new("Edge label", window, cx));
        label_input.update(cx, |b, cx| b.set_text(&label, cx));
        cx.subscribe(
            &label_input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.canvas_commit_edge_popover(cx),
                TextBoxEvent::Cancel => this.canvas_cancel_edge_popover(cx),
                _ => {}
            },
        )
        .detach();
        let hex_input = cx.new(|cx| TextBox::new("Edge colour", window, cx));
        hex_input.update(cx, |b, cx| b.set_text(&colour, cx));
        cx.subscribe(
            &hex_input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| {
                if matches!(event, TextBoxEvent::Submit) {
                    this.canvas_apply_edge_hex(cx);
                }
            },
        )
        .detach();
        // The label box takes focus on open (the sidebar precedent: focus before the
        // edit state is stored, as `start_property_edit` and the card editor do);
        // closing returns focus to the root through `canvas_refocus_root`, like the
        // card editor. The commits just above set that flag, though: clear it after
        // storing, or the next render would hand focus to the root and steal it
        // straight back from the box just focused.
        label_input.update(cx, |b, cx| b.focus(window, cx));
        if let Some(state) = self.canvas.as_mut() {
            state.selected = Some(CanvasSelection::Edge(id.to_string()));
            state.edge_edit = Some(CanvasEdgeEdit {
                id: id.to_string(),
                label_input: label_input.clone(),
                hex_input,
            });
        }
        self.canvas_refocus_root = false;
        self.log.event("canvas", &format!("edge editing {id}"));
        cx.notify();
    }

    /// Close the edge popover writing its label into its edge: one board undo step when the
    /// label changed, none when it did not (`set_edge_label`'s discipline, logged like the
    /// card editor's). Every commit-first path (board press, card press, another editor
    /// opening, toolbar actions, save, leaving the tab) comes through here. A no-op with no
    /// popover open.
    pub(super) fn canvas_commit_edge_popover(&mut self, cx: &mut Context<Self>) {
        // D338: the node-colour popover holds no pending edit, so every commit-first path
        // that comes here to commit the edge popover closes it too — the two floating
        // popovers never coexist, exactly like the card editor discipline.
        self.canvas_close_node_popover(cx);
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(edit) = state.edge_edit.take() else {
            return;
        };
        self.canvas_refocus_root = true;
        let text = edit.label_input.read(cx).text(cx);
        let changed = state.set_edge_label(&edit.id, &text);
        if changed {
            self.log
                .event("canvas", &format!("edge label updated {}", edit.id));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("edge label unchanged {}", edit.id));
            cx.notify();
        }
    }

    /// Close the edge popover discarding its label text (C3, Esc): the document is untouched
    /// and no undo step is taken — the sidebar box's Cancel, where Done/Enter commit.
    pub(super) fn canvas_cancel_edge_popover(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(edit) = state.edge_edit.take() else {
            return;
        };
        self.canvas_refocus_root = true;
        self.log
            .event("canvas", &format!("edge label cancelled {}", edit.id));
        cx.notify();
    }

    /// Apply the popover's hex box (C3): a spelling `parse_hex_color` accepts is stored
    /// exactly as typed (trimmed) as the edge's colour spec, one undo step; anything else
    /// changes nothing and logs the refusal — a mistyped colour must not silently become the
    /// default stroke.
    pub(super) fn canvas_apply_edge_hex(&mut self, cx: &mut Context<Self>) {
        let Some((id, text)) = self.canvas.as_ref().and_then(|state| {
            state
                .edge_edit
                .as_ref()
                .map(|edit| (edit.id.clone(), edit.hex_input.read(cx).text(cx)))
        }) else {
            return;
        };
        let spec = text.trim();
        if crate::themepref::parse_hex_color(spec).is_none() {
            self.log
                .event("canvas", &format!("edge colour rejected {id} {spec}"));
            cx.notify();
            return;
        }
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.set_edge_colour(&id, Some(spec)) {
            self.log
                .event("canvas", &format!("edge colour set {id} {spec}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("edge colour unchanged {id} {spec}"));
            cx.notify();
        }
    }

    /// A colour swatch in the popover (C3): `None` is Default (no spec, the accent stroke),
    /// `Some("1")`..`Some("6")` a preset. Commits immediately, one undo step; the popover
    /// stays open so the person can keep shaping the same edge.
    pub(super) fn canvas_set_edge_colour_choice(
        &mut self,
        spec: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .canvas
            .as_ref()
            .and_then(|state| state.edge_edit.as_ref().map(|edit| edit.id.clone()))
        else {
            return;
        };
        let shown = spec.unwrap_or("default");
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.set_edge_colour(&id, spec) {
            self.log
                .event("canvas", &format!("edge colour set {id} {shown}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("edge colour unchanged {id} {shown}"));
            cx.notify();
        }
    }

    /// An end toggle in the popover (C3): flip `fromEnd` (`at_start`) or `toEnd` between
    /// arrow and none, reading the current shape through the spec defaults (`from_shape` /
    /// `to_shape`), so a new edge's implicit arrow toggles off first. Commits immediately,
    /// one undo step; the popover stays open.
    pub(super) fn canvas_toggle_edge_end(&mut self, at_start: bool, cx: &mut Context<Self>) {
        let Some((id, arrow)) = self.canvas.as_ref().and_then(|state| {
            state
                .doc
                .edges
                .iter()
                .find(|edge| {
                    state
                        .edge_edit
                        .as_ref()
                        .is_some_and(|edit| edit.id == edge.id)
                })
                .map(|edge| {
                    let current = if at_start {
                        edge.from_shape() == &EdgeEnd::Arrow
                    } else {
                        edge.to_shape() == &EdgeEnd::Arrow
                    };
                    (edge.id.clone(), !current)
                })
        }) else {
            return;
        };
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.set_edge_end(&id, at_start, arrow) {
            self.log.event(
                "canvas",
                &format!(
                    "edge end {} {} {id}",
                    if at_start { "from" } else { "to" },
                    if arrow { "arrow" } else { "none" }
                ),
            );
            self.canvas_changed(cx);
        } else {
            cx.notify();
        }
    }

    /// Open the node-colour popover on the selected node (C6 colours, D338): the Canvas
    /// submenu row `menu.canvas_node_colour` (and its palette command). Guarded and
    /// commit-first exactly like the group-background rows (an open card editor and edge
    /// popover commit as their own steps first; a node popover holds no pending edit, so
    /// its close is part of that same commit path). With no node selected (or an edge
    /// selected) the popover never opens: `node colour set refused: no node is selected`.
    /// The hex box is prefilled with the node's current spec; swatches and a valid hex
    /// apply immediately, one undo step each, and the popover stays open for them. Focus
    /// before store, `canvas_refocus_root` cleared after — the D307 race discipline.
    pub(super) fn canvas_set_node_colour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "set node colour") {
            return;
        }
        let Some(id) = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_node().map(ToString::to_string))
        else {
            self.log
                .event("canvas", "node colour set refused: no node is selected");
            cx.notify();
            return;
        };
        if let Some(edit) = self
            .canvas
            .as_ref()
            .and_then(|state| state.node_edit.as_ref())
            .filter(|edit| edit.id == id)
        {
            let input = edit.hex_input.clone();
            input.update(cx, |b, cx| b.focus(window, cx));
            cx.notify();
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let spec = self
            .canvas
            .as_ref()
            .and_then(|state| {
                state
                    .doc
                    .nodes
                    .iter()
                    .find(|node| node.id() == id)
                    .and_then(|node| node.color().map(ToString::to_string))
            })
            .unwrap_or_default();
        let hex_input = cx.new(|cx| TextBox::new("Node colour", window, cx));
        hex_input.update(cx, |b, cx| b.set_text(&spec, cx));
        cx.subscribe(
            &hex_input,
            |this: &mut RootView, _source, event: &TextBoxEvent, cx| match event {
                TextBoxEvent::Submit => this.canvas_apply_node_hex(cx),
                TextBoxEvent::Cancel => this.canvas_cancel_node_popover(cx),
                _ => {}
            },
        )
        .detach();
        hex_input.update(cx, |b, cx| b.focus(window, cx));
        if let Some(state) = self.canvas.as_mut() {
            state.node_edit = Some(CanvasNodeEdit {
                id: id.clone(),
                hex_input,
            });
        }
        self.canvas_refocus_root = false;
        self.log
            .event("canvas", &format!("node colour editing {id}"));
        cx.notify();
    }

    /// Close the node-colour popover (D338): it holds no pending document edit (colours
    /// applied immediately), so closing only drops its state and hands focus back to the
    /// root — the editor-less half of `canvas_commit_edge_popover`, which calls this first
    /// so every commit-first path (board press, card press, editor opens, toolbar actions,
    /// save, leaving the tab) closes both popovers. A no-op with no popover open.
    pub(super) fn canvas_close_node_popover(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(edit) = state.node_edit.take() else {
            return;
        };
        self.canvas_refocus_root = true;
        self.log
            .event("canvas", &format!("node colour popover closed {}", edit.id));
        cx.notify();
    }

    /// Close the node-colour popover discarding its unapplied hex text (D338, Esc): the
    /// document is untouched (colours already picked stay — they applied immediately).
    pub(super) fn canvas_cancel_node_popover(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        let Some(edit) = state.node_edit.take() else {
            return;
        };
        self.canvas_refocus_root = true;
        self.log.event(
            "canvas",
            &format!("node colour popover cancelled {}", edit.id),
        );
        cx.notify();
    }

    /// Apply the node popover's hex box (D338): a spelling `parse_hex_color` accepts is
    /// stored exactly as typed (trimmed) as the node's colour spec, one undo step;
    /// anything else changes nothing and logs the refusal.
    pub(super) fn canvas_apply_node_hex(&mut self, cx: &mut Context<Self>) {
        let Some((id, text)) = self.canvas.as_ref().and_then(|state| {
            state
                .node_edit
                .as_ref()
                .map(|edit| (edit.id.clone(), edit.hex_input.read(cx).text(cx)))
        }) else {
            return;
        };
        let spec = text.trim();
        if crate::themepref::parse_hex_color(spec).is_none() {
            self.log
                .event("canvas", &format!("node colour rejected {id} {spec}"));
            cx.notify();
            return;
        }
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.set_node_colour(&id, Some(spec)) {
            self.log
                .event("canvas", &format!("node colour set {id} {spec}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("node colour unchanged {id} {spec}"));
            cx.notify();
        }
    }

    /// A colour swatch in the node popover (D338): `None` is Default (no spec, the kind
    /// border), `Some("1")`..`Some("6")` a preset. Commits immediately, one undo step; the
    /// popover stays open so the person can keep shaping the same node.
    pub(super) fn canvas_set_node_colour_choice(
        &mut self,
        spec: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .canvas
            .as_ref()
            .and_then(|state| state.node_edit.as_ref().map(|edit| edit.id.clone()))
        else {
            return;
        };
        let shown = spec.unwrap_or("default");
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.set_node_colour(&id, spec) {
            self.log
                .event("canvas", &format!("node colour set {id} {shown}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("node colour unchanged {id} {shown}"));
            cx.notify();
        }
    }

    /// Bring the selected node to the front of the board's array (C6 z-order, D338):
    /// guarded and commit-first like the other Canvas rows, one board undo step. With no
    /// node selected the command refuses with a logged reason. "Front" is topmost within
    /// the node's paint pass (groups still paint behind cards — C3).
    pub(super) fn canvas_bring_to_front(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "bring to front") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(id) = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_node().map(ToString::to_string))
        else {
            self.log
                .event("canvas", "bring to front refused: no node is selected");
            cx.notify();
            return;
        };
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.bring_to_front(&id) {
            self.log
                .event("canvas", &format!("node brought to front {id}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("bring to front unchanged {id}"));
            cx.notify();
        }
    }

    /// Send the selected node to the back of the board's array (C6 z-order, D338): the
    /// mirror of `canvas_bring_to_front`.
    pub(super) fn canvas_send_to_back(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "send to back") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some(id) = self
            .canvas
            .as_ref()
            .and_then(|state| state.selected_node().map(ToString::to_string))
        else {
            self.log
                .event("canvas", "send to back refused: no node is selected");
            cx.notify();
            return;
        };
        let Some(state) = self.canvas.as_mut() else {
            return;
        };
        if state.send_to_back(&id) {
            self.log.event("canvas", &format!("node sent to back {id}"));
            self.canvas_changed(cx);
        } else {
            self.log
                .event("canvas", &format!("send to back unchanged {id}"));
            cx.notify();
        }
    }

    /// Export the visible board as a PNG beside the board file (C6 export, D339; ticket
    /// §11): the Canvas menu row `menu.canvas_export_png`. Guarded and commit-first
    /// like the other Canvas rows, so open editor/popover content is in the document
    /// before the raster is built. The rasteriser is the pure `canvas_export_raster`
    /// (state.rs) at the measured client size; the file lands beside the `.canvas` with
    /// the diagram exports' `-2…` dedup and is never overwritten. Export is not a
    /// document change: no undo step, no dirty. Success logs `canvas   exported {path}`
    /// (the diagram wording); every refusal logs `canvas   export failed: {reason}` and
    /// leaves the board untouched.
    pub(super) fn canvas_export_png(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Canvas, "export PNG") {
            return;
        }
        self.canvas_close_card_editor(cx);
        self.canvas_commit_edge_popover(cx);
        let Some((board_path, doc, view, client_w, client_h)) = self.canvas.as_ref().map(|state| {
            (
                state.path.clone(),
                state.doc.clone(),
                state.view,
                state.client.get().2,
                state.client.get().3,
            )
        }) else {
            return;
        };
        let Some(board_path) = board_path else {
            self.log.event(
                "canvas",
                "export failed: the board has no file to export beside",
            );
            cx.notify();
            return;
        };
        let p = self.palette;
        let palette = CanvasExportPalette {
            background: p.background,
            surface: p.surface,
            border: p.border,
            border_subtle: p.border_subtle,
            text: p.text,
            muted: p.muted,
            accent: p.accent,
            presets: [p.error, p.warning, p.success, p.info, p.link, p.accent],
        };
        let Some(raster) = canvas_export_raster(
            &doc,
            &view,
            client_w,
            client_h,
            &palette,
            f32::from(self.metrics.text(1)),
        ) else {
            self.log.event(
                "canvas",
                "export failed: the board surface has not been measured",
            );
            cx.notify();
            return;
        };
        let png = regolith_markdown_media::encode_png(&raster);
        let board_abs = self.vault_root.join(board_path.as_str());
        let dir = board_abs.parent().map(|p| p.to_path_buf());
        let stem = board_abs
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Board".to_string());
        let Some(dir) = dir else {
            self.log
                .event("canvas", "export failed: the board has no folder");
            cx.notify();
            return;
        };
        match crate::durable::write_beside(&dir, &stem, "png", &png) {
            Ok(dest) => {
                self.log
                    .event("canvas", &format!("exported {}", dest.display()));
            }
            Err(error) => {
                self.log.event("canvas", &format!("export failed: {error}"));
            }
        }
        cx.notify();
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
            || state.edge_edit.is_some()
            || state.node_edit.is_some()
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
    /// beats both branches below), arm its drag, open the floating editor on a text card's
    /// double-click or on a group's double-click for its label (C6 groups, slice 1a), or open
    /// a file card's file on its double-click (C4, through `click_file`).
    /// Shared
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
        // An armed tree drag owns the pointer (its occluding layer normally keeps this press
        // from arriving at all): a card press must not select, drag or open under it (C4).
        if self.tree_drag.as_ref().is_some_and(|drag| drag.armed) {
            return;
        }
        // Space+left-drag pans even from a card (D4): it is not a select, a drag start or a
        // double-click, and it never commits an open editor (suppressed while one is open).
        if self.canvas_space_pan_press(ev, window, cx) {
            return;
        }
        let pointer = window_point(ev.position);
        // C6 groups (slice 1a): a press delivered to a group resolves to the topmost-drawn
        // group containing the point — paint order in the pane's groups pass is document
        // order, and `CanvasTab::topmost_group_at` is that order stated as the hit rule, so
        // a click inside nested groups selects (and drags, links from, or labels) the group
        // the eye sees on top, whichever sibling GPUI delivered the press to. Only a group
        // press resolves: a card inside a group paints above every group and keeps its own
        // press. Before the surface is measured there is no trustworthy board point, so the
        // delivered group stands. Everything below reads the resolved id.
        let resolved_press_id: String = match self.canvas.as_ref() {
            Some(state)
                if matches!(
                    state.doc.nodes.iter().find(|node| node.id() == press_id),
                    Some(CanvasNode::Group(_))
                ) =>
            {
                let (_, _, client_w, client_h) = state.client.get();
                if client_w <= 1.0 || client_h <= 1.0 {
                    press_id.to_string()
                } else {
                    let (board_x, board_y) = state.board_point(pointer.0, pointer.1);
                    state
                        .topmost_group_at(board_x, board_y)
                        .unwrap_or_else(|| press_id.to_string())
                }
            }
            _ => press_id.to_string(),
        };
        let press_id = resolved_press_id.as_str();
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
        // A press on any card is outside the edge popover too (C3): its label commits first,
        // exactly as another card's editor does, then this press selects as usual.
        if self
            .canvas
            .as_ref()
            .is_some_and(|state| state.edge_edit.is_some() || state.node_edit.is_some())
        {
            self.canvas_commit_edge_popover(cx);
        }
        let mut open_editor = false;
        let mut open_file: Option<String> = None;
        let mut open_url: Option<String> = None;
        let mut locate_card: Option<String> = None;
        if let Some(state) = self.canvas.as_mut() {
            // The SE resize handle (slice 3), tested before the selection moves: it answers
            // only for the already-selected card, so the selecting press itself can never
            // resize, and a handle press beats the double-click editor below and the drag.
            // Inactive while a link is pending or this card's editor is open (D6; the panel
            // occludes its own card anyway) — `resize_handle_hit` carries those guards. An
            // open editor on ANOTHER card was committed above, as for every press.
            let resize_press = state.resize_handle_hit(press_id, pointer);
            state.selected = Some(CanvasSelection::Node(press_id.to_string()));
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
            } else if ev.click_count == 2
                && matches!(
                    state.doc.nodes.iter().find(|node| node.id() == press_id),
                    Some(CanvasNode::Group(_))
                )
            {
                // C6 groups (slice 1a): a group's double-click opens the same floating
                // editor on its label (the resolved topmost group, above) — the SE handle
                // above keeps its priority, and the armed drag from the first click clears,
                // exactly as the text editor branch does. `canvas_open_card_editor` loads
                // the label and its close commits through `set_group_label`.
                state.drag = None;
                open_editor = true;
            } else if ev.click_count == 2
                && let Some(CanvasNode::File(card)) =
                    state.doc.nodes.iter().find(|node| node.id() == press_id)
            {
                // C4 (ticket §7, ruling 8): a file card's double-click opens its file through
                // the tree's own `click_file` dispatch below — the SE handle above keeps its
                // priority, and the armed drag from the first click clears, exactly as the
                // text editor branch does. C6 broken cards (D340): a broken card's
                // double-click locates instead — `click_file` on a missing file is
                // extension-dependent accident (error tabs, silent returns), while the
                // card's own hint line names this remedy.
                state.drag = None;
                open_file = Some(card.file.clone());
                if canvas_file_broken(&self.files, &card.file) {
                    locate_card = Some(press_id.to_string());
                }
            } else if ev.click_count == 2
                && let Some(CanvasNode::Link(card)) =
                    state.doc.nodes.iter().find(|node| node.id() == press_id)
            {
                // C6 link cards (D337, ticket Q5): a link card's double-click opens its
                // address through the same policy as note and face links
                // (`follow_link_url`, D336) — the SE handle above keeps its priority and
                // the armed drag from the first click clears, exactly as the file branch
                // does. A stored address from elsewhere is classified at click time, so a
                // refused scheme never reaches the OS opener from here either.
                state.drag = None;
                open_url = Some(card.url.clone());
            } else if drag_ok {
                state.begin_drag(press_id, pointer);
            }
        }
        if open_editor {
            self.canvas_open_card_editor(press_id, window, cx);
        }
        if let Some(path) = open_file {
            if let Some(card_id) = &locate_card {
                // C6 broken cards (D340): locate, not open — the picker refusal-logs if
                // the card stopped being a broken file card since the press.
                self.canvas_locate_file(card_id, window, cx);
            } else {
                // The dispatch the tree uses, with the tree click's own log line: another
                // card's editor and the edge popover already committed at the top of this
                // press, and `click_file`'s own routes commit again through
                // `leave_active_tab` where they switch tabs.
                self.log.event("click", &format!("file {path}"));
                self.click_file(&path, window, cx);
            }
        }
        if let Some(url) = open_url {
            // The shared link policy (D336): another card's editor and the edge popover
            // already committed at the top of this press, exactly as the face-press route
            // guarantees for its own `follow_link_url` call.
            self.follow_link_url(&url, cx);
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
        // A face press is a card press for popover purposes (C3): an open edge popover's label
        // commits first, as `canvas_card_press` does for its own presses.
        if self
            .canvas
            .as_ref()
            .is_some_and(|state| state.edge_edit.is_some() || state.node_edit.is_some())
        {
            self.canvas_commit_edge_popover(cx);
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
            Some(PresentationHit::Tag(tag)) => {
                cx.stop_propagation();
                self.log
                    .event("canvas", &format!("card face followed tag {tag}"));
                self.follow_tag(tag, cx);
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
                    // C5a: the board embed provider at depth 1, so a card face showing an
                    // embed line draws its miniature in the card. Presentation mode drops
                    // the overlay's occlude and `presentation_hit_at` reports the embed
                    // rect as `Block`, so a press there stays inert (no card press, no
                    // link follow) — the miniature is read-only. Miniature cards are plain
                    // labels (no faces inside a miniature), so this cannot nest past
                    // depth 1 today; the depth-3 cap in the tick is the backstop
                    // (`window/embed.rs`).
                    self.install_canvas_embed_provider(
                        &editor,
                        super::embed::EmbedHost::Face(id.clone()),
                        1,
                        cx,
                    );
                    // D353 (slice 8): inline images in a card face draw as in a note.
                    self.install_editor_image_provider(
                        &editor,
                        super::embed::EmbedHost::Face(id.clone()),
                        cx,
                    );
                    self.install_math_provider(
                        &editor,
                        super::embed::EmbedHost::Face(id.clone()),
                        cx,
                    );
                    self.install_code_colors(&editor, cx);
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
        // C6 groups, slice 1b: the ready background pictures the groups pass below draws,
        // asked for before any element is built — each key is made once while in flight and
        // failures are not retried until the file changes (the tree thumbnails' discipline,
        // `window/group_background.rs`), so the node loop only reads what is ready. A group
        // with no picture here draws exactly its plain fill. Taken before the `state` borrow
        // below, as the faces sync is, because asking may spawn a decode.
        let mut group_pictures: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
        {
            let sources: Vec<(String, String)> = self
                .canvas
                .as_ref()
                .map(|state| group_background_sources(&state.doc))
                .unwrap_or_default();
            for (id, path) in sources {
                if let Some(bytes) = self.group_background_picture(&path, cx) {
                    group_pictures.insert(id, bytes);
                }
            }
        }
        let state = self.canvas.as_ref().expect("checked above");
        let nodes = state.doc.nodes.clone();
        let edges = state.doc.edges.clone();
        let selected = state.selected.clone();
        let hovered_edge = state.hovered_edge.clone();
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
        // C6 groups (slice 1a): a group label edit reuses this panel but hides the formatting
        // bar below — a plain one-line label has nothing to format, and the bar's transforms
        // target Markdown text.
        let editing_is_group_label = state.editing.as_ref().is_some_and(|edit| {
            matches!(
                nodes.iter().find(|node| node.id() == edit.id),
                Some(CanvasNode::Group(_))
            )
        });
        // The board's pan and zoom (pan/zoom slice 1): every board coordinate below goes
        // through this one transform — `screen = board * scale + pan` — replacing the
        // 1:1 shift hack that used to lift negative-coordinate boards into view. A
        // restored or fitted view already accounts for negative boards (D1/D2); the
        // identity view is only what the very first, unmeasured frame draws.
        let view = state.view;
        // The edges to draw, kept whole (C3): endpoints in board pixels from the state's one
        // endpoint rule (`edge_endpoint_board` — a named side's midpoint, the centre for
        // none/unknown sides, an unknown node's raw-frame centre), then through the view.
        // Colour resolves here from the palette tokens (presets 1 error, 2 warning,
        // 3 success, 4 info, 5 link, 6 accent; no spec is the accent); a selected or hovered
        // edge paints in the accent whatever its own colour (thicker, in the paint below).
        // An edge whose endpoint node is gone entirely is dropped, as before; one to an
        // unknown node now ends at that node's placeholder centre instead of vanishing.
        let presets = [p.error, p.warning, p.success, p.info, p.link, p.accent];
        let edge_lines: Vec<CanvasEdgeLine> = edges
            .iter()
            .filter_map(|edge| {
                let (bx1, by1) =
                    state.edge_endpoint_board(&edge.from_node, edge.from_side.as_ref())?;
                let (bx2, by2) = state.edge_endpoint_board(&edge.to_node, edge.to_side.as_ref())?;
                let (x1, y1) = view.to_screen(bx1, by1);
                let (x2, y2) = view.to_screen(bx2, by2);
                let is_selected =
                    selected.as_ref().and_then(CanvasSelection::edge_id) == Some(edge.id.as_str());
                let is_hovered = hovered_edge.as_deref() == Some(edge.id.as_str());
                let colour = if is_selected || is_hovered {
                    p.accent
                } else {
                    canvas_colour_rgb(edge.color.as_deref(), p.accent, presets)
                };
                Some(CanvasEdgeLine {
                    x1,
                    y1,
                    x2,
                    y2,
                    colour,
                    label: crate::oneline::one_line(edge.label.as_deref().unwrap_or("")),
                    from_arrow: edge.from_shape() == &EdgeEnd::Arrow,
                    to_arrow: edge.to_shape() == &EdgeEnd::Arrow,
                    selected: is_selected,
                    hovered: is_hovered,
                })
            })
            .collect();
        // The link preview segment (C3 gap #12), if a link is pending and the pointer tracked.
        let link_preview = state.link_preview_segment();
        // The wheel guard's rects for this frame (D3): the faced cards and the open
        // panel, in board-local screen pixels. GPUI's own scroll listeners do not stop
        // propagation, so a wheel over a face reaches this board's handler too — the
        // ruling in `canvas_wheel_action` is what keeps the board still there.
        let faced_rects = state.faced_card_rects();
        let panel_rect = state.editing_panel_rect();
        let edge_popover_rect = state.edge_popover_rect();
        let mut board = div()
            .id("canvas-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(rgb(p.background))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                // An armed tree drag owns the pointer until its release (the occluding drag
                // layer normally intercepts these moves first): no pan, drag, link preview or
                // hover may move under it (C4).
                if this.tree_drag.as_ref().is_some_and(|drag| drag.armed) {
                    return;
                }
                let pointer = window_point(ev.position);
                if let Some(state) = this.canvas.as_mut() {
                    // A pan in progress owns the move (middle or space segment); a card
                    // drag never runs under one, and vice versa (the presses that start
                    // each are exclusive, see `canvas_space_pan_press`). A resize owns the
                    // move over a drag likewise: the handle press armed it instead of a drag.
                    if state.pan_to(pointer) || state.resize_to(pointer) || state.drag_to(pointer) {
                        cx.notify();
                        return;
                    }
                    // While a link is pending the move tracks the pointer for the preview
                    // segment (C3), in board-local screen pixels like the hit tests' point.
                    if state.link_from.is_some() {
                        let (origin_x, origin_y, _, _) = state.client.get();
                        let local = (pointer.0 - origin_x, pointer.1 - origin_y);
                        if state.link_pointer != Some(local) {
                            state.link_pointer = Some(local);
                            cx.notify();
                        }
                        return;
                    }
                    // Otherwise the move is hover (C3): the edge under the pointer, if any,
                    // repaints lit — the graph hover's shape. Pan/resize/drag/link above
                    // already claimed every other move, so hover never fights a gesture.
                    let hit = state.edge_at(pointer);
                    if state.hovered_edge != hit {
                        state.hovered_edge = hit;
                        cx.notify();
                    }
                }
            }))
            // Leaving the board clears the hover (and the link preview's far end) with it:
            // neither may outlive the pointer that placed it (C3).
            .on_mouse_exit(cx.listener(|this, _: &gpui::MouseExitEvent, _window, cx| {
                if let Some(state) = this.canvas.as_mut() {
                    let mut changed = false;
                    if state.hovered_edge.take().is_some() {
                        changed = true;
                    }
                    if state.link_from.is_some() && state.link_pointer.take().is_some() {
                        changed = true;
                    }
                    if changed {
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
                    let over_panel = panel_rect
                        .is_some_and(|rect| screen_rect_contains(rect, local.0, local.1))
                        || edge_popover_rect
                            .is_some_and(|rect| screen_rect_contains(rect, local.0, local.1));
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
            // C3: this handler is also where a press that missed every card lands, so it is
            // where an edge under the press is selected (single) or opened (double) — cards
            // keep their priority by stopping propagation in their own handler first.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    // Space+left-drag pans from empty board too (D4), and must not commit
                    // the editor or arm the double-click below.
                    if this.canvas_space_pan_press(ev, window, cx) {
                        return;
                    }
                    // A press outside the open card editor's panel commits and closes it (§2.2);
                    // the press that closes it does not also add a card or select an edge.
                    let was_editing = this
                        .canvas
                        .as_ref()
                        .is_some_and(|state| state.editing.is_some());
                    if was_editing {
                        this.canvas_close_card_editor(cx);
                        this.focus.focus(window, cx);
                        return;
                    }
                    // A press elsewhere commits an open edge popover's label first (C3), then
                    // this same press acts — the card-press commit-first pattern.
                    if this
                        .canvas
                        .as_ref()
                        .is_some_and(|state| state.edge_edit.is_some() || state.node_edit.is_some())
                    {
                        this.canvas_commit_edge_popover(cx);
                    }
                    // Edge hit, suppressed while a link is pending: the pending link's card
                    // presses keep their meaning, and the preview owns the pointer meanwhile.
                    let hit = this.canvas.as_ref().and_then(|state| {
                        if state.link_from.is_some() {
                            None
                        } else {
                            state.edge_at(window_point(ev.position))
                        }
                    });
                    if ev.click_count == 2 {
                        if let Some(edge_id) = hit {
                            // Stop the board guard first, as every card press does
                            // (`canvas_card_press`): without it the press bubbles on after
                            // the popover took focus and the label box never keeps it
                            // (measured 2026-12-11: typing lands nowhere).
                            cx.stop_propagation();
                            if let Some(state) = this.canvas.as_mut() {
                                state.selected = Some(CanvasSelection::Edge(edge_id.clone()));
                            }
                            this.canvas_open_edge_popover(&edge_id, window, cx);
                            return;
                        }
                        this.log.event("canvas", "double-click on the board");
                        this.canvas_add_card(cx);
                        return;
                    }
                    match hit {
                        Some(edge_id) => {
                            if let Some(state) = this.canvas.as_mut() {
                                state.selected = Some(CanvasSelection::Edge(edge_id.clone()));
                            }
                            this.log
                                .event("canvas", &format!("edge selected {edge_id}"));
                            cx.notify();
                        }
                        None => {
                            // A press hitting neither card nor edge clears an *edge*
                            // selection only; a node selection survives an empty-board press
                            // exactly as it always has.
                            if this.canvas.as_mut().is_some_and(|state| {
                                let was_edge =
                                    matches!(&state.selected, Some(CanvasSelection::Edge(_)));
                                if was_edge {
                                    state.selected = None;
                                }
                                was_edge
                            }) {
                                cx.notify();
                            }
                        }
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
        // C3 z-order: group fills first, then the edge layer, then the non-group cards —
        // file order preserved within each pass. A group is a labelled rectangle behind its
        // cards (ticket §8), so no group fill may hide an edge or an endpoint again; cards
        // still paint above every edge end. (This changes one old behaviour deliberately: a
        // group after a card in the file used to paint *over* that card; behind-all is the
        // ticket reading, recorded in the C3 report.)
        let mut group_cards: Vec<AnyElement> = Vec::new();
        let mut other_cards: Vec<AnyElement> = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            if let CanvasNode::Unknown(_value) = node {
                // The one unknown frame and label (`canvas_node_frame`/`canvas_unknown_label`,
                // C5a): shared with the embed miniature, so both draw the same placeholder.
                let rect = canvas_node_frame(node).unwrap_or_else(|| {
                    CanvasRect::new(0, 0, CANVAS_CARD_WIDTH, CANVAS_CARD_HEIGHT)
                });
                let label = canvas_unknown_label(node);
                // A neutral placeholder kept on save: it is never turned into editable data.
                // D338: a raw `"color"` this build did not interpret still tints its border
                // (read-only — the popover never opens on an unknown node).
                let raw_tint = match node {
                    CanvasNode::Unknown(value) => value
                        .get("color")
                        .and_then(|c| c.as_str())
                        .map(|spec| canvas_colour_rgb(Some(spec), p.border_subtle, presets)),
                    _ => None,
                };
                let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
                let (width, height) =
                    view.size(rect.width.max(60) as f32, rect.height.max(30) as f32);
                other_cards.push(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .p_2()
                        .border_1()
                        .border_color(rgb(raw_tint.unwrap_or(p.border_subtle)))
                        .bg(rgb(p.surface))
                        .text_size(TypeRole::Caption.size(&self.metrics) * view.scale_or_one())
                        .text_color(rgb(p.muted))
                        .overflow_hidden()
                        .child(label)
                        .into_any_element(),
                );
                continue;
            }
            let Some(rect) = node.rect() else {
                continue;
            };
            let id = node.id().to_string();
            let chosen = selected.as_ref().and_then(CanvasSelection::node_id) == Some(id.as_str());
            let source = link_from.as_deref() == Some(id.as_str());
            // The one label rule (`canvas_node_label`, C5a): shared with the embed miniature.
            // Every framed kind drags and resizes now (D6, slice 3), so `drag_ok` is true for
            // every node reaching here; text opens the floating editor on a double-click and a
            // file card opens its file (C4, in `canvas_card_press`, which re-reads the node
            // kind). Unknown nodes were drawn above and never reach here.
            let (label, is_group) = canvas_node_label(node);
            let drag_ok = true;
            let is_text = matches!(node, CanvasNode::Text(_));
            // C6 broken file cards (D340; ticket §8): a file card whose path names no
            // vault file draws its full old path in the error colour with a locate hint
            // under it (below), instead of today's healthy basename. Broken-only layout:
            // healthy cards keep their exact current drawing.
            let broken_path = match node {
                CanvasNode::File(card) if canvas_file_broken(&self.files, &card.file) => {
                    Some(card.file.clone())
                }
                _ => None,
            };
            let broken = broken_path.is_some();
            let label = broken_path.unwrap_or(label);
            // D338 tint precedence, with D340's broken error inserted: link-source link tint >
            // selected accent > broken error > the node's own colour spec (through the
            // palette presets, kind border as fallback) > the kind border. Text/file/link
            // cards tint their border only; a group also mixes its fill toward its colour
            // (below, only when a spec is present).
            let kind_border = if is_group { p.border_subtle } else { p.border };
            let node_tint = node
                .color()
                .map(|spec| canvas_colour_rgb(Some(spec), kind_border, presets));
            let border = if source {
                p.link
            } else if chosen {
                p.accent
            } else if broken {
                p.error
            } else if let Some(tint) = node_tint {
                tint
            } else {
                kind_border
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
            // C6 groups, slice 1b: this group's ready background picture elements, fitted
            // per its style (`group_background_fit`) into the screen box just computed —
            // built here, before the card's press closure takes `press_id`, and added to the
            // card below ahead of its label, so the picture sits behind the label and the
            // cards the groups pass paints under. No ready picture (not decoded yet, failed,
            // ineligible) means no elements and exactly today's plain group fill.
            let background_elements: Vec<AnyElement> = if is_group {
                let fit = match node {
                    CanvasNode::Group(group) => {
                        group_background_fit(group.background_style.as_ref())
                    }
                    _ => GroupBackgroundFit::Cover,
                };
                group_pictures
                    .get(&press_id)
                    .map(|bytes| {
                        group_background_elements(bytes, fit, width, height, view.scale_or_one())
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut card = div()
                .id(("canvas-card", index))
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .p_2()
                .border_1()
                .border_color(rgb(border))
                .bg(rgb(if is_group {
                    match node_tint {
                        // D338: a coloured group's fill mixes halfway toward its colour;
                        // uncoloured groups keep the plain fill exactly.
                        Some(tint) => mix(tint, mix(p.background, p.surface, 0.5), 0.5),
                        None => mix(p.background, p.surface, 0.5),
                    }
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
                .text_color(rgb(if is_group {
                    p.muted
                } else if broken {
                    p.error
                } else {
                    p.text
                }))
                .when(is_group, |card| card.flex().items_start().justify_start())
                .overflow_hidden()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.canvas_card_press(&press_id, ev, is_text, drag_ok, window, cx);
                    }),
                );
            // The background (slice 1b) ahead of the label/face below: absolute elements,
            // out of the group's flex flow, so the label keeps its top-left place over them.
            // D343 label wash (§3): a group that actually drew a picture gets its label on
            // a translucent theme chip, so muted caption text stays legible over bright
            // photos. Conditional on a ready picture — pictureless groups draw exactly
            // as before (no golden impact).
            let has_picture = !background_elements.is_empty();
            for element in background_elements {
                card = card.child(element);
            }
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
            } else if broken {
                // D340: the full old path (the label above) with the locate hint under it;
                // a broken card is never a text card, so no face ever reaches here.
                card.child(
                    div().flex().flex_col().child(label).child(
                        div()
                            .text_size(TypeRole::Caption.size(&self.metrics) * view.scale_or_one())
                            .child(self.msg("canvas.file_missing")),
                    ),
                )
            } else if is_group && has_picture {
                card.child(
                    div()
                        .bg(with_alpha(p.background, 0.7))
                        .px(px(4.))
                        .py(px(2.))
                        .child(label),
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
                        .border_1()
                        .border_color(rgb(p.accent))
                        .bg(rgb(p.surface))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, _| {}),
                );
            }
            if is_group {
                group_cards.push(card.into_any_element());
            } else {
                other_cards.push(card.into_any_element());
            }
        }
        for group in group_cards {
            board = board.child(group);
        }
        // The edge layer (C3): above the group fills, below the cards. Strokes are board
        // units (D8): 2 board px normally, 3 hovered, 4 selected — at 100 % the normal
        // stroke is today's px(2.) exactly. Arrowheads (both ends, gated on the spec shapes
        // with their defaults) are `diagramtab::arrowhead` at 8 board px, tips at the
        // endpoints: a sided endpoint sits on its card's border, so the head falls outside
        // the card and stays visible over the layer beneath; no shortening, recorded.
        // Labels paint in the same closure at the segment midpoint — GPUI text from a paint
        // closure is `window.text_system().shape_line` + `ShapedLine::paint` (the editor
        // element's own precedent), centred by measuring the shaped width, on a board-
        // coloured pad so the line does not strike through the glyphs. The link preview
        // (gap #12) is one more segment in the accent, from the pending source's facing
        // side to the tracked pointer.
        if !edge_lines.is_empty() || link_preview.is_some() {
            let label_size = TypeRole::Caption.size(&self.metrics) * view.scale_or_one();
            let board_bg = p.background;
            let accent = p.accent;
            board = board.child(
                canvas(
                    |_bounds, _window, _cx| (),
                    move |bounds, _state, window, cx| {
                        let scale = view.scale_or_one();
                        let at = |x: f32, y: f32| {
                            point(bounds.origin.x + px(x), bounds.origin.y + px(y))
                        };
                        for line in &edge_lines {
                            let width = if line.selected {
                                4.0
                            } else if line.hovered {
                                3.0
                            } else {
                                2.0
                            };
                            let mut path =
                                PathBuilder::stroke(px(canvas_edge_screen_stroke(width, scale)));
                            path.move_to(at(line.x1, line.y1));
                            path.line_to(at(line.x2, line.y2));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(line.colour));
                            }
                            let head_size = canvas_edge_screen_head(scale);
                            if line.to_arrow
                                && let Some(tri) = crate::diagramtab::arrowhead(
                                    (line.x1, line.y1),
                                    (line.x2, line.y2),
                                    head_size,
                                )
                            {
                                let mut head = PathBuilder::fill();
                                head.move_to(at(tri[0].0, tri[0].1));
                                head.line_to(at(tri[1].0, tri[1].1));
                                head.line_to(at(tri[2].0, tri[2].1));
                                head.close();
                                if let Ok(head) = head.build() {
                                    window.paint_path(head, rgb(line.colour));
                                }
                            }
                            if line.from_arrow
                                && let Some(tri) = crate::diagramtab::arrowhead(
                                    (line.x2, line.y2),
                                    (line.x1, line.y1),
                                    head_size,
                                )
                            {
                                let mut head = PathBuilder::fill();
                                head.move_to(at(tri[0].0, tri[0].1));
                                head.line_to(at(tri[1].0, tri[1].1));
                                head.line_to(at(tri[2].0, tri[2].1));
                                head.close();
                                if let Ok(head) = head.build() {
                                    window.paint_path(head, rgb(line.colour));
                                }
                            }
                            if !line.label.is_empty() {
                                let font = window.text_style().font();
                                let run = gpui::TextRun {
                                    len: line.label.len(),
                                    font,
                                    color: rgb(line.colour).into(),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                };
                                let shaped = window.text_system().shape_line(
                                    line.label.clone().into(),
                                    label_size,
                                    &[run],
                                    None,
                                );
                                let mid = ((line.x1 + line.x2) / 2.0, (line.y1 + line.y2) / 2.0);
                                let pad_w = shaped.width() + px(8.0);
                                let pad_h = label_size + px(4.0);
                                window.paint_quad(gpui::fill(
                                    Bounds::new(
                                        point(
                                            bounds.origin.x + px(mid.0) - pad_w * 0.5,
                                            bounds.origin.y + px(mid.1) - pad_h * 0.5,
                                        ),
                                        size(pad_w, pad_h),
                                    ),
                                    rgb(board_bg),
                                ));
                                let _ = shaped.paint(
                                    point(
                                        bounds.origin.x + px(mid.0) - shaped.width() * 0.5,
                                        bounds.origin.y + px(mid.1) - label_size * 0.5,
                                    ),
                                    label_size * 1.25,
                                    gpui::TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        }
                        if let Some((x1, y1, x2, y2)) = link_preview {
                            let mut path =
                                PathBuilder::stroke(px(canvas_edge_screen_stroke(2.0, scale)));
                            path.move_to(at(x1, y1));
                            path.line_to(at(x2, y2));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(accent));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        for card in other_cards {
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
                    // Hidden for a group label edit (`is_group_label`, C6 slice 1a): the
                    // own-width room below still sizes the bar when it shows for a text card.
                    .children(self.formatting_bar_for(
                        &editor,
                        !editing_is_group_label,
                        (panel_w - 16.0 - 40.0).max(0.0),
                        true,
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
        // The floating edge popover (C3): a one-line label box over the edge's midpoint,
        // clamped on-surface like the card panel, with the colour swatches (Default + presets
        // 1–6 as palette fills), a hex box with its Apply button, the two end toggles and
        // Done. Label commits on Enter/Done/outside press; Esc cancels; colour and ends commit
        // immediately, one undo step each, and the popover stays open for them. Chrome like
        // the card panel: it occludes the board, and a press inside never reaches it.
        if let Some(edit) = state.edge_edit.as_ref()
            && let Some(mid) = state.edge_midpoint_screen(&edit.id)
        {
            let doc_edge = edges.iter().find(|edge| edge.id == edit.id);
            let current_spec = doc_edge.and_then(|edge| edge.color.clone());
            let from_arrow_now = doc_edge.is_some_and(|edge| edge.from_shape() == &EdgeEnd::Arrow);
            let to_arrow_now = doc_edge.is_some_and(|edge| edge.to_shape() == &EdgeEnd::Arrow);
            let (_, _, client_w, client_h) = state.client.get();
            let (origin_x, origin_y) = canvas_popover_origin(mid.0, mid.1, client_w, client_h);
            let fills = [
                p.surface, p.error, p.warning, p.success, p.info, p.link, p.accent,
            ];
            let mut swatches = div().flex().flex_row().items_center().gap(px(6.));
            for (index, fill) in fills.iter().enumerate() {
                let spec: Option<String> = if index == 0 {
                    None
                } else {
                    Some(index.to_string())
                };
                let is_current = match &spec {
                    None => current_spec.is_none(),
                    Some(s) => current_spec.as_deref() == Some(s.as_str()),
                };
                let click_spec = spec.clone();
                let aria = if index == 0 {
                    self.msg("canvas.edge_colour_default")
                } else {
                    index.to_string()
                };
                swatches = swatches.child(
                    div()
                        .id(("canvas-edge-colour", index))
                        .flex_none()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded(self.metrics.radius())
                        .border_1()
                        .border_color(rgb(if is_current {
                            p.accent
                        } else {
                            p.border_strong
                        }))
                        .bg(rgb(*fill))
                        .cursor_pointer()
                        .aria_label(aria)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                                this.canvas_set_edge_colour_choice(click_spec.as_deref(), cx);
                            }),
                        ),
                );
            }
            board =
                board.child(
                    div()
                        .id("canvas-edge-popover")
                        .occlude()
                        .capture_any_mouse_down(
                            cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                        )
                        .absolute()
                        .left(px(origin_x))
                        .top(px(origin_y))
                        .w(px(CANVAS_EDGE_POPOVER_W))
                        .h(px(CANVAS_EDGE_POPOVER_H))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(8.))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .bg(rgb(p.surface))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex_none()
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .px(px(8.))
                                .border_1()
                                .border_color(rgb(p.border_subtle))
                                .bg(rgb(p.background))
                                .track_focus(&edit.label_input.read(cx).focus_handle(cx))
                                .focus(|s| s.border_color(rgb(p.focus)))
                                .child(edit.label_input.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(TypeRole::Caption.size(&self.metrics))
                                        .text_color(rgb(p.muted))
                                        .child(self.msg("canvas.edge_colour")),
                                )
                                .child(swatches),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .h(px(28.))
                                        .flex()
                                        .items_center()
                                        .px(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border_subtle))
                                        .bg(rgb(p.background))
                                        .track_focus(&edit.hex_input.read(cx).focus_handle(cx))
                                        .focus(|s| s.border_color(rgb(p.focus)))
                                        .child(edit.hex_input.clone()),
                                )
                                .child(self.button(
                                    "canvas-edge-hex-apply",
                                    Content::Label(self.msg("canvas.edge_hex_apply")),
                                    Variant::Secondary,
                                    Size::Sm,
                                    ButtonState::default(),
                                    act(|this, _window, cx| this.canvas_apply_edge_hex(cx)),
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(self.button(
                                    "canvas-edge-from-end",
                                    Content::Label(self.msg("canvas.edge_from_arrow")),
                                    Variant::Toggle,
                                    Size::Sm,
                                    ButtonState::on(from_arrow_now),
                                    act(|this, _window, cx| this.canvas_toggle_edge_end(true, cx)),
                                    cx,
                                ))
                                .child(self.button(
                                    "canvas-edge-to-end",
                                    Content::Label(self.msg("canvas.edge_to_arrow")),
                                    Variant::Toggle,
                                    Size::Sm,
                                    ButtonState::on(to_arrow_now),
                                    act(|this, _window, cx| this.canvas_toggle_edge_end(false, cx)),
                                    cx,
                                )),
                        )
                        .child(div().flex_none().flex().flex_row().justify_end().child(
                            self.button(
                                "canvas-edge-done",
                                Content::Label(self.msg("canvas.done")),
                                Variant::Secondary,
                                Size::Sm,
                                ButtonState::default(),
                                act(|this, _window, cx| this.canvas_commit_edge_popover(cx)),
                                cx,
                            ),
                        )),
                );
        }
        // The floating node-colour popover (D338): the edge popover's chrome without its
        // label box or end toggles — a colour-swatch row (Default + presets 1–6 as
        // palette fills), a hex box with its Apply button, and Done. Colours commit
        // immediately, one undo step each, and the popover stays open for them; Done/Esc
        // (and every commit-first path, via `canvas_commit_edge_popover`) close it. It
        // occludes the board, and a press inside never reaches it.
        if let Some(edit) = state.node_edit.as_ref()
            && let Some(centre) = state.node_screen_centre(&edit.id)
        {
            let current_spec = nodes
                .iter()
                .find(|node| node.id() == edit.id)
                .and_then(|node| node.color().map(ToString::to_string));
            let (_, _, client_w, client_h) = state.client.get();
            let (origin_x, origin_y) = canvas_popover_origin_sized(
                centre.0,
                centre.1,
                client_w,
                client_h,
                CANVAS_NODE_POPOVER_W,
                CANVAS_NODE_POPOVER_H,
            );
            let fills = [
                p.surface, p.error, p.warning, p.success, p.info, p.link, p.accent,
            ];
            let mut swatches = div().flex().flex_row().items_center().gap(px(6.));
            for (index, fill) in fills.iter().enumerate() {
                let spec: Option<String> = if index == 0 {
                    None
                } else {
                    Some(index.to_string())
                };
                let is_current = match &spec {
                    None => current_spec.is_none(),
                    Some(s) => current_spec.as_deref() == Some(s.as_str()),
                };
                let click_spec = spec.clone();
                let aria = if index == 0 {
                    self.msg("canvas.node_colour_default")
                } else {
                    index.to_string()
                };
                swatches = swatches.child(
                    div()
                        .id(("canvas-node-colour", index))
                        .flex_none()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded(self.metrics.radius())
                        .border_1()
                        .border_color(rgb(if is_current {
                            p.accent
                        } else {
                            p.border_strong
                        }))
                        .bg(rgb(*fill))
                        .cursor_pointer()
                        .aria_label(aria)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                                this.canvas_set_node_colour_choice(click_spec.as_deref(), cx);
                            }),
                        ),
                );
            }
            board =
                board.child(
                    div()
                        .id("canvas-node-popover")
                        .occlude()
                        .capture_any_mouse_down(
                            cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                        )
                        .absolute()
                        .left(px(origin_x))
                        .top(px(origin_y))
                        .w(px(CANVAS_NODE_POPOVER_W))
                        .h(px(CANVAS_NODE_POPOVER_H))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(8.))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .bg(rgb(p.surface))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(TypeRole::Caption.size(&self.metrics))
                                        .text_color(rgb(p.muted))
                                        .child(self.msg("canvas.node_colour")),
                                )
                                .child(swatches),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .h(px(28.))
                                        .flex()
                                        .items_center()
                                        .px(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border_subtle))
                                        .bg(rgb(p.background))
                                        .track_focus(&edit.hex_input.read(cx).focus_handle(cx))
                                        .focus(|s| s.border_color(rgb(p.focus)))
                                        .child(edit.hex_input.clone()),
                                )
                                .child(self.button(
                                    "canvas-node-hex-apply",
                                    Content::Label(self.msg("canvas.node_hex_apply")),
                                    Variant::Secondary,
                                    Size::Sm,
                                    ButtonState::default(),
                                    act(|this, _window, cx| this.canvas_apply_node_hex(cx)),
                                    cx,
                                )),
                        )
                        .child(div().flex_none().flex().flex_row().justify_end().child(
                            self.button(
                                "canvas-node-done",
                                Content::Label(self.msg("canvas.done")),
                                Variant::Secondary,
                                Size::Sm,
                                ButtonState::default(),
                                act(|this, _window, cx| this.canvas_close_node_popover(cx)),
                                cx,
                            ),
                        )),
                );
        }
        // The canvas controls live in the shared two-row formatting bar
        // (`canvas_toolbar_groups`); the pane itself draws only the board.
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(board)
            .into_any_element()
    }
}
