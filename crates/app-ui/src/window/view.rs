//! How the whole window is drawn: the frame and every surface it composes into one root element.
//!
//! The render reads the view's state and calls the pane methods in the sibling modules; it is a
//! separate module so the frame file stays about behaviour rather than layout.

use super::*;

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // D251: with no vault (or during Switch vault) the window is the picker, nothing else.
        if self.picker_active() {
            return self.picker_root(window, cx);
        }
        let frame_started = Instant::now();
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
                Deferred::OpenNote(path, offset) => {
                    self.open_note(&path, cx);
                    if let Some(offset) = offset {
                        self.jump_to(offset, window, cx);
                    }
                }
                Deferred::OpenForeignNote { path } => self.open_foreign_note(path, window, cx),
                Deferred::Command(id) => self.run_palette_command(&id, window, cx),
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
            let outline = build_outline(&scan(&text).headings, text.len());
            self.outline_cache = Some((outline_key, outline));
        }
        let outline_rows = {
            let outline = &self
                .outline_cache
                .as_ref()
                .expect("the outline was just built")
                .1;
            outline_rows(outline, &self.collapsed, caret)
        };
        let tree_rows = self.cached_tree_rows();
        // D188: build elements only for the rows in the sidebar viewport. A 66k-file vault used to
        // create 66k GPUI elements every frame, which stalled maximize for seconds. Exact-height
        // rows and same-height spacers keep the scrollbar and every offset identical to the full list.
        // 30 px is the height the rows had with `.py(px(2.))` and the default text style; keeping it
        // exact matters because the real-window assertions click at fixed row coordinates (D188).
        const TREE_ROW_H: f32 = 30.0;
        let viewport = self.tree_scroll.bounds();
        let top = (f32::from(-self.tree_scroll.offset().y) / TREE_ROW_H).max(0.0) as usize;
        let visible = (f32::from(viewport.size.height) / TREE_ROW_H).ceil() as usize;
        let overscan = 8usize;
        let first = top.saturating_sub(overscan);
        let last = (top + visible + overscan + 1).min(tree_rows.len());
        let before_px = first as f32 * TREE_ROW_H;
        let after_px = (tree_rows.len() - last) as f32 * TREE_ROW_H;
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

        let tree_scroll = self.tree_scroll.clone();
        let sidebar = div()
            .id("sidebar")
            .w(px(SIDE_PANEL_PX))
            .h_full()
            .flex_none()
            .track_scroll(&tree_scroll)
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            // D257: the vault's name moved to the top row; this panel is "FILES" again.
            .child(self.panel_header(&self.msg("sidebar.files"), Vec::new()))
            .child(div().h(px(before_px)).flex_none())
            .children(tree_rows[first..last].iter().enumerate().map(|(j, row)| {
                let i = first + j;
                let indent = px(8. + 14. * row.depth as f32);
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
                            .h(px(TREE_ROW_H))
                            .flex_none(),
                        selected_file,
                    )
                    .text_size(TypeRole::Row.size(&self.metrics));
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
                                this.log.event("click", &format!("chevron {chev_path}"));
                                this.tree.click_chevron(&chev_path);
                                cx.notify();
                            }),
                            cx,
                        ))
                        .child(
                            self.clickable(
                                ("tree-folder", i),
                                act(move |this, window, cx| {
                                    this.log.event("click", &format!("folder {name_path}"));
                                    this.click_folder(&name_path, window, cx);
                                }),
                                cx,
                            )
                            .role(Role::TreeItem)
                            .aria_label(folder_name.clone())
                            .aria_level(row.depth + 1)
                            .flex_1()
                            .cursor_pointer()
                            .child(folder_name),
                        )
                    }
                    RowKind::File => line.child(div().w(px(16.))).child(
                        self.clickable(
                            ("tree-file", i),
                            act(move |this, window, cx| {
                                this.log.event("click", &format!("file {path}"));
                                this.click_file(&path, window, cx);
                            }),
                            cx,
                        )
                        .role(Role::TreeItem)
                        .aria_label(row.name.clone())
                        .aria_level(row.depth + 1)
                        .aria_selected(selected_file)
                        .flex_1()
                        .cursor_pointer()
                        .text_color(rgb(if row.path.ends_with(".md") {
                            p.text
                        } else {
                            p.muted
                        }))
                        .child(row.name.clone()),
                    ),
                }
            }))
            .child(div().h(px(after_px)).flex_none());

        let scroll = self.scroll();
        let tab_bar = self.tab_bar(cx);
        let center = div()
            .id("note-scroll")
            .track_scroll(&scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(760.))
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
        let outline_children: Vec<AnyElement> = if outline_rows.is_empty() {
            Vec::new()
        } else {
            outline_rows
                .into_iter()
                .enumerate()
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
                            .h(px(26.))
                            .pl(px(6. + 12. * row.depth as f32))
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
                            this.open_menu = None;
                            this.open_submenu = None;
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
        let outline_panel = self.sidebar_panel(outline_children, cx);

        // D261: the status bar — 24 px, Caption role; this tab's message on the left, a dot and a word on a tab
        // that can be saved, the tab's context on the right.
        let status_text = self.status_message();
        let save_state = self.status_save_state();
        let context = self.status_context(line_no, col_no, cx);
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
                .gap(px(6.))
                .flex_none()
                .when_some(tip, |d, tip| {
                    let (hover, tip) = self.help_tip("status-save", tip, p);
                    d.on_hover(hover).tooltip(tip)
                })
                .child(
                    div()
                        .w(px(7.))
                        .h(px(7.))
                        .rounded_full()
                        .bg(rgb(dot))
                        .flex_none(),
                )
                .child(state.word())
        });
        let status_bar = div()
            .h(px(24.))
            .flex_none()
            .px(px(12.))
            .border_t_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.surface))
            .text_size(caption)
            .text_color(rgb(p.muted))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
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
        let view = self.tab().view;
        // Every view is a tab: the tab strip stays visible and the centre shows the active tab's content
        // (owner order 2026-11-23, /workspace/UNFINISHED_WORK.md A1).
        let page: AnyElement = match view {
            TabView::Pdf => self.pdf_pane(window, cx),
            TabView::Graph => self.graph_pane(cx),
            TabView::History => self.history_pane(cx),
            TabView::Trash => self.trash_pane(cx),
            TabView::Attachment => self.attachment_pane(cx),
            TabView::Tags | TabView::Tasks | TabView::Bases => self.panel_pane(view, cx),
            TabView::Templates => self.templates_pane(cx),
            TabView::Canvas => self.canvas_pane(cx),
            TabView::ImageEditor => self.image_editor_pane(cx),
            TabView::Ocr => self.ocr_pane(cx),
            TabView::CrossVault => self.foreign_note_pane(cx),
            TabView::MermaidEditor | TabView::Excalidraw | TabView::Drawio => {
                self.diagram_pane(window, cx)
            }
            TabView::Start => self.start_pane(cx),
            TabView::Note => center.into_any_element(),
        };
        let focused = {
            let d = div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(tab_bar)
                .children(self.conflict_bar(cx))
                .children(self.rename_bar())
                .child(page);
            // D254 (VIS-5): long unbreakable content (a graph list row, a wide image, a long path)
            // must not widen the centre column; without a zero minimum it grew and pushed the right
            // panel off the window.
            d.min_w(px(0.)).into_any_element()
        };
        let middle = self.note_columns(window, focused, cx);
        let root = div()
            .key_context("Root")
            .track_focus(&self.focus)
            // D234: every press is acknowledged in the log, in the capture phase so a child
            // that stops propagation (a graph node, a PDF page) cannot hide it. The real-window
            // harness waits for this line before it decides a click was lost.
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                this.note_press(ev);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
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
                if k.key.as_str() == "escape"
                    && (this.context_menu.is_some()
                        || this.open_menu.is_some()
                        || this.pdf_tool_menu.is_some())
                {
                    this.context_menu = None;
                    this.open_menu = None;
                    this.open_submenu = None;
                    this.pdf_tool_menu = None;
                    cx.notify();
                    return;
                }
                // The rename bar takes the keys while it is open.
                if this.rename.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.step_rename(cx),
                        "escape" => this.cancel_rename(cx),
                        "backspace" => {
                            if let Some(state) = this.rename.as_mut() {
                                state.text.pop();
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(state), Some(text)) =
                                (this.rename.as_mut(), k.key_char.as_ref())
                            {
                                state.text.extend(text.chars().filter(|c| !c.is_control()));
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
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
                // SET-6: the Settings popup owns the keyboard while it is up. The Custom font box
                // keeps the keys so a family name can be typed; Esc there closes the box only.
                if this.settings_open {
                    if this.prose_font_input.is_some() {
                        if k.key.as_str() == "escape" {
                            this.prose_font_input = None;
                            cx.notify();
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
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _window, cx| {
                this.log.event("action", "SaveNote");
                // A clean note is not written again: the same bytes would only touch its modification time (REQ-ED-3).
                if this.is_dirty() {
                    this.save(cx);
                } else {
                    this.log
                        .event("save", "nothing to save: the note has no changes");
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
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
            .on_action(cx.listener(|this, _: &RenameNote, _window, cx| this.begin_rename(cx)))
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
                this.pdf_toggle_find(window, cx);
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
            .on_action(cx.listener(|this, _: &TrashNote, _, cx| {
                this.trash_active_note(cx);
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
                this.open_canvas_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenBases, window, cx| {
                this.open_panel_tab(TabView::Bases, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTasks, window, cx| {
                this.open_panel_tab(TabView::Tasks, window, cx);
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
                this.open_diagram_tab(
                    DiagramDoc::Drawio,
                    EXAMPLE_DRAWIO.to_string(),
                    None,
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &CalloutCollapsed, _window, cx| {
                this.set_callout_default(true, cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutOpen, _window, cx| {
                this.set_callout_default(false, cx);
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
            .font_weight(gpui::FontWeight::BOLD)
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
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(sidebar)
                    .child(middle)
                    .child(outline_panel),
            )
            .child(status_bar)
            // Last, so they paint above the panes (A2 menus, A3 context menu).
            .children(self.context_menu_overlay(window, cx))
            .children(self.overlay_layer(window, cx))
            .children(self.history_ask_card(cx))
            .children(self.pdf_tool_dropdown(cx))
            // SET-6: the Settings popup is the last surface, so nothing can paint over its card.
            .children(self.settings_modal(window, cx));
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
                    .font_weight(TypeRole::PageTitle.weight())
                    .text_color(rgb(p.text))
                    .child(self.msg("start.title")),
            )
            .child(
                div()
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(self.msg("start.hint")),
            )
            .child(self.button(
                "start-new-note",
                Content::Label(self.msg("start.new_note")),
                Variant::Primary,
                Size::Sm,
                ButtonState::default(),
                act(|this, window, cx| {
                    this.log.event("start", "new note button");
                    this.new_tab(window, cx);
                }),
                cx,
            ))
            .into_any_element()
    }
}
