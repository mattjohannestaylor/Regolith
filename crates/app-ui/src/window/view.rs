//! How the whole window is drawn: the frame and every surface it composes into one root element.
//!
//! The render reads the view's state and calls the pane methods in the sibling modules; it is a
//! separate module so the frame file stays about behaviour rather than layout.

use super::*;

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu_open = self.open_menu.is_some()
            || self.context_menu.is_some()
            || self.file_menu.is_some()
            || self.pdf_tool_menu.is_some();
        self.hover
            .borrow_mut()
            .menu_is_open(menu_open, Instant::now());
        // A card editor closed since the last frame: hand keyboard focus back to the
        // root here, the first place a `&Window` is available (see `canvas_refocus_root`).
        if self.canvas_refocus_root {
            self.canvas_refocus_root = false;
            self.focus.focus(window, cx);
        }
        if self.base_refocus_root {
            self.base_refocus_root = false;
            self.focus.focus(window, cx);
        }
        if self.drawio_refocus_root {
            self.drawio_refocus_root = false;
            self.focus.focus(window, cx);
        }
        if let Some(scroll) = self.place_scroll.take() {
            self.follow_caret = false;
            self.scroll().set_offset(point(px(0.), px(-scroll)));
        }
        if self.follow_caret && matches!(self.tab().view, TabView::Note | TabView::Loose) {
            self.follow_caret = false;
            // The editor learns the caret's place while it paints this frame.
            cx.on_next_frame(window, |this, window, cx| this.show_caret(window, cx));
        }
        // C4: cancelling the creation prompt hands focus back to the tab it sat over (its note
        // editor, or the root on a non-note tab) on the first frame that can focus.
        if self.canvas_create_refocus {
            self.canvas_create_refocus = false;
            if matches!(self.tab().view, TabView::Note | TabView::Loose) {
                let editor = self.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        }
        // C6 link cards (D337): cancelling the link prompt hands focus back the same way.
        if self.canvas_link_create_refocus {
            self.canvas_link_create_refocus = false;
            if matches!(self.tab().view, TabView::Note | TabView::Loose) {
                let editor = self.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        }
        // D357: closing the find bar hands focus back to the note editor on the first frame
        // that can focus (the box held it; unmounting it strands the keyboard otherwise).
        if self.note_find_refocus {
            self.note_find_refocus = false;
            if matches!(self.tab().view, TabView::Note | TabView::Loose) {
                let editor = self.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        }
        if self.save_as_refocus {
            self.save_as_refocus = false;
            if matches!(self.tab().view, TabView::Note | TabView::Loose) {
                let editor = self.editor();
                editor.update(cx, |ed, cx| ed.focus(window, cx));
            } else {
                self.focus.focus(window, cx);
            }
        }
        // C4 (D307 belt): a just-opened creation prompt whose box did not keep the focus it was
        // given in the click that opened it (the menu-row unmount race) is refocused once here,
        // the first post-open frame. A box already focused is left alone.
        if self
            .canvas_create
            .as_ref()
            .is_some_and(|state| state.focus_pending)
        {
            let input = self
                .canvas_create
                .as_mut()
                .map(|state| {
                    state.focus_pending = false;
                    state.input.clone()
                })
                .expect("checked above");
            if !input.read(cx).is_focused(window, cx) {
                input.update(cx, |b, cx| b.focus(window, cx));
            }
        }
        // The new-folder box, the same way.
        if let Some(input) = self
            .folder_create
            .as_mut()
            .and_then(|state| std::mem::take(&mut state.focus_pending).then(|| state.input.clone()))
            && !input.read(cx).is_focused(window, cx)
        {
            input.update(cx, |b, cx| b.focus(window, cx));
        }
        // C6 link cards (D337 belt): the just-opened link prompt's box gets the same
        // one-frame refocus the creation prompt's box gets (the menu-row unmount race).
        if self
            .canvas_link_create
            .as_ref()
            .is_some_and(|state| state.focus_pending)
        {
            let input = self
                .canvas_link_create
                .as_mut()
                .map(|state| {
                    state.focus_pending = false;
                    state.input.clone()
                })
                .expect("checked above");
            if !input.read(cx).is_focused(window, cx) {
                input.update(cx, |b, cx| b.focus(window, cx));
            }
        }
        if let Some(state) = self.rename.as_mut()
            && std::mem::take(&mut state.focus_pending)
        {
            let input = state.input.clone();
            if !input.read(cx).is_focused(window, cx) {
                input.update(cx, |b, cx| b.focus(window, cx));
            }
        }
        if let Some(state) = self.save_as.as_mut()
            && std::mem::take(&mut state.focus_pending)
        {
            let input = state.input.clone();
            if !input.read(cx).is_focused(window, cx) {
                input.update(cx, |b, cx| b.focus(window, cx));
            }
        }
        if let Some(state) = self.prompt.as_mut()
            && std::mem::take(&mut state.focus_pending)
        {
            state.focus.focus(window, cx);
        }
        // D251: with no vault (or during Switch vault) the window is the picker, nothing else.
        if self.picker_active() {
            return self.picker_root(window, cx);
        }
        let frame_started = Instant::now();
        self.device_scale = window.scale_factor().max(0.1);
        self.code_inks.set(codecolors::inks(&self.palette));
        let input_wait = self
            .input_at
            .take()
            .map(|at| frame_started.saturating_duration_since(at));
        let frame = self.perf.begin(frame_started);
        self.refresh_link_candidates(cx);
        // A new frame: the blocks the editor asks for in it are the ones on the page now.
        self.blocks.borrow_mut().next_frame();
        self.perform_block_actions(window, cx);
        // Choices made in a text box or a link click are finished here, where the window is available.
        for deferred in std::mem::take(&mut self.deferred) {
            match deferred {
                Deferred::OpenNote(path, _) if !is_note_path(path.as_str()) => {
                    self.click_file(path.as_str(), window, cx);
                }
                Deferred::OpenNote(path, offset) => {
                    self.open_note(&path, cx);
                    if let Some(offset) = offset {
                        self.jump_after_open(offset, window, cx);
                    }
                    // The list that chose the note had the keyboard; the note takes it (U73).
                    if self.tab().view == TabView::Note {
                        let editor = self.editor();
                        editor.update(cx, |ed, cx| ed.focus(window, cx));
                    }
                }
                Deferred::OpenAnchor(path, anchor) => self.open_anchor(&path, &anchor, window, cx),
                Deferred::OpenTag(tag) => self.open_tag_panel(&tag, window, cx),
                Deferred::OpenForeignNote { path } => self.open_foreign_note(path, window, cx),
                Deferred::Command(id) => self.run_palette_command(&id, window, cx),
                Deferred::Overlay(kind) => self.open_overlay(kind, window, cx),
                Deferred::InsertFile(path) => {
                    self.log
                        .event("insert", &format!("link to {}", path.as_str()));
                    self.insert_editor_text(&format!("![[{}]]", path.as_str()), cx);
                    self.note_find_refocus = true;
                }
                Deferred::Formula => self.open_formula(window, cx),
                Deferred::FormulaAt(editor, range, latex, block) => {
                    self.formula_dialog(editor, range, Some((latex, block)), window, cx);
                }
                Deferred::OpenFile(path) => self.click_file(path.as_str(), window, cx),
                // C4: a picked file card (centre placement) and the just-created board
                // (file-backed open), drained here beside `OpenFile` where the window is.
                Deferred::AddCanvasFile(path) => self.canvas_add_file_card_chosen(&path, cx),
                // C6 groups, slice 1b: a picked group background (cover) beside the picked
                // file card, drained where the window is for the same reason.
                Deferred::SetGroupBackground { group, path } => {
                    self.canvas_set_group_background_chosen(&group, &path, cx)
                }
                // C6 broken cards (D340): a located file for a broken card, drained beside
                // the picked group background where the window is for the same reason.
                Deferred::LocateCanvasFile { card, path } => {
                    self.canvas_locate_file_chosen(&card, &path, cx)
                }
                Deferred::OpenCreatedCanvas(path) => self.open_canvas_file(&path, window, cx),
            }
        }
        let p = self.palette;
        let (caret, note_len, line_no, col_no) = {
            let ed = self.editor().read(cx);
            let text = ed.text();
            let caret = ed.cursor();
            let before = text.get(..caret.min(text.len())).unwrap_or("");
            let line_no = before.bytes().filter(|b| *b == b'\n').count() + 1;
            let col_no = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            (caret, text.len(), line_no, col_no)
        };
        // The headings are a pure function of the note's text: parse once per document version, not
        // once per frame. A frame that only redraws (hover, resize, tooltip) never rescans the note (D220).
        let outline_key = self.tab().open.as_ref().map(|o| (o.doc, o.version));
        if self.outline_cache.as_ref().map(|(key, _)| *key) != Some(outline_key) {
            let text = self.editor().read(cx).text().to_string();
            let headings = outline_key
                .and_then(|(doc, _)| self.snapshot_headings(doc))
                .unwrap_or_else(|| scan(&text).headings);
            let outline = build_outline(&headings, text.len());
            self.outline_cache = Some((outline_key, outline));
        }
        let outline_rows = {
            let outline = &self
                .outline_cache
                .as_ref()
                .expect("the outline was just built")
                .1;
            outline_rows_up_to(outline, &self.collapsed, caret, self.outline_max_level)
        };
        let outline_has_headings = self
            .outline_cache
            .as_ref()
            .is_some_and(|(_, outline)| !outline.nodes.is_empty());
        let tree_rows = self.cached_tree_rows();
        // D188: build elements only for the rows in the sidebar viewport. A 66k-file vault used to
        // create 66k GPUI elements every frame, which stalled maximize for seconds. Exact-height
        // rows and same-height spacers keep the scrollbar and every offset identical to the full list.
        // 30 px at UI scale 1 is the height the rows had with `.py(px(2.))` and the default text
        // style; the row height and this pitch are the same value, scaled together, so the
        // virtualized offsets stay exact at any UI scale (and unchanged at scale 1, where the
        // real-window assertions click at fixed row coordinates, D188).
        let tree_row_h = 30.0 * self.metrics.ui_scale;
        let std::ops::Range {
            start: first,
            end: last,
        } = rows_in_view(
            f32::from(-self.tree_scroll.offset().y),
            f32::from(self.tree_scroll.bounds().size.height),
            tree_row_h,
            tree_rows.len(),
        );
        let before_px = first as f32 * tree_row_h;
        let after_px = (tree_rows.len() - last) as f32 * tree_row_h;
        // REQ-IMG-5: the pictures the visible file rows draw, asked for before any element is
        // built (each key is made once while in flight, and failures are not retried until the
        // file changes), so the row closure below only reads what is ready. A row with no
        // picture here draws exactly as it always has. The pitch above does not move.
        let mut tree_pictures: HashMap<usize, Arc<Vec<u8>>> = HashMap::new();
        for (j, row) in tree_rows[first..last].iter().enumerate() {
            if matches!(row.kind, RowKind::File)
                && let Some(bytes) = self.tree_thumbnail(&row.path, cx)
            {
                tree_pictures.insert(first + j, bytes);
            }
        }
        // D257: the OS title bar carries the note and the vault; the unsaved state is the tab's dot.
        let window_title = match self.open_ref() {
            Some(open) => format!(
                "{} \u{2014} {} \u{2014} {}",
                open.path.file_name(),
                self.vault_name(),
                self.msg("brand.name")
            ),
            None => format!("{} \u{2014} {}", self.vault_name(), self.msg("brand.name")),
        };
        if self.last_window_title.borrow().as_str() != window_title {
            window.set_window_title(&window_title);
            *self.last_window_title.borrow_mut() = window_title;
        }

        let viewport_width = f32::from(window.viewport_size().width);
        let files_px = self.panel_px(PanelSide::Files, viewport_width);
        let outline_px = self.panel_px(PanelSide::Outline, viewport_width);

        let tree_scroll = self.tree_scroll.clone();
        let files_collapse: AnyElement = self
            .button(
                "files-pane-collapse",
                Content::Icon("chevron-left"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("pane.files.collapse")),
                act(|this, _window, cx| this.collapse_pane(PanelSide::Files, cx)),
                cx,
            )
            .into_any_element();
        let files_sort: AnyElement = self
            .button(
                "files-sort",
                Content::Icon("sort-asc"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("files.sort")),
                act(|this, window, cx| {
                    this.log.event("click", "files sort");
                    this.open_sort_menu(window.mouse_position(), cx)
                }),
                cx,
            )
            .into_any_element();
        let files_new_note: AnyElement = self
            .button(
                "files-new-note",
                Content::Icon("file-plus"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("menu.new_note")),
                act(|this, window, cx| {
                    this.log.event("click", "files new note");
                    this.new_note(window, cx)
                }),
                cx,
            )
            .into_any_element();
        let files_new_folder: AnyElement = self
            .button(
                "files-new-folder",
                Content::Icon("folder-plus"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("menu.new_folder")),
                act(|this, window, cx| {
                    this.log.event("click", "files new folder");
                    this.new_folder(window, cx)
                }),
                cx,
            )
            .into_any_element();
        let sidebar = if self.files_collapsed {
            self.panel_rail(PanelSide::Files, cx)
        } else {
            div()
                .id("files-pane")
                .w(px(files_px))
                .h_full()
                .flex_none()
                .border_r_1()
                .border_color(rgb(p.border_subtle))
                .bg(rgb(p.surface))
                .flex()
                .flex_col()
                // D257: the vault's name moved to the top row; this panel is "FILES" again.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                        if this.session_id.is_some() {
                            this.open_folder_menu("", ev.position, cx);
                        }
                    }),
                )
                .child(self.panel_header(
                    &self.msg("sidebar.files"),
                    vec![files_sort, files_new_note, files_new_folder, files_collapse],
                ))
                // The header stays while the rows under it scroll (U44).
                .child(
                    div()
                        .id("files-tree")
                        .flex_1()
                        .min_h(px(0.))
                        .track_scroll(&tree_scroll)
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .child(div().h(px(before_px)).flex_none())
                        .children(tree_rows[first..last].iter().enumerate().map(|(j, row)| {
                            let i = first + j;
                            let indent = px((8. + 14. * row.depth as f32) * self.metrics.ui_scale);
                            let path = row.path.clone();
                            let selected_file = matches!(row.kind, RowKind::File)
                                && self
                                    .open_ref()
                                    .is_some_and(|o| o.path.as_str() == path.as_str());
                            let line = self
                                .selected_look(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .pl(indent)
                                        .h(px(tree_row_h))
                                        .flex_none(),
                                    selected_file,
                                )
                                .text_size(TypeRole::Row.size(&self.metrics))
                                .on_mouse_down(MouseButton::Right, {
                                    let path = path.clone();
                                    let folder = matches!(row.kind, RowKind::Folder { .. });
                                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                                        // The row under the pointer answers, not the panel behind it.
                                        cx.stop_propagation();
                                        if folder {
                                            this.open_folder_menu(&path, ev.position, cx);
                                        } else {
                                            this.open_file_menu(&path, ev.position, cx);
                                        }
                                    })
                                });
                            match &row.kind {
                                RowKind::Folder { expanded, .. } => {
                                    let chev_path = path.clone();
                                    let name_path = path.clone();
                                    let folder_name = row.name.clone();
                                    let chevron_label = if *expanded {
                                        self.msgf("tree.collapse", &[("name", &folder_name)])
                                    } else {
                                        self.msgf("tree.expand", &[("name", &folder_name)])
                                    };
                                    line.child(self.disclosure(
                                        ("tree-chevron", i),
                                        *expanded,
                                        true,
                                        chevron_label,
                                        act(move |this, _window, cx| {
                                            this.log
                                                .event("click", &format!("chevron {chev_path}"));
                                            this.tree.click_chevron(&chev_path);
                                            cx.notify();
                                        }),
                                        cx,
                                    ))
                                    .child(
                                        self.clickable(
                                            ("tree-folder", i),
                                            act(move |this, window, cx| {
                                                this.log
                                                    .event("click", &format!("folder {name_path}"));
                                                this.click_folder(&name_path, window, cx);
                                            }),
                                            cx,
                                        )
                                        .role(Role::TreeItem)
                                        .aria_label(folder_name.clone())
                                        .aria_level(row.depth + 1)
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .cursor_pointer()
                                        .child(folder_name),
                                    )
                                }
                                // The spacer is the disclosure's 22 px, so a file's name starts under a
                                // folder's name at the same depth instead of 6 px to its left.
                                RowKind::File => {
                                    // C4 (ticket §7): a file row is also a drag source onto the canvas
                                    // board. The press records the pending drag (path and basename
                                    // captured here, so a virtualized row unmounting mid-drag strands
                                    // nothing) and the click stays the row's own below the 8 px
                                    // threshold — `tree_file_clicked` sorts the two out at release.
                                    // Folder rows above get no press: they never arm a drag.
                                    let drag_path = path.clone();
                                    let drag_name = row.name.clone();
                                    // The spacer's slot, filled with the picture when one is ready
                                    // (REQ-IMG-5): the same 22 px at UI scale, name text untouched.
                                    let slot: AnyElement = match tree_pictures.get(&i) {
                                        Some(bytes) => div()
                                            .w(px(22. * self.metrics.ui_scale))
                                            .h(px(22. * self.metrics.ui_scale))
                                            .mr(px(6. * self.metrics.ui_scale))
                                            .flex_none()
                                            .child(
                                                img(Arc::new(Image::from_bytes(
                                                    ImageFormat::Png,
                                                    (**bytes).clone(),
                                                )))
                                                .w_full()
                                                .h_full()
                                                .object_fit(ObjectFit::Contain),
                                            )
                                            .into_any_element(),
                                        None => div()
                                            .w(px(22. * self.metrics.ui_scale))
                                            .into_any_element(),
                                    };
                                    line.child(slot).child(
                                        self.clickable(
                                            ("tree-file", i),
                                            act(move |this, window, cx| {
                                                this.tree_file_clicked(&path, window, cx);
                                            }),
                                            cx,
                                        )
                                        .role(Role::TreeItem)
                                        .aria_label(row.name.clone())
                                        .aria_level(row.depth + 1)
                                        .aria_selected(selected_file)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, ev: &MouseDownEvent, _window, _cx| {
                                                    this.tree_press(&drag_path, &drag_name, ev)
                                                },
                                            ),
                                        )
                                        .on_mouse_move(cx.listener(
                                            |this, ev: &MouseMoveEvent, _window, cx| {
                                                this.tree_drag_move(window_point(ev.position), cx)
                                            },
                                        ))
                                        .flex_1()
                                        .min_w(px(0.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .cursor_pointer()
                                        .text_color(rgb(p.text))
                                        .child(row.name.clone()),
                                    )
                                }
                            }
                        }))
                        .child(div().h(px(after_px)).flex_none()),
                )
                .child(self.vault_switcher(false, cx))
                .into_any_element()
        };

        let scroll = self.scroll();
        let tab_bar = self.tab_bar(window, cx);
        let center = div()
            .id("note-scroll")
            // The page is the note's: a press below or beside the text writes there. It used to take
            // the keyboard away, and what was typed next was lost (U72).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    let editor = this.editor();
                    if editor.update(cx, |ed, cx| ed.press_beside(ev.position, window, cx)) {
                        window.prevent_default();
                        this.log.event("click", "beside the text");
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    let editor = this.editor();
                    if editor.update(cx, |ed, cx| ed.menu_beside(ev.position, window, cx)) {
                        window.prevent_default();
                        this.log.event("click", "menu beside the text");
                    }
                }),
            )
            .track_scroll(&scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .child(
                self.takes_files(self.completion_keys(div(), cx), cx)
                    .max_w(px(NOTE_WIDTH_PX * self.metrics.ui_scale))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(16.))
                    // The note body keeps its own reading size; the chrome around it takes the
                    // theme's type scale (D233).
                    .text_size(TypeRole::Editor.size(&self.metrics))
                    // D253: the note text takes the chosen note font; the chrome stays CommitMono.
                    .font_family(self.prose_family.clone())
                    .when_some(self.font_fallbacks.clone(), |mut body, fallbacks| {
                        body.text_style().font_fallbacks = Some(fallbacks);
                        body
                    })
                    .text_color(rgb(p.text))
                    .child(self.editor()),
            );

        // D254 (VIS-5): the right column is 260 px on every tab, the graph and diagrams included.
        // D260: it is the sidebar; the outline rows are its Outline tab.
        // Only the rows in view are built, as in the file tree: a note with thousands of headings took half a
        // second for each key.
        let outline_row_h = 28. * self.metrics.ui_scale;
        let outline_unit = self.metrics.ui_scale;
        let outline_levels_h = if outline_has_headings {
            OUTLINE_LEVELS_PX * outline_unit
        } else {
            0.
        };
        let outline_total = outline_rows.len();
        let outline_current_row = outline_rows.iter().position(|row| row.current);
        let outline_was_current = self.outline_current;
        self.outline_follow(outline_current_row, outline_row_h);
        // `outline_follow` measures rows from the top of the scroll body; the level controls sit
        // above the rows, so re-centre a row it moved with that fixed header included.
        if outline_levels_h > 0.
            && self.outline_current != outline_was_current
            && let Some(row) = outline_current_row
        {
            let shown = f32::from(self.outline_scroll.bounds().size.height);
            if shown > 0. {
                let at = outline_levels_h + row as f32 * outline_row_h;
                let mut offset = self.outline_scroll.offset();
                let top = f32::from(-offset.y);
                if at < top || at + outline_row_h > top + shown {
                    offset.y = px(-(at - (shown - outline_row_h) / 2.).max(0.));
                    self.outline_scroll.set_offset(offset);
                }
            }
        }
        let outline_view = {
            let shown = f32::from(self.outline_scroll.bounds().size.height);
            rows_in_view(
                (f32::from(-self.outline_scroll.offset().y) - outline_levels_h).max(0.),
                // Not laid out yet: the window's height covers it.
                if shown > 0. {
                    shown
                } else {
                    f32::from(window.viewport_size().height)
                },
                outline_row_h,
                outline_total,
            )
        };
        let spacer = |rows: usize| {
            div()
                .flex_none()
                .h(px(rows as f32 * outline_row_h))
                .into_any_element()
        };
        // H1..H6: choose the deepest heading level the Outline lists. H6 (every heading) is the
        // default, so a note reads the same before any click; the active level is drawn as a toggle.
        let outline_levels: Option<AnyElement> = outline_has_headings.then(|| {
            let buttons: Vec<AnyElement> = (1..=6usize)
                .map(|level| {
                    let level_u8 = level as u8;
                    let active = self.outline_max_level == level_u8;
                    let level_text = level.to_string();
                    let hint = self.msgf("outline.max_level_hint", &[("level", &level_text)]);
                    self.button(
                        ("outline-level", level - 1),
                        Content::Label(format!("H{level}")),
                        Variant::Toggle,
                        Size::Sm,
                        ButtonState::on(active).tip(hint),
                        act(move |this, _window, cx| {
                            this.choose_outline_max_level(level_u8, cx)
                        }),
                        cx,
                    )
                    .flex_1()
                    .min_w(px(0.))
                    .px(px(2. * outline_unit))
                    .overflow_hidden()
                    .aria_toggled(gpui::Toggled::from(active))
                    .into_any_element()
                })
                .collect();
            div()
                .id("outline-levels")
                .h(px(outline_levels_h))
                .flex_none()
                .px(px(6. * outline_unit))
                .flex()
                .flex_row()
                .items_center()
                .gap(self.metrics.space(0))
                .border_b_1()
                .border_color(rgb(p.border_subtle))
                .children(buttons)
                .into_any_element()
        });
        let outline_row_elements: Vec<AnyElement> = if outline_rows.is_empty() {
            Vec::new()
        } else {
            outline_rows
                .into_iter()
                .enumerate()
                .skip(outline_view.start)
                .take(outline_view.len())
                .map(|(i, row)| {
                    let path = row.path.clone();
                    let fold_path = path.clone();
                    let offset = row.jump_to;
                    let heading = row.text.clone();
                    let note_path = self
                        .open_ref()
                        .map(|o| o.path.as_str().to_string())
                        .unwrap_or_default();
                    // Named before the row's right-click closure takes `heading`.
                    let chevron_label = if row.collapsed {
                        self.msgf("outline.expand", &[("heading", &heading)])
                    } else {
                        self.msgf("outline.collapse", &[("heading", &heading)])
                    };
                    let current = row.current;
                    let has_children = row.has_children;
                    let collapsed = row.collapsed;
                    self.selected_look(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_none()
                            .h(px(outline_row_h))
                            .pl(px((6. + 12. * row.depth as f32) * self.metrics.ui_scale))
                            .text_size(TypeRole::Row.size(&self.metrics)),
                        current,
                    )
                    .id(("outline-row", i))
                    .role(Role::TreeItem)
                    .aria_label(heading.clone())
                    .aria_level(row.depth + 1)
                    .aria_selected(current)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            this.log.event("menu", "outline right-click");
                            this.close_menu();
                            this.context_menu = Some(ContextMenuState {
                                x: ev.position.x.into(),
                                y: ev.position.y.into(),
                                target: ContextTarget {
                                    path: note_path.clone(),
                                    heading: heading.clone(),
                                    offset,
                                    row: fold_path.clone(),
                                },
                            });
                            cx.notify();
                        }),
                    )
                    .child(self.disclosure(
                        ("outline-chevron", i),
                        !collapsed,
                        has_children,
                        chevron_label,
                        act(move |this, _window, cx| {
                            this.log.event("click", &format!("outline fold {path:?}"));
                            toggle_collapsed(&mut this.collapsed, &path);
                            cx.notify();
                        }),
                        cx,
                    ))
                    .child(
                        self.clickable(
                            ("outline-text", i),
                            act(move |this, window, cx| {
                                this.log
                                    .event("click", &format!("outline jump to {offset}"));
                                // On a canvas tab this outline was built from the dormant
                                // tab editor: jumping would focus/scroll that invisible
                                // editor. Refuse it like a block Jump on a canvas tab.
                                if outline_jump_refused_on_canvas(
                                    this.tab().view == TabView::Canvas,
                                ) {
                                    this.log.event(
                                        "outline",
                                        "jump refused on a canvas tab: no note editor to jump in",
                                    );
                                    this.status =
                                        "The outline has no note to jump in on a canvas board"
                                            .to_string();
                                    cx.notify();
                                    return;
                                }
                                this.jump_to(offset, window, cx);
                            }),
                            cx,
                        )
                        .role(Role::Link)
                        .aria_label(row.text.clone())
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .cursor_pointer()
                        .child(row.text),
                    )
                    .into_any_element()
                })
                .collect()
        };
        let mut outline_children: Vec<AnyElement> = Vec::new();
        if let Some(levels) = outline_levels {
            outline_children.push(levels);
        }
        if outline_has_headings && outline_total == 0 {
            let level_text = self.outline_max_level.to_string();
            let text = self.msgf("outline.empty_filtered", &[("level", &level_text)]);
            outline_children.push(
                div()
                    .px(px(10. * outline_unit))
                    .py(px(6. * outline_unit))
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(text)
                    .into_any_element(),
            );
        } else if outline_total > 0 {
            outline_children.push(spacer(outline_view.start));
            outline_children.extend(outline_row_elements);
            outline_children.push(spacer(outline_total - outline_view.end));
        }
        // Owner, 2026-12-22 (D360): a page that has no note has no panel about one (D260 left it there, empty).
        let about_note = self.tab().view.has_note_panel();
        let outline_panel =
            about_note.then(|| self.sidebar_panel(outline_children, outline_px, cx));

        // D261: the status bar — 24 px, Caption role; this tab's message on the left, a dot and a word on a tab
        // that can be saved, the tab's context on the right.
        let status_text = self.status_message();
        let save_state = self.status_save_state();
        let caption = TypeRole::Caption.size(&self.metrics);
        let save_cell = save_state.map(|state| {
            use crate::statusbar::DotRole;
            let dot = match state.dot() {
                DotRole::Success => p.success,
                DotRole::Warning => p.warning,
                DotRole::Error => p.error,
            };
            let tip = match &state {
                crate::statusbar::SaveState::Failed(reason) => Some(reason.clone()),
                _ => None,
            };
            div()
                .id("status-save")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6. * self.metrics.ui_scale))
                .flex_none()
                .when_some(tip, |d, tip| {
                    let (hover, tip) = self.help_tip("status-save", tip, p);
                    d.on_hover(hover).tooltip(tip)
                })
                .child(
                    div()
                        .w(px(7. * self.metrics.ui_scale))
                        .h(px(7. * self.metrics.ui_scale))
                        .rounded_full()
                        .bg(rgb(dot))
                        .flex_none(),
                )
                .child(state.word())
        });
        let view = self.tab().view;
        // Every view is a tab: the tab strip stays visible and the centre shows the active tab's content
        // (owner order 2026-11-23, A1).
        let page: AnyElement = match view {
            TabView::Pdf => self.pdf_pane(window, cx),
            TabView::Graph => self.graph_pane(cx),
            TabView::History => self.history_pane(cx),
            TabView::Trash => self.trash_pane(cx),
            TabView::Attachment => self.attachment_pane(cx),
            TabView::Tags | TabView::Tasks | TabView::FrontmatterIndex => self.panel_pane(view, cx),
            TabView::Calendar => self.calendar_pane(cx),
            TabView::Todo => self.todo_pane(cx),
            TabView::Templates => self.templates_pane(cx),
            TabView::Canvas => self.canvas_pane(window, cx),
            TabView::ImageEditor => self.image_editor_pane(cx),
            TabView::Ocr => self.ocr_pane(cx),
            TabView::CrossVault => self.foreign_note_pane(cx),
            TabView::Loose => center.into_any_element(),
            TabView::Drawio => self.drawio_pane(window, cx),
            TabView::MermaidEditor | TabView::Excalidraw => self.diagram_pane(window, cx),
            TabView::Base => {
                let source_editor = if self
                    .base
                    .as_ref()
                    .is_some_and(|state| state.mode == crate::basetab::BaseMode::Source)
                {
                    Some(center.into_any_element())
                } else {
                    None
                };
                self.base_pane(window, source_editor, cx)
            }
            TabView::Start => self.start_pane(cx),
            TabView::Note => center.into_any_element(),
        };
        // Build the status bar after the page: the image editor updates its fit zoom while
        // building its pane, and the status bar must show the same zoom as the pane's own line
        // on the first frame, not the previous frame's value.
        let context = self.status_context(line_no, col_no, cx);
        let status_bar = div()
            .h(px(26. * self.metrics.ui_scale))
            .flex_none()
            .px(px(12. * self.metrics.ui_scale))
            .border_t_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.chrome))
            .text_size(caption)
            .text_color(rgb(p.muted))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12. * self.metrics.ui_scale))
            .children(save_cell)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(status_text),
            )
            .child(div().flex_none().child(context));
        let focused = {
            let d = div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(tab_bar)
                .children(self.conflict_bar(cx))
                .children(self.rename_bar(cx))
                .children(self.save_as_bar(cx))
                .children(self.folder_create_bar(cx))
                // C4: the creation prompt bar, the rename bar's mount and error-slot shape.
                .children(self.canvas_create_bar(cx))
                // C6 link cards (D337): the address prompt bar, same mount and shape.
                .children(self.canvas_link_create_bar(cx))
                .child(page);
            // D254 (VIS-5): long unbreakable content (a graph list row, a wide image, a long path)
            // must not widen the centre column; without a zero minimum it grew and pushed the right
            // panel off the window.
            d.min_w(px(0.)).into_any_element()
        };
        let middle = self.note_columns(window, focused, cx);
        let files_handle =
            (!self.files_collapsed).then(|| self.panel_handle(PanelSide::Files, files_px, cx));
        let outline_handle = (about_note && !self.outline_collapsed)
            .then(|| self.panel_handle(PanelSide::Outline, outline_px, cx));
        // D277: while a handle is dragged, a transparent layer over the row catches the moves above the editor.
        let drag_layer = self.panel_drag.map(|_| self.pane_drag_layer(cx));
        let root = div()
            .key_context("Root")
            .track_focus(&self.focus)
            // D234: every press is acknowledged in the log, in the capture phase so a child
            // that stops propagation (a graph node, a PDF page) cannot hide it. The real-window
            // harness waits for this line before it decides a click was lost.
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                this.note_press(ev);
            }))
            // C4: motion while a tree press is pending (the row's own move covers the first
            // pixels; this root move covers the crossing into the centre pane, where the
            // press element is no longer under the pointer). A no-op with no press pending,
            // and it never stops propagation, so board gestures are untouched.
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.tree_drag_move(window_point(ev.position), cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx);
                    this.finish_tree_drag(window_point(ev.position), cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx);
                    this.finish_tree_drag(window_point(ev.position), cx)
                }),
            )
            // While a note or a text box has the keyboard, Escape is bound to its own action and never reaches the
            // key listener below, so an open menu stayed open (0.5.5).
            .capture_action(cx.listener(
                |this, _: &regolith_markdown_editor_engine::Dismiss, _, cx| {
                    if this.escape_closes_menus(cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // D220: the wait from this key to the frame that shows it goes into the pacing record.
                this.input_at.set(Some(Instant::now()));
                let k = &ev.keystroke;
                let m = &k.modifiers;
                let shown = describe_key(
                    &k.key,
                    m.control,
                    m.alt,
                    m.platform,
                    m.function,
                    &k.unparse(),
                );
                this.log
                    .event("key", &format!("{shown} held {}", ev.is_held));
                if k.key.as_str() == "escape" && this.escape_closes_menus(cx) {
                    return;
                }
                // A question about losing text has the keyboard until it is answered (D360). Tab still
                // moves between its buttons, and Enter on a focused button presses that button.
                if this.prompt.is_some() {
                    match k.key.as_str() {
                        "escape" => {
                            this.run_prompt(PromptAction::Dismiss, window, cx);
                            cx.stop_propagation();
                        }
                        "enter"
                            if this
                                .prompt
                                .as_ref()
                                .is_some_and(|s| s.focus.is_focused(window)) =>
                        {
                            let first = this
                                .prompt
                                .as_ref()
                                .and_then(|s| s.buttons.first())
                                .map(|(_, _, action)| action.clone());
                            if let Some(action) = first {
                                this.run_prompt(action, window, cx);
                            }
                            cx.stop_propagation();
                        }
                        "tab" | "enter" | "space" => {}
                        _ => cx.stop_propagation(),
                    }
                    return;
                }
                // A locked PDF takes the keys for its password field (REQ-PDF-1). The keys are not logged.
                if this.pdf_is_locked() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.retry_pdf_password(cx),
                        "backspace" => {
                            if let Some(pane) = this.pdf.as_mut() {
                                pane.password.pop();
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(pane), Some(text)) =
                                (this.pdf.as_mut(), k.key_char.as_ref())
                            {
                                pane.password
                                    .extend(text.chars().filter(|c| !c.is_control()));
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
                // The formula editor has every key while it is open (`formula_key`).
                if this.formula.is_some() {
                    return;
                }
                // SET-6: the Settings popup owns the keyboard while it is up. The Custom font box
                // keeps the keys so a family name can be typed; Esc there closes the box only.
                if this.settings_open {
                    // A box takes the keys while it is typed in.
                    if this.settings_box_focused(window, cx) {
                        if k.key.as_str() == "escape" {
                            this.leave_settings_box(window, cx);
                            cx.stop_propagation();
                        }
                    } else {
                        let plain = !(m.control || m.platform || m.alt);
                        if k.key.as_str() == "escape" {
                            this.close_settings(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        if plain && matches!(k.key.as_str(), "up" | "down") {
                            this.settings_page = if k.key.as_str() == "up" {
                                this.settings_page.prev()
                            } else {
                                this.settings_page.next()
                            };
                            let name = this.msg(this.settings_page.label_key());
                            this.log.event("settings", &format!("page {name}"));
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        // Ctrl-alt-s re-runs OpenSettings, which logs "already open". Every other
                        // key would act on the note behind the modal.
                        if !(m.control && m.alt && k.key.as_str() == "s") {
                            this.log.event("settings", &format!("key ignored {shown}"));
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
                // Canvas space-drag (D4): remember space is down; board and card presses
                // consult the record (and their own guards) before treating a left press
                // as a pan. Recording only — nothing here stops propagation, so a space
                // typed into a focused field/editor is typed exactly as before. Placed
                // after the rename/locked-PDF/Settings owners above, whose early returns
                // keep their spaces out of the record.
                if k.key.as_str() == "space" && !(m.control || m.platform || m.alt) {
                    this.canvas_space_held = true;
                    this.canvas_space_last_down = Some(Instant::now());
                }
                if this.graph.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "right" | "down" => this.graph_step(1, cx),
                        "left" | "up" => this.graph_step(-1, cx),
                        "escape" => {
                            if let Some(g) = this.graph.as_mut() {
                                g.focus = None;
                            }
                            cx.notify();
                        }
                        "enter" => {
                            let focus = this.graph.as_ref().and_then(|g| g.focus.clone());
                            if let Some(id) = focus {
                                this.open_graph_node(&id, window, cx);
                            }
                        }
                        _ => {}
                    }
                }
                if this.tab().view == TabView::Templates
                    && this.focus.is_focused(window)
                    && !(m.control || m.platform || m.alt || m.shift)
                {
                    this.templates_key(k.key.as_str(), window, cx);
                }
                if this.tab().view == TabView::Drawio && this.focus.is_focused(window) {
                    let plain = !(m.control || m.platform || m.alt);
                    match k.key.as_str() {
                        "escape" if plain => {
                            if this.drawio_cancel_gesture() || this.drawio_cancel_editor(window, cx)
                            {
                                cx.notify();
                                cx.stop_propagation();
                                return;
                            }
                        }
                        "f2" | "enter" if plain && !m.shift => {
                            this.drawio_edit_selected_label(window, cx);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        "left" | "right" | "up" | "down" if plain => {
                            let step = if m.shift { 10.0 } else { 1.0 };
                            let (dx, dy) = match k.key.as_str() {
                                "left" => (-step, 0.0),
                                "right" => (step, 0.0),
                                "up" => (0.0, -step),
                                _ => (0.0, step),
                            };
                            this.drawio_nudge(dx, dy, cx);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        "e" if m.control || m.platform => {
                            this.drawio_open_style_editor(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if this.tab().view == TabView::Base && this.focus.is_focused(window) {
                    let base_input_focused = this
                        .base_search_input
                        .as_ref()
                        .is_some_and(|b| b.read(cx).is_focused(window, cx))
                        || this
                            .base_cell_input
                            .as_ref()
                            .is_some_and(|b| b.read(cx).is_focused(window, cx));
                    if !base_input_focused && !m.alt {
                        let ctrl = m.control || m.platform;
                        let action = this
                            .base
                            .as_mut()
                            .map(|state| state.handle_table_key(k.key.as_str(), ctrl, m.shift));
                        match action {
                            Some(crate::basetab::TableKeyAction::Moved) => {
                                cx.notify();
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::EditCell) => {
                                this.base_begin_cell_edit(window, cx);
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::ToggleCheckbox) => {
                                this.base_toggle_selected_checkbox(cx);
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::Copy) => {
                                this.base_edit_action(super::fileops::EditAction::Copy, window, cx);
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::Paste) => {
                                this.base_edit_action(
                                    super::fileops::EditAction::Paste,
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::OpenRow) => {
                                if let Some(row) = this
                                    .base
                                    .as_ref()
                                    .and_then(|state| state.selected_cell.map(|(row, _)| row))
                                {
                                    this.base_open_cell_row(row, window, cx);
                                }
                                cx.stop_propagation();
                                return;
                            }
                            Some(crate::basetab::TableKeyAction::None) | None => {}
                        }
                    }
                }
                // Esc during a tree drag cancels it (C4): nothing is placed, the status says
                // where to drop instead, and the release that follows cannot open the file.
                // The creation prompt owns Esc first while it is open (its box cancels there),
                // so this stands down until the prompt is gone.
                if k.key.as_str() == "escape"
                    && !(m.control || m.platform || m.alt)
                    && this.canvas_create.is_none()
                    && this.tree_drag.is_some()
                {
                    this.cancel_tree_drag(cx);
                    cx.notify();
                }
                // Esc during a canvas resize ends it keeping the previewed size (D12: Esc
                // commits, never reverts) — the same finish the mouse-up runs, log line and
                // save arming included, via the shared `canvas_finish_resize`. A resize and
                // a pan are never armed together, so this and the pan Esc below cannot both
                // fire on one press.
                if k.key.as_str() == "escape"
                    && !(m.control || m.platform || m.alt)
                    && this.canvas_finish_resize(cx)
                {
                    cx.notify();
                }
                // Esc during a canvas pan ends the pan keeping the panned view (D12:
                // Esc commits a preview, never reverts it) — the same finish the
                // mouse-up runs, log line included. It runs after the menu dismissal at
                // the top of this handler and the graph's own Esc above, and it touches
                // nothing else: an open card editor keeps its Esc job (its menus) and
                // stays open, as D297 settled.
                if k.key.as_str() == "escape"
                    && !(m.control || m.platform || m.alt)
                    && this.canvas.as_mut().is_some_and(CanvasTab::finish_pan)
                {
                    this.log.event("canvas", "panned");
                    cx.notify();
                }
            }))
            // The space release (D4): clears the held record, and ends a space pan still
            // in progress — unless a space keydown landed inside the repeat grace, which
            // marks this key-up as an Xwayland auto-repeat pair that escaped GPUI's
            // filter (measured flicker, D305); the mouse-up ends the pan then. A middle
            // pan is not ended here.
            .capture_key_up(cx.listener(|this, ev: &KeyUpEvent, _window, cx| {
                if ev.keystroke.key.as_str() == "space" {
                    this.canvas_space_held = false;
                    if !this.canvas_space_recent_down()
                        && this
                            .canvas
                            .as_mut()
                            .is_some_and(CanvasTab::finish_space_pan)
                    {
                        this.log.event("canvas", "panned");
                        cx.notify();
                    }
                }
            }))
            .on_action(cx.listener(|_this, _: &FocusNext, window, cx| {
                window.focus_next(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|_this, _: &FocusPrev, window, cx| {
                window.focus_prev(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _window, cx| {
                this.log.event("action", "SaveNote");
                // An open card editor commits first (§2.6): its text is not in the board document
                // yet, so the dirty check would otherwise strand it and save nothing. A no-op
                // off a canvas tab. An open edge popover's label commits the same way (C3).
                this.canvas_close_card_editor(cx);
                this.canvas_commit_edge_popover(cx);
                if this.tab().view == TabView::Drawio {
                    let _ = this.drawio_commit_editor(cx);
                }
                // A clean note is not written again: the same bytes would only touch its modification time (REQ-ED-3).
                if this.is_dirty() {
                    this.save(cx);
                } else {
                    this.log
                        .event("save", "nothing to save: the note has no changes");
                }
            }))
            // Ticket §19 Q9 (C2): undo and redo act on the tab in front of you. A note's or a text
            // box's own editor registers these keys after the window's (D139) and so keeps them; a
            // canvas tab has no editor in the tree, and the board's history is what the key reaches.
            // `canvas_undo_redo` guards itself, so every other surface is left as it was.
            .on_action(
                cx.listener(|this, _: &CanvasUndo, _window, cx| this.canvas_undo_redo(false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CanvasRedo, _window, cx| this.canvas_undo_redo(true, cx)),
            )
            // The Delete key (C3), bound contextless before the editor's keys beside canvas
            // undo: `canvas_delete_key` guards itself (canvas surface, no card editor or edge
            // popover open, root focused), so Delete elsewhere keeps deleting text.
            .on_action(
                cx.listener(|this, _: &CanvasDelete, window, cx| {
                    this.canvas_delete_key(window, cx)
                }),
            )
            // Keyboard zoom (D10): `ctrl+=`/`ctrl+-`/`ctrl+0`, bound contextless before the
            // editor's keys like canvas undo above. Each method guards itself
            // (`surface_ready` for the canvas surface, and no-op while a card editor is
            // open), so no other surface changes.
            .on_action(cx.listener(|this, _: &CanvasZoomIn, _window, cx| this.canvas_zoom_in(cx)))
            .on_action(cx.listener(|this, _: &CanvasZoomOut, _window, cx| this.canvas_zoom_out(cx)))
            .on_action(cx.listener(|this, _: &CanvasZoomFit, _window, cx| this.canvas_zoom_fit(cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| this.new_note(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .on_action(
                cx.listener(|this, _: &GoBack, window, cx| this.travel(Way::Back, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &GoForward, window, cx| {
                    this.travel(Way::Forward, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step_tab(1, window, cx)))
            .on_action(cx.listener(|this, tab: &ShowTab, window, cx| {
                this.show_tab_number(tab.0, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(-1, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.travel(Way::Back, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.travel(Way::Forward, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.split_active(SplitDirection::Horizontal, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.split_active(SplitDirection::Vertical, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchPane, window, cx| this.switch_pane(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSplit, window, cx| this.close_split(window, cx)))
            .on_action(
                cx.listener(|this, _: &NewWindow, _window, cx| this.open_new_window(None, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RenameNote, window, cx| this.begin_rename(window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenVaultHere, window, cx| {
                this.choose_vault(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenVaultNewWindow, window, cx| {
                this.choose_vault(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewVault, window, cx| this.create_vault(window, cx)))
            .on_action(cx.listener(|this, _: &CloseVault, window, cx| this.close_vault(window, cx)))
            .on_action(cx.listener(|this, _: &MoveTabToNewWindow, window, cx| {
                this.move_active_tab_to_new_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveTabToNextWindow, window, cx| {
                this.move_active_tab_to_next_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                this.reopen_closed_tab(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_active_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleEditorMode, _window, cx| {
                this.cycle_editor_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &FindInPdf, window, cx| {
                // D357: one chord, two finds — Find in PDF on a PDF tab, Find in Note elsewhere.
                if this.tab().view == TabView::Pdf {
                    this.pdf_toggle_find(window, cx);
                } else {
                    this.toggle_note_find(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ReplaceInNote, window, cx| {
                this.toggle_note_replace(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| {
                this.step_note_find(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| {
                this.step_note_find(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyPdfSelection, _window, cx| {
                this.copy_pdf_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &PrintNote, window, cx| {
                this.print_note(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| {
                this.open_overlay(OverlayKind::Search, window, cx);
            }))
            .on_action(cx.listener(|this, _: &QuickSwitch, window, cx| {
                this.open_overlay(OverlayKind::Switch, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.open_overlay(OverlayKind::Palette, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFormatting, _window, cx| {
                this.formatting_open = !this.formatting_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSlashMenu, window, cx| {
                this.open_overlay(OverlayKind::Slash, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenHistory, window, cx| {
                this.open_history_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &TrashNote, window, cx| {
                this.trash_active_note(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTrash, window, cx| {
                this.open_trash_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenBacklinks, window, cx| {
                // D260: Backlinks is a sidebar tab.
                let _ = window;
                this.set_sidebar_tab(sidebar::SidebarTab::Backlinks, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTags, window, cx| {
                // D260: Tags is a sidebar tab.
                let _ = window;
                this.set_sidebar_tab(sidebar::SidebarTab::Tags, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCanvas, window, cx| {
                this.new_canvas_file(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFrontmatterIndex, window, cx| {
                this.open_panel_tab(TabView::FrontmatterIndex, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTasks, window, cx| {
                this.open_panel_tab(TabView::Tasks, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenCalendar, window, cx| {
                this.open_panel_tab(TabView::Calendar, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTodo, window, cx| {
                this.open_panel_tab(TabView::Todo, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTemplates, window, cx| {
                this.open_templates_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenDailyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Daily);
            }))
            .on_action(cx.listener(|this, _: &OpenWeeklyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Weekly);
            }))
            .on_action(cx.listener(|this, _: &OpenMonthlyNote, window, cx| {
                this.open_dated_note(window, cx, DatedNote::Monthly);
            }))
            .on_action(cx.listener(|this, _: &OpenProperties, _window, cx| {
                // D260: Properties is a sidebar tab.
                this.set_sidebar_tab(sidebar::SidebarTab::Properties, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenMermaidEditor, window, cx| {
                this.open_diagram_tab(DiagramDoc::Mermaid, String::new(), None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenExcalidraw, window, cx| {
                this.open_diagram_tab(
                    DiagramDoc::Excalidraw,
                    example_excalidraw_scene(this.palette),
                    None,
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &OpenDrawio, window, cx| {
                this.open_drawio_example(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DrawioEditLabel, window, cx| {
                this.drawio_edit_selected_label(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DrawioStyle, window, cx| {
                this.drawio_open_style_editor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutCollapsed, _window, cx| {
                this.set_callout_default(true, cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutOpen, _window, cx| {
                this.set_callout_default(false, cx);
            }))
            .on_action(cx.listener(|this, _: &FormulaEditor, window, cx| {
                this.log.event("action", "FormulaEditor");
                this.open_formula(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowLocalGraph, window, cx| {
                this.log.event("action", "ShowLocalGraph");
                this.run_graph_command(window, cx);
            }))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            // D253 (VIS-1): CommitMono is the window's font; hand-built divs inherit it.
            .font_family(crate::fonts::BUNDLED_FONT_FAMILY)
            .font_weight(TypeRole::Row.weight(&self.metrics))
            .when_some(self.font_fallbacks.clone(), |mut root, fallbacks| {
                root.text_style().font_fallbacks = Some(fallbacks);
                root
            })
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(self.menu_bar(cx))
            .children(self.formatting_bar(window, cx))
            .child(
                div()
                    .id("pane-row")
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    // D277: the pane row is the coordinate space for the two absolutely positioned resize handles.
                    // The motion itself is caught by the drag layer, which must sit above the editor.
                    .relative()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_pane_drag(cx)),
                    )
                    // A release outside the window leaves no in-window mouse-up; end the drag there too.
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_pane_drag(cx)),
                    )
                    .child(sidebar)
                    .child(middle)
                    .children(outline_panel)
                    .children(files_handle)
                    .children(outline_handle)
                    .children(drag_layer),
            )
            .child(status_bar)
            // Last, so they paint above the panes (A2 menus, A3 context menu).
            .children(self.context_menu_overlay(window, cx))
            .children(self.file_menu_overlay(window, cx))
            .children(self.vault_menu_overlay(cx))
            .children(self.completion_overlay(window, cx))
            .children(self.overlay_layer(window, cx))
            // C4: the armed tree-drag layer (move/up capture plus the ghost label), above the
            // panes and the overlay, below only the Settings modal that always paints last.
            .children(self.canvas_tree_drag_layer(cx))
            .children(self.history_ask_card(cx))
            .children(self.formula_modal(cx))
            // SET-6: the Settings popup is the last surface, so nothing can paint over its card.
            .children(self.settings_modal(window, cx))
            // D360: a question about losing text is over everything else.
            .children(self.prompt_modal(cx));
        let build = frame_started.elapsed();
        let info = self.perf.end(frame, build, input_wait);
        self.record_frame(info, frame_started, note_len);
        if self
            .stress_until
            .is_some_and(|until| Instant::now() < until)
        {
            // Ask the platform for the next frame and repaint: a diagnostic run paints back to back
            // so the pacing summary reports the compositor's real present rate (D220).
            cx.notify();
            window.request_animation_frame();
        }
        root
    }
}

impl RootView {
    /// A collapsed side pane's rail (D277): the pane's fill and inner-edge border, a header row holding the
    /// button that brings it back at its stored width. The Files rail's button faces right, into the centre; the
    /// Outline rail's faces left.
    pub(super) fn panel_rail(&self, side: PanelSide, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let button = match side {
            PanelSide::Files => self.button(
                "files-pane-expand",
                Content::Icon("chevron-right"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("pane.files.expand")),
                act(|this, _window, cx| this.expand_pane(PanelSide::Files, cx)),
                cx,
            ),
            PanelSide::Outline => self.button(
                "sidebar-pane-expand",
                Content::Icon("chevron-left"),
                Variant::Icon,
                Size::Sm,
                ButtonState::default().tip(self.msg("pane.outline.expand")),
                act(|this, _window, cx| this.expand_pane(PanelSide::Outline, cx)),
                cx,
            ),
        };
        let rail = div()
            .id(match side {
                PanelSide::Files => "files-pane-rail",
                PanelSide::Outline => "sidebar-pane-rail",
            })
            .w(px(PANEL_RAIL_PX))
            .h_full()
            .flex_none()
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .h(px(HEADER_PX * self.metrics.ui_scale))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .bg(rgb(p.chrome))
                    .child(button),
            )
            // The vaults stay in reach with the panel folded away.
            .when(side == PanelSide::Files, |rail| {
                rail.child(div().flex_1())
                    .child(self.vault_switcher(true, cx))
            });
        let rail = match side {
            PanelSide::Files => rail.border_r_1(),
            PanelSide::Outline => rail.border_l_1(),
        };
        rail.border_color(rgb(p.border_subtle)).into_any_element()
    }

    /// A full-row transparent layer that exists only while a side pane's handle is dragged (D277). Motion must be
    /// caught above the note editor, which blocks mouse hit testing to its ancestors while the pointer is over it, so
    /// the row itself cannot receive the moves; this layer is drawn last and occludes what is under it.
    fn pane_drag_layer(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("pane-drag-layer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.drag_pane_width(ev, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_pane_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_pane_drag(cx)),
            )
            .into_any_element()
    }

    /// One side pane's resize handle (D277): a 1 px subtle line in a 6 px hit area on the pane's inner edge, the
    /// same control as the split divider. It is absolutely positioned inside the pane row, so it takes no width
    /// from the centre and every existing pane coordinate stays where it was.
    fn panel_handle(&self, side: PanelSide, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let line = || div().w(px(1.)).h_full().bg(rgb(p.border_subtle));
        match side {
            PanelSide::Files => div()
                .id("files-pane-handle")
                .absolute()
                .left(px(width - PANEL_HANDLE_PX))
                .top_0()
                .h_full()
                .w(px(PANEL_HANDLE_PX))
                .flex()
                .justify_center()
                .items_center()
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.start_panel_drag(PanelSide::Files, ev, window, cx);
                    }),
                )
                .child(line())
                .into_any_element(),
            PanelSide::Outline => div()
                .id("sidebar-pane-handle")
                .absolute()
                .right(px(width - PANEL_HANDLE_PX))
                .top_0()
                .h_full()
                .w(px(PANEL_HANDLE_PX))
                .flex()
                .justify_center()
                .items_center()
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.start_panel_drag(PanelSide::Outline, ev, window, cx);
                    }),
                )
                .child(line())
                .into_any_element(),
        }
    }

    /// One action of the start page: its button, with the key that does the same beside it.
    fn start_action(
        &self,
        id: &'static str,
        label: &str,
        menu_row: &str,
        variant: Variant,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = crate::shortcuts::menu_shortcut(menu_row).map(crate::shortcuts::display_key);
        div()
            .w(px(300. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(self.button(
                id,
                Content::Label(self.msg(label)),
                variant,
                Size::Sm,
                ButtonState::default(),
                on_click,
                cx,
            ))
            .children(key.map(|key| {
                div()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(self.palette.muted))
                    .child(key)
            }))
    }

    /// The start surface (TABS-1): shown when the last tab has closed. The tab strip has no row for
    /// the standing start tab, so this is the only content in the centre.
    pub(super) fn start_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .id("start-page")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(self.metrics.space(3))
            .child(
                div()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                    .text_color(rgb(p.text))
                    .child(self.msg("start.title")),
            )
            .child(
                div()
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.msg("start.hint")),
            )
            .child(self.start_action(
                "start-new-note",
                "start.new_note",
                "menu.new_note",
                Variant::Primary,
                act(|this, window, cx| {
                    this.log.event("start", "new note button");
                    this.new_note(window, cx);
                }),
                cx,
            ))
            .child(self.start_action(
                "start-open-note",
                "menu.quick_open",
                "menu.quick_open",
                Variant::Secondary,
                act(|this, window, cx| {
                    this.log.event("start", "open note button");
                    this.open_overlay(OverlayKind::Switch, window, cx);
                }),
                cx,
            ))
            .child(self.start_action(
                "start-today",
                "menu.daily_note",
                "menu.daily_note",
                Variant::Secondary,
                act(|this, window, cx| {
                    this.log.event("start", "today's note button");
                    this.open_dated_note(window, cx, DatedNote::Daily);
                }),
                cx,
            ))
            .child(self.start_action(
                "start-search",
                "menu.search",
                "menu.search",
                Variant::Secondary,
                act(|this, window, cx| {
                    this.log.event("start", "search button");
                    this.open_overlay(OverlayKind::Search, window, cx);
                }),
                cx,
            ))
            .into_any_element()
    }
}
