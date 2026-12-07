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
        let chevron_right = icon("chevron-right").map_or("", |i| i.glyph);
        let chevron_down = icon("chevron-down").map_or("", |i| i.glyph);
        let current_name = self
            .open_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let title = if self.is_dirty() {
            format!("{current_name} ({})", self.msg("title.unsaved"))
        } else {
            current_name
        };

        let tree_scroll = self.tree_scroll.clone();
        let sidebar = div()
            .id("sidebar")
            .w(px(260.))
            .h_full()
            .flex_none()
            .track_scroll(&tree_scroll)
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    // VAULT-4: the vault's name, not a generic "Files" (D251).
                    .child(self.vault_name()),
            )
            .child(div().h(px(before_px)).flex_none())
            .children(tree_rows[first..last].iter().enumerate().map(|(j, row)| {
                let i = first + j;
                let indent = px(8. + 14. * row.depth as f32);
                let path = row.path.clone();
                let line = div()
                    .id(("tree-row", i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .pl(indent)
                    .h(px(TREE_ROW_H))
                    .flex_none();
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
                        line.child(
                            div()
                                .id(("tree-chevron", i))
                                .role(Role::Button)
                                .aria_label(chevron_label)
                                .aria_expanded(*expanded)
                                .w(px(16.))
                                .cursor_pointer()
                                .text_color(rgb(p.muted))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("chevron {chev_path}"));
                                    this.tree.click_chevron(&chev_path);
                                    cx.notify();
                                }))
                                .child(if *expanded {
                                    chevron_down
                                } else {
                                    chevron_right
                                }),
                        )
                        .child(
                            div()
                                .id(("tree-folder", i))
                                .role(Role::TreeItem)
                                .aria_label(folder_name.clone())
                                .aria_level(row.depth + 1)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.log.event("click", &format!("folder {name_path}"));
                                    this.click_folder(&name_path, window, cx);
                                }))
                                .child(folder_name),
                        )
                    }
                    RowKind::File => line.child(div().w(px(16.))).child(
                        div()
                            .id(("tree-file", i))
                            .role(Role::TreeItem)
                            .aria_label(row.name.clone())
                            .aria_level(row.depth + 1)
                            .aria_selected(
                                self.open_ref()
                                    .is_some_and(|o| o.path.as_str() == path.as_str()),
                            )
                            .cursor_pointer()
                            .text_color(rgb(if path.ends_with(".md") {
                                p.text
                            } else {
                                p.muted
                            }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.log.event("click", &format!("file {path}"));
                                this.click_file(&path, window, cx);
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
                    .text_size(px(16.))
                    .text_color(rgb(p.text))
                    .child(self.editor()),
            );

        // The outline belongs to a note. A graph gets the full column: the map is 960 px wide and
        // the 240 px outline would otherwise be clipped by the 1280 px window (and the list header
        // pushed off screen). Hiding it does not move the map, which keeps its own width.
        let show_outline = self.tab().view != TabView::Graph;
        let outline_panel = show_outline.then(|| {
            div()
                .id("outline")
                .w(px(240.))
                .h_full()
                .flex_none()
                .overflow_y_scroll()
                .border_l_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .text_color(rgb(p.muted))
                        .child(self.msg("outline.title")),
                )
                .children(if outline_rows.is_empty() {
                    vec![
                        div()
                            .px(px(10.))
                            .text_color(rgb(p.muted))
                            .child(self.msg("outline.empty"))
                            .into_any_element(),
                    ]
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
                            let marker = if !row.has_children {
                                ""
                            } else if row.collapsed {
                                chevron_right
                            } else {
                                chevron_down
                            };
                            // Named before the row's right-click closure takes `heading`.
                            let chevron_label = if row.collapsed {
                                self.msgf("outline.expand", &[("heading", &heading)])
                            } else {
                                self.msgf("outline.collapse", &[("heading", &heading)])
                            };
                            div()
                                .id(("outline-row", i))
                                .role(Role::TreeItem)
                                .aria_label(heading.clone())
                                .aria_level(row.depth + 1)
                                .aria_selected(row.current)
                                .flex()
                                .flex_row()
                                .pl(px(8. + 12. * row.depth as f32))
                                .py(px(2.))
                                .bg(rgb(if row.current { p.border } else { p.surface }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                                        this.log.event("menu", "outline right-click");
                                        this.open_menu = None;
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
                                .child(
                                    div()
                                        .id(("outline-chevron", i))
                                        .role(Role::Button)
                                        .aria_label(chevron_label)
                                        .aria_expanded(!row.collapsed)
                                        .w(px(16.))
                                        .cursor_pointer()
                                        .text_color(rgb(p.muted))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _window, cx| {
                                                this.log.event(
                                                    "click",
                                                    &format!("outline fold {path:?}"),
                                                );
                                                toggle_collapsed(&mut this.collapsed, &path);
                                                cx.notify();
                                            },
                                        ))
                                        .child(marker),
                                )
                                .child(
                                    div()
                                        .id(("outline-text", i))
                                        .role(Role::Button)
                                        .aria_label(row.text.clone())
                                        .cursor_pointer()
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.log.event(
                                                    "click",
                                                    &format!("outline jump to {offset}"),
                                                );
                                                this.jump_to(offset, window, cx);
                                            },
                                        ))
                                        .child(row.text),
                                )
                                .into_any_element()
                        })
                        .collect()
                })
        });

        let view = self.tab().view;
        let graph_open = view == TabView::Graph;
        let graph_button = div().mr(px(8.)).child(kit_header_button(
            "graph-button",
            self.msg("action.graph"),
            graph_open,
            false,
            KitHeaderStyle {
                palette: p,
                radius: self.metrics.radius,
            },
            cx,
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.log.event("click", "graph button");
                if this.tab().view == TabView::Graph {
                    this.close_graph_tab(window, cx);
                } else {
                    this.open_graph(window, cx);
                }
            }),
        ));
        // Every view is a tab: the tab strip stays visible and the centre shows the active tab's content
        // (owner order 2026-11-23, /workspace/UNFINISHED_WORK.md A1).
        let page: AnyElement = match view {
            TabView::Pdf => self.pdf_pane(window, cx),
            TabView::Graph => self.graph_pane(cx),
            TabView::Settings => self.settings_pane(window, cx),
            TabView::History => self.history_pane(cx),
            TabView::Trash => self.trash_pane(cx),
            TabView::Attachment => self.attachment_pane(cx),
            TabView::Backlinks | TabView::Tags | TabView::Tasks | TabView::Bases => {
                self.panel_pane(view, cx)
            }
            TabView::Templates => self.templates_pane(cx),
            TabView::Properties => self.properties_pane(cx),
            TabView::Canvas => self.canvas_pane(cx),
            TabView::ImageEditor => self.image_editor_pane(cx),
            TabView::Ocr => self.ocr_pane(cx),
            TabView::CrossVault => self.foreign_note_pane(cx),
            TabView::MermaidEditor | TabView::Excalidraw | TabView::Drawio => {
                self.diagram_pane(window, cx)
            }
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
            // A graph list row can be wider than the pane; without a real minimum the centre column
            // grows past the window and the header controls slide off the right edge. Only the graph
            // gets this, so every other pane keeps the geometry its measured clicks were taken on.
            if view == TabView::Graph {
                d.min_w(px(0.))
            } else {
                d
            }
            .into_any_element()
        };
        let middle = self.note_columns(window, focused, cx);
        let root = div()
            .key_context("Root")
            .track_focus(&self.focus)
            // D234: the window acknowledges every press it receives, so the real-window harness can
            // wait for the input to arrive instead of guessing and repeating a click that was only
            // late (a repeat toggles a menu shut). Coordinates identify a double delivery.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.log.event(
                        "pointer",
                        &format!(
                            "down left at {:.0},{:.0}",
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32()
                        ),
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.input_at.set(Some(Instant::now()));
                    this.log.event(
                        "pointer",
                        &format!(
                            "down right at {:.0},{:.0}",
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32()
                        ),
                    );
                }),
            )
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
                if let Some(id) = this.tabs.active().map(|t| t.id) {
                    this.close_tab(id, window, cx);
                }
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
                this.open_settings_tab(window, cx);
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
                this.open_panel_tab(TabView::Backlinks, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenTags, window, cx| {
                this.open_panel_tab(TabView::Tags, window, cx);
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
            .on_action(cx.listener(|this, _: &OpenProperties, window, cx| {
                this.open_properties_tab(window, cx);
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
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(self.menu_bar(cx))
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(rgb(p.accent))
                                    .child(self.msg("brand.mark")),
                            )
                            .child(div().text_color(rgb(p.muted)).child(self.msg("brand.name")))
                            .child(div().child(title)),
                    )
                    .child(kit_header_button(
                        "appearance-button",
                        self.msg("action.appearance"),
                        self.appearance_open,
                        false,
                        KitHeaderStyle {
                            palette: p,
                            radius: self.metrics.radius,
                        },
                        cx,
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.log.event("click", "appearance button");
                            this.appearance_open = !this.appearance_open;
                            cx.notify();
                        }),
                    ))
                    .child(graph_button)
                    .child(kit_header_button(
                        "save-button",
                        self.msg("action.save"),
                        false,
                        true,
                        KitHeaderStyle {
                            palette: p,
                            radius: self.metrics.radius,
                        },
                        cx,
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.log.event("click", "save button");
                            this.save(cx);
                        }),
                    )),
            )
            .children(self.appearance_bar(cx))
            .children(self.overlay_bar(cx))
            .children(self.formatting_bar(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(sidebar)
                    .child(middle)
                    .children(outline_panel),
            )
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .text_color(rgb(p.muted))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .bg(rgb(p.success))
                            .flex_none(),
                    )
                    .child(div().flex_1().child(self.status_line()))
                    .child(match self.surface_label() {
                        Some(label) => label,
                        None => format!("Ln {line_no}, Col {col_no} · {} bytes", note_len),
                    }),
            )
            // Last, so they paint above the panes (A2 menus, A3 context menu).
            .children(self.menu_dropdown(cx))
            .children(self.context_menu_overlay(window, cx))
            .children(self.pdf_tool_dropdown(cx));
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
