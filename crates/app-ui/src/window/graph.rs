//! The graph tab, its map, its list and its local-graph controls.
//!
//! The tab keeps its own map state (REQ-GRPH-1), so a note, a graph and a PDF can be open at once.

use super::*;

impl RootView {
    /// Opens the graph on the whole vault in its own tab (REQ-GRPH-1, A1). The tab keeps its own map state, so a
    /// note, a graph and a PDF can be open at the same time (owner order 2026-11-23).
    pub(super) fn open_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A text-box screen must not stay floating over the map when the graph opens (D137).
        self.close_overlay(cx);
        if self.tab().view == TabView::Graph {
            cx.notify();
            return;
        }
        if self.focus_existing_tab(TabView::Graph, window, cx) {
            cx.notify();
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
            view: TabView::Graph,
            collapsed: BTreeSet::new(),
        });
        self.graph = Some(GraphView {
            data: GraphData::default(),
            positions: Vec::new(),
            hovered: None,
            list: false,
            scope: graphview::Scope::Global,
            generation: 0,
            cancel: CancelToken::new(),
            pending: false,
            viewport: Viewport::default(),
            pins: std::collections::BTreeMap::new(),
            anchor: None,
            focus: None,
            drag: None,
            index_version: 0,
            map_size: Rc::new(Cell::new((MAP_WIDTH, MAP_HEIGHT))),
            filter: graphfilter::FilterState::new(),
            notice: None,
            preview: None,
            text_box: None,
            tag_box: None,
            filters_open: false,
        });
        self.refresh_graph(cx);
        self.focus.focus(window, cx);
    }

    /// Changes the graph's filter and brings the graph up to date (REQ-GRPH-1). `change` receives the open note's
    /// folder prefix, so "this folder" keeps the folder the user is reading.
    pub(super) fn edit_graph_filter(
        &mut self,
        change: impl FnOnce(&mut graphfilter::FilterState, Option<String>),
        cx: &mut Context<Self>,
    ) {
        let folder = self
            .open_ref()
            .and_then(|o| graphfilter::folder_prefix_of(o.path.as_str()));
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.filter, folder);
        }
        self.refresh_graph(cx);
    }

    /// Opens or closes the graph's text and tag filter row (D95). The boxes are made once and kept, so the
    /// graph and the caret survive the row being hidden.
    pub(super) fn toggle_graph_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.graph.as_ref().is_some_and(|g| !g.filters_open);
        if open && self.graph.as_ref().is_some_and(|g| g.text_box.is_none()) {
            let text_placeholder = self.msg("graph.filter_text_placeholder");
            let tag_placeholder = self.msg("graph.filter_tags_placeholder");
            let text = cx.new(|cx| TextBox::new(text_placeholder, window, cx));
            cx.subscribe(
                &text,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_graph_filter_event(&source, *event, false, cx);
                },
            )
            .detach();
            let tags = cx.new(|cx| TextBox::new(tag_placeholder, window, cx));
            cx.subscribe(
                &tags,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_graph_filter_event(&source, *event, true, cx);
                },
            )
            .detach();
            if let Some(g) = self.graph.as_mut() {
                g.text_box = Some(text);
                g.tag_box = Some(tags);
            }
        }
        let boxes = self
            .graph
            .as_ref()
            .map(|g| (g.text_box.clone(), g.tag_box.clone()));
        if let Some(g) = self.graph.as_mut() {
            g.filters_open = open;
        }
        if open && let Some((Some(text), _)) = boxes {
            text.update(cx, |text, cx| text.focus(window, cx));
        }
        cx.notify();
    }

    /// What a filter box did: typing changes the graph, Enter and the arrows are ignored, and Escape closes
    /// the row (D95, REQ-GRPH-1).
    pub(super) fn on_graph_filter_event(
        &mut self,
        source: &Entity<TextBox>,
        event: TextBoxEvent,
        is_tags: bool,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextBoxEvent::Changed => {
                // Log the control, never the typed text (the app log does not record typing).
                self.log.event(
                    "graph",
                    if is_tags {
                        "tag filter changed"
                    } else {
                        "name filter changed"
                    },
                );
                let text = source.read(cx).text(cx);
                if is_tags {
                    self.edit_graph_filter(
                        |f, _| {
                            f.tags = text
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .collect();
                        },
                        cx,
                    );
                } else {
                    self.edit_graph_filter(|f, _| f.text = text, cx);
                }
            }
            TextBoxEvent::Cancel => {
                if let Some(g) = self.graph.as_mut() {
                    g.filters_open = false;
                }
            }
            TextBoxEvent::Submit | TextBoxEvent::Previous | TextBoxEvent::Next => {}
        }
        cx.notify();
    }

    /// Makes `id` the node under the pointer and reads its preview (REQ-GRPH-6). Only note nodes have one. The read
    /// is bounded to four lines and 200 characters, and a note that cannot be read has none.
    pub(super) fn set_graph_hover(&mut self, id: String, cx: &mut Context<Self>) {
        let is_note = self.graph.as_ref().is_some_and(|g| {
            g.data
                .nodes
                .iter()
                .any(|n| n.id == id && n.kind == NodeKind::Note)
        });
        let preview = if is_note {
            // A preview reads the note from disk through the session (it may be a note that is not open).
            VaultPath::new(&id)
                .ok()
                .and_then(|p| self.with_session(|s| s.read_file(&p).ok()).flatten())
                .map(|file| {
                    (
                        id.clone(),
                        graphfilter::preview_excerpt(&String::from_utf8_lossy(&file.bytes), 4, 200),
                    )
                })
        } else {
            None
        };
        if let Some(g) = self.graph.as_mut() {
            g.hovered = Some(id);
            g.preview = preview;
        }
        cx.notify();
    }

    /// Reads the index and lays the open graph out again from its previous positions (REQ-GRPH-3, REQ-GRPH-4).
    /// The index is read here, on the UI thread. The layout runs on a worker thread, and its positions are
    /// applied when it finishes, unless a newer request has been made since.
    pub(super) fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        let full = self.graph_from_index();
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let vault_nodes = full.nodes.len();
        let scoped = match &g.scope {
            graphview::Scope::Global => full,
            graphview::Scope::Local {
                centre,
                depth,
                direction,
                ..
            } => graphview::local_view(&full, centre, *depth, *direction),
        };
        let (data, notice) =
            graphfilter::shown_graph(&scoped, vault_nodes, &g.filter, LARGE_GRAPH_NODES);
        g.notice = notice;
        g.index_version = version;
        if !g.positions.is_empty() && graphnav::same_structure(&g.data, &data) {
            // Only labels or tags changed: no node moved, so no layout runs (REQ-GRPH-3, REQ-GRPH-4).
            g.data = data;
            cx.notify();
            return;
        }
        g.data = data.clone();
        g.generation += 1;
        g.cancel.cancel();
        g.cancel = CancelToken::new();
        let token = g.cancel.clone();
        g.pending = true;
        let generation = g.generation;
        let key = graphnav::layout_cache_key(&data);
        let root: Option<std::path::PathBuf> = self.session_id.map(|_| self.vault_root.clone());
        // The first layout of a graph starts from its cached positions when there are some (REQ-GRPH-7).
        let mut previous = if g.positions.is_empty() {
            root.as_deref()
                .and_then(|r| read_layout_cache(r, &key))
                .unwrap_or_default()
        } else {
            g.positions.clone()
        };
        for (id, pinned) in &g.pins {
            if let Some(slot) = previous.iter_mut().find(|(i, _)| i == id) {
                slot.1 = *pinned;
            }
        }
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { layout_positions(&data, &previous, &token) });
        let cache_root = root;
        cx.spawn(async move |this, cx| {
            let positions = task.await;
            if let Some(r) = cache_root.as_deref() {
                write_layout_cache(r, &key, &positions);
            }
            this.update(cx, |this, cx| {
                if let Some(g) = this.graph.as_mut()
                    && g.generation == generation
                {
                    g.positions = positions;
                    g.pending = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Switches the graph between the whole vault and the neighbourhood of the open note (REQ-GRPH-2).
    pub(super) fn toggle_local(&mut self, cx: &mut Context<Self>) {
        // REQ-GRPH-2: the graph tab itself has no open note, so fall back to the note tab it replaced.
        // Without this, clicking Local from the graph only logged a toggle and changed nothing.
        let centre = self
            .open_ref()
            .or_else(|| {
                self.tabs
                    .tabs()
                    .iter()
                    .rev()
                    .find_map(|tab| tab.payload.open.as_ref())
            })
            .map(|open| open.path.as_str().to_string());
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let next = match g.scope.clone() {
            graphview::Scope::Local { .. } => graphview::Scope::Global,
            graphview::Scope::Global => match centre {
                Some(centre) => graphview::Scope::Local {
                    centre,
                    depth: 1,
                    direction: Direction::Both,
                    pinned: false,
                },
                None => {
                    self.log.event("graph", "local scope needs an open note");
                    return;
                }
            },
        };
        let whole = matches!(next, graphview::Scope::Global);
        g.scope = next;
        self.log.event(
            "graph",
            if whole {
                "whole-vault scope"
            } else {
                "local scope around the open note"
            },
        );
        self.refresh_graph(cx);
    }

    /// A local graph follows the open note: when another note opens, its neighbourhood is laid out (REQ-GRPH-2).
    pub(super) fn follow_active_note(&mut self, cx: &mut Context<Self>) {
        let Some(centre) = self.open_ref().map(|o| o.path.as_str().to_string()) else {
            return;
        };
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let graphview::Scope::Local {
            centre: current,
            pinned,
            ..
        } = &mut g.scope
        else {
            return;
        };
        if *pinned || *current == centre {
            return;
        }
        *current = centre;
        self.refresh_graph(cx);
    }

    /// Opens the note a graph node stands for and closes the graph. Ghosts and attachments open nothing.
    pub(super) fn open_graph_node(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
            self.open_target(
                &RowTarget::Note {
                    path: id.to_string(),
                },
                window,
                cx,
            );
        } else {
            self.log.event("graph", "node is not a note; nothing opens");
        }
        cx.notify();
    }

    /// Closes the graph and stops any layout still running (REQ-GRPH-3).
    pub(super) fn close_graph(&mut self) {
        if let Some(g) = self.graph.take() {
            g.cancel.cancel();
        }
    }

    /// Closes the active graph tab, stopping its layout (A1). The tab bar and the note behind it stay visible.
    pub(super) fn close_graph_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Graph {
            return;
        }
        self.close_graph();
        if let Some(id) = self.tabs.active() {
            let id = id.id;
            self.close_tab(id, window, cx);
        }
    }

    /// Changes the local graph's depth, direction or pin, then lays it out again (REQ-GRPH-2).
    pub(super) fn change_local(
        &mut self,
        cx: &mut Context<Self>,
        change: fn(&mut graphview::Scope),
    ) {
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.scope);
        }
        self.refresh_graph(cx);
    }

    /// Runs the local-graph command through the registry (REQ-CMD-1). It is enabled while a note is open.
    pub(super) fn run_graph_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flags: &[&str] = if self.open_ref().is_some() {
            &["note.open"]
        } else {
            &[]
        };
        let context = regolith_markdown_app_model::Context::with(flags);
        let before = self.graph_requests.load(Ordering::SeqCst);
        if self
            .registry
            .dispatch(graphview::LOCAL_GRAPH_COMMAND, &context, Surface::Hotkey)
            .is_err()
        {
            self.log
                .event("command", "the local graph needs an open note");
            return;
        }
        if self.graph_requests.load(Ordering::SeqCst) != before {
            self.show_local_graph(window, cx);
        }
    }

    /// Shows the local graph of the open note, opening a graph tab first if one is not active (REQ-GRPH-2).
    pub(super) fn show_local_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view != TabView::Graph || self.graph.is_none() {
            self.open_graph(window, cx);
        }
        let whole_vault = matches!(
            self.graph.as_ref().map(|g| &g.scope),
            Some(graphview::Scope::Global)
        );
        if whole_vault {
            self.toggle_local(cx);
        }
    }

    /// The depth, direction and pin controls of a local graph (REQ-GRPH-2). None for the whole vault.
    pub(super) fn local_controls(
        &self,
        view: &GraphView,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let graphview::Scope::Local {
            depth,
            direction,
            pinned,
            ..
        } = &view.scope
        else {
            return None;
        };
        let (depth, direction, pinned) = (*depth, *direction, *pinned);
        let less = div()
            .id("graph-less")
            .role(Role::Button)
            .aria_label(self.msg("graph.less"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "less depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = depth.saturating_sub(1).max(1);
                    }
                });
            }))
            .child(self.msg("graph.less"));
        let more = div()
            .id("graph-more")
            .role(Role::Button)
            .aria_label(self.msg("graph.more"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "more depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = (*depth + 1).min(graphview::MAX_DEPTH);
                    }
                });
            }))
            .child(self.msg("graph.more"));
        let depth_label = self.msgf("graph.depth", &[("n", &depth.to_string())]);
        let direction_key = match direction {
            Direction::Both => "graph.both",
            Direction::Outgoing => "graph.outgoing",
            Direction::Incoming => "graph.incoming",
        };
        let direction_button = div()
            .id("graph-direction")
            .role(Role::Button)
            .aria_label(self.msg(direction_key))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "direction changed");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { direction, .. } = s {
                        *direction = match *direction {
                            Direction::Both => Direction::Outgoing,
                            Direction::Outgoing => Direction::Incoming,
                            Direction::Incoming => Direction::Both,
                        };
                    }
                });
            }))
            .child(self.msg(direction_key));
        let pin_button = div()
            .id("graph-pin")
            .role(Role::Button)
            .aria_label(self.msg(if pinned { "graph.unpin" } else { "graph.pin" }))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if pinned { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "pin toggled");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { pinned, .. } = s {
                        *pinned = !*pinned;
                    }
                });
            }))
            .child(self.msg(if pinned { "graph.unpin" } else { "graph.pin" }));
        Some(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(less)
                .child(div().px(px(6.)).child(depth_label))
                .child(more)
                .child(direction_button)
                .child(pin_button)
                .into_any_element(),
        )
    }

    /// The graph in place of the note (REQ-GRPH-3 to 8): a header with the map and list switch and close,
    /// then the view.
    pub(super) fn graph_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let list = view.list;
        let filters_open = view.filters_open;
        let filter_boxes = (view.text_box.clone(), view.tag_box.clone());
        let map_button = div()
            .id("graph-map")
            .role(Role::Button)
            .aria_label(self.msg("graph.map"))
            .aria_selected(!list)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.surface } else { p.border }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "map view");
                if let Some(g) = this.graph.as_mut() {
                    g.list = false;
                }
                cx.notify();
            }))
            .child(self.msg("graph.map"));
        let list_button = div()
            .id("graph-list")
            .role(Role::Button)
            .aria_label(self.msg("graph.list"))
            .aria_selected(list)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "list view");
                if let Some(g) = this.graph.as_mut() {
                    g.list = true;
                }
                cx.notify();
            }))
            .child(self.msg("graph.list"));
        let close_button = div()
            .id("graph-close")
            .role(Role::Button)
            .aria_label(self.msg("graph.close"))
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "closed the graph");
                this.close_graph();
                cx.notify();
            }))
            .child(self.msg("graph.close"));
        let local = matches!(view.scope, graphview::Scope::Local { .. });
        let local_button = div()
            .id("graph-local")
            .role(Role::Button)
            .aria_label(self.msg(if local { "graph.whole" } else { "graph.local" }))
            .aria_selected(local)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if local { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.toggle_local(cx);
            }))
            .child(self.msg(if local { "graph.whole" } else { "graph.local" }));
        let status = if view.pending {
            self.msg("graph.laying_out")
        } else if let Some(n) = &view.notice {
            self.msgf("graph.large_notice", &[("nodes", &n.nodes.to_string())])
        } else {
            String::new()
        };
        let controls = self.local_controls(view, cx);
        let filters_button = div()
            .id("graph-filters")
            .role(Role::Button)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if filters_open { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.log.event("graph", "filters toggled");
                this.toggle_graph_filters(window, cx);
            }))
            .aria_label(self.msg("graph.filters"))
            .aria_expanded(filters_open)
            .child(self.msg("graph.filters"));
        let orphans_on = view.filter.orphans;
        let attachments_on = view.filter.attachments;
        let unresolved_on = view.filter.unresolved;
        let folder_on = view.filter.folder.is_some();
        let orphans_button = div()
            .id("graph-filter-orphans")
            .role(Role::Button)
            .aria_selected(orphans_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if orphans_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "orphans filter");
                this.edit_graph_filter(|f, _| f.orphans = !f.orphans, cx);
            }))
            .aria_label(self.msg("graph.filter_orphans"))
            .child(self.msg("graph.filter_orphans"));
        let attachments_button = div()
            .id("graph-filter-attachments")
            .role(Role::Button)
            .aria_selected(attachments_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if attachments_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "attachments filter");
                this.edit_graph_filter(|f, _| f.attachments = !f.attachments, cx);
            }))
            .aria_label(self.msg("graph.filter_attachments"))
            .child(self.msg("graph.filter_attachments"));
        let unresolved_button = div()
            .id("graph-filter-unresolved")
            .role(Role::Button)
            .aria_selected(unresolved_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if unresolved_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "unresolved filter");
                this.edit_graph_filter(|f, _| f.unresolved = !f.unresolved, cx);
            }))
            .aria_label(self.msg("graph.filter_unresolved"))
            .child(self.msg("graph.filter_unresolved"));
        let folder_button = div()
            .id("graph-filter-folder")
            .role(Role::Button)
            .aria_selected(folder_on)
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if folder_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("graph", "folder filter");
                this.edit_graph_filter(
                    |f, folder| f.folder = if f.folder.is_some() { None } else { folder },
                    cx,
                );
            }))
            .aria_label(self.msg("graph.filter_folder"))
            .child(self.msg("graph.filter_folder"));
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().flex_1().child(self.msg("graph.title")))
            .child(div().child(status))
            .children(controls)
            .child(orphans_button)
            .child(attachments_button)
            .child(unresolved_button)
            .child(folder_button)
            .child(filters_button)
            .child(map_button)
            .child(list_button)
            .child(local_button)
            .child(close_button);
        let filter_row: Option<Div> = if filters_open {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border));
            if let Some(text) = &filter_boxes.0 {
                row = row.child(
                    div()
                        .w(px(200.))
                        .h(px(26.))
                        .px(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(text.clone()),
                );
            }
            if let Some(tags) = &filter_boxes.1 {
                row = row.child(
                    div()
                        .w(px(200.))
                        .h(px(26.))
                        .px(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .child(tags.clone()),
                );
            }
            Some(row)
        } else {
            None
        };
        let body = if list {
            self.graph_list(cx)
        } else {
            self.graph_map(cx)
        };
        let preview_text = view
            .preview
            .as_ref()
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        // The preview must not move the canvas when hover sets it: otherwise the node slides out from
        // under the pointer and the click lands on empty space (found by the graph XTEST). It belongs
        // to the map only; in list view it was an empty 88 px band above the first row.
        let preview_row = (!list).then(|| {
            div()
                .h(px(88.))
                .overflow_hidden()
                .px(px(12.))
                .py(px(4.))
                .child(preview_text)
        });
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .child(header)
            .children(filter_row)
            .children(preview_row)
            .child(body)
            .into_any_element()
    }

    /// The map (REQ-GRPH-4 to 7): the links as lines on a canvas, then a circle and a label for each node.
    /// Hovering a node lights its links and dims the rest; a click on a note opens it.
    pub(super) fn graph_map(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let data = &view.data;
        let (map_w, map_h) = view.map_size.get();
        let map_size = Rc::clone(&view.map_size);
        let me = cx.entity_id();
        let positions: &Positions = &view.positions;
        let at: std::collections::HashMap<&str, Point> = positions
            .iter()
            .map(|(id, pt)| (id.as_str(), *pt))
            .collect();
        let fit = graphview::fit(positions, map_w, map_h, MAP_MARGIN);
        let vp = view.viewport;
        // Where every node is on the map, after the pan and zoom (REQ-GRPH-6). None for a node with no position.
        let mut screen: Vec<Option<(f32, f32)>> = data
            .nodes
            .iter()
            .map(|n| {
                at.get(n.id.as_str()).map(|pt| {
                    let (x, y) = fit.to_view(*pt);
                    vp.to_screen(x, y, map_w, map_h)
                })
            })
            .collect();
        let index: std::collections::HashMap<&str, usize> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        let mut degree: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for e in &data.edges {
            *degree.entry(e.from.as_str()).or_default() += 1;
            *degree.entry(e.to.as_str()).or_default() += 1;
        }
        let radii: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| radius(degree.get(n.id.as_str()).copied().unwrap_or(0)))
            .collect();
        // Even after the layout's own separation, a dense hub can project onto a handful of pixels. Separate in
        // screen space too, so circles and their labels never merge into a blob (owner item 3). Edges below use the
        // same adjusted positions, so every line stays attached to its node.
        let mut drawn_pts: Vec<(f32, f32)> = screen.iter().flatten().copied().collect();
        let drawn_radii: Vec<f32> = (0..screen.len())
            .filter(|&i| screen[i].is_some())
            .map(|i| radii[i])
            .collect();
        graphview::separate_screen_positions(&mut drawn_pts, &drawn_radii, 60);
        let mut next = 0;
        for slot in screen.iter_mut() {
            if slot.is_some() {
                *slot = Some(drawn_pts[next]);
                next += 1;
            }
        }
        // Only the nodes on screen are drawn (REQ-GRPH-5). A node is kept when its circle can reach the view.
        let placed: Vec<usize> = (0..data.nodes.len())
            .filter(|&i| screen[i].is_some())
            .collect();
        let placed_pts: Vec<(f32, f32)> = placed.iter().filter_map(|&i| screen[i]).collect();
        let pad = radii.iter().copied().fold(0.0_f32, f32::max) + 4.0;
        let shown: std::collections::HashSet<usize> =
            graphnav::visible_indices(&placed_pts, map_w, map_h, pad)
                .into_iter()
                .map(|k| placed[k])
                .collect();
        // Labels are placed greedily so a dense cluster does not turn into an unreadable pile of text (item 3).
        // Widths are estimated from the text; at this font size 7.2 px per character is close enough for overlap
        // avoidance, and the labels themselves are measured by the renderer once placed.
        let label_widths: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| n.label.chars().count() as f32 * 7.2)
            .collect();
        let label_nodes: Vec<(f32, f32, f32)> = screen
            .iter()
            .enumerate()
            .map(|(i, p)| (p.map_or(0.0, |q| q.0), p.map_or(0.0, |q| q.1), radii[i]))
            .collect();
        let label_boxes = graphview::place_labels(&label_nodes, &label_widths, 16.0);
        let hovered = view.hovered.as_deref();
        let near: std::collections::HashSet<&str> = match hovered {
            Some(h) => std::iter::once(h)
                .chain(data.edges.iter().filter_map(|e| {
                    if e.from == h {
                        Some(e.to.as_str())
                    } else if e.to == h {
                        Some(e.from.as_str())
                    } else {
                        None
                    }
                }))
                .collect(),
            None => std::collections::HashSet::new(),
        };
        // The links, in map pixels, that may be on screen, with the colour each is drawn in.
        let mut lines: Vec<(f32, f32, f32, f32, u32)> = Vec::new();
        for e in &data.edges {
            let (Some(ia), Some(ib)) = (index.get(e.from.as_str()), index.get(e.to.as_str()))
            else {
                continue;
            };
            let (Some(a), Some(b)) = (screen[*ia], screen[*ib]) else {
                continue;
            };
            if !graphnav::segment_may_be_visible(a, b, map_w, map_h, 0.0) {
                continue;
            }
            let lit = hovered.is_some_and(|h| e.from == h || e.to == h);
            lines.push((a.0, a.1, b.0, b.1, if lit { p.accent } else { p.border }));
        }
        let links = canvas(
            move |bounds, _window, cx| {
                // SURF-5: the surface fills the pane. Nodes are placed in the size measured here
                // on the previous frame; when it changes, render the view again so both agree.
                let measured = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                let known = map_size.get();
                if measured.0 > 1.0
                    && measured.1 > 1.0
                    && ((measured.0 - known.0).abs() > 0.5 || (measured.1 - known.1).abs() > 0.5)
                {
                    map_size.set(measured);
                    cx.notify(me);
                }
            },
            move |bounds, _state, window, _cx| {
                // The links are in the same pixels as the node circles, offset by the surface's
                // origin on screen (SURF-5: they used to be scaled to the surface while the
                // circles were not, so a shrunken surface pulled every link away from its node).
                let (ox, oy) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                for (x1, y1, x2, y2, colour) in lines {
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(px(ox + x1), px(oy + y1)));
                    path.line_to(point(px(ox + x2), px(oy + y2)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(colour));
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let mut layer: Vec<AnyElement> = vec![links.into_any_element()];
        // Labels fade in with zoom (REQ-GRPH-5). At the hidden end they are not drawn at all.
        let label_opacity = graphnav::label_alpha(vp.zoom);
        for (i, node) in data.nodes.iter().enumerate() {
            let Some((sx, sy)) = screen[i] else {
                continue;
            };
            if !shown.contains(&i) {
                continue;
            }
            let r = radii[i];
            let base = match node.kind {
                NodeKind::Note => p.text,
                NodeKind::Attachment | NodeKind::Ghost => p.muted,
                NodeKind::Tag => p.link,
            };
            let focused = view.focus.as_deref() == Some(node.id.as_str());
            let dimmed = hovered.is_some() && !near.contains(node.id.as_str()) && !focused;
            let colour = if focused {
                p.accent
            } else if dimmed {
                p.border
            } else {
                base
            };
            let label_colour = if dimmed { p.muted } else { p.text };
            let click_id = node.id.clone();
            let hover_id = node.id.clone();
            let down_id = node.id.clone();
            layer.push(
                div()
                    .id(("graph-node", i))
                    .absolute()
                    .left(px(sx - r))
                    .top(px(sy - r))
                    .w(px(2.0 * r))
                    .h(px(2.0 * r))
                    .rounded_full()
                    .bg(rgb(colour))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            // A press on a node drags that node, and does not also drag the map.
                            cx.stop_propagation();
                            this.log
                                .event("graph", &format!("node pressed {}", down_id));
                            this.start_drag(GraphDrag::Node {
                                id: down_id.clone(),
                                last: window_point(ev.position),
                                moved: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _window, cx| {
                        if this
                            .graph
                            .as_ref()
                            .is_some_and(|g| g.hovered.as_deref() != Some(hover_id.as_str()))
                        {
                            this.set_graph_hover(hover_id.clone(), cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        // A press that moved is the end of a drag, not a click.
                        if let ClickEvent::Mouse(m) = ev {
                            let (a, b) =
                                (window_point(m.down.position), window_point(m.up.position));
                            if (a.0 - b.0).hypot(a.1 - b.1) > 4.0 {
                                return;
                            }
                        }
                        let m = ev.modifiers();
                        match graphnav::click_action(m.control || m.platform, m.shift, m.alt) {
                            ClickAction::Open => this.open_graph_node(&click_id, window, cx),
                            ClickAction::NewTab => {
                                this.open_graph_node_in_new_tab(&click_id, window, cx)
                            }
                            ClickAction::Split => match this.graph_note_path(&click_id) {
                                Some(path) => {
                                    this.close_graph();
                                    this.split_active(
                                        SplitDirection::Horizontal,
                                        Some(path),
                                        window,
                                        cx,
                                    );
                                }
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
                            ClickAction::NewWindow => match this.graph_note_path(&click_id) {
                                Some(path) => this.open_new_window(Some(path), cx),
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
                        }
                    }))
                    .into_any_element(),
            );
            if label_opacity > 0.0
                && let Some(box_) = label_boxes[i]
            {
                layer.push(
                    div()
                        .absolute()
                        .left(px(box_.x))
                        .top(px(box_.y))
                        .text_color(rgb(label_colour))
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(node.label.clone())
                        .into_any_element(),
                );
            }
        }
        div()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_hidden()
            .flex()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.start_drag(GraphDrag::Pan {
                        last: window_point(ev.position),
                        moved: false,
                    });
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.drag_move(
                    window_point(ev.position),
                    ev.pressed_button == Some(MouseButton::Left),
                    cx,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    this.end_drag(cx);
                }),
            )
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                // Scrolling up zooms in. A line is treated as 16 pixels.
                let dy = f32::from(ev.delta.pixel_delta(px(16.)).y);
                this.graph_zoom((1.0 + dy * 0.002).clamp(0.5, 2.0), cx);
            }))
            .child(div().relative().size_full().children(layer))
            .into_any_element()
    }

    /// The list (REQ-GRPH-8): each node with its count of links and the notes it links to, most linked first.
    pub(super) fn graph_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let rows: Vec<AnyElement> = list_view(&view.data)
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let id = row.id.clone();
                let neighbors = row.neighbors.join(", ");
                div()
                    .id(("graph-row", i))
                    .role(Role::Button)
                    .aria_label(row.label.clone())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(3.))
                    .w_full()
                    .min_w(px(0.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.log.event("graph", &format!("row clicked {}", id));
                        this.open_graph_node(&id, window, cx);
                    }))
                    // Each cell has a real width and elides: a row with many long linked paths
                    // must not widen the pane past the window (D213 dark pass).
                    .child(
                        div()
                            .w(px(200.))
                            .flex_none()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(row.label.clone()),
                    )
                    .child(
                        div()
                            .w(px(56.))
                            .flex_none()
                            .text_color(rgb(p.muted))
                            .child(row.degree.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .child(neighbors),
                    )
                    .into_any_element()
            })
            .collect();
        // The degree column and the linked-note list are meaningless without a label; the map's
        // hover preview band is not drawn in list view, so the first row belongs at the top.
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(3.))
            .border_b_1()
            .border_color(rgb(p.border))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .child(self.msg("graph.column_note")),
            )
            .child(
                div()
                    .w(px(56.))
                    .flex_none()
                    .child(self.msg("graph.column_links")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(self.msg("graph.column_linked")),
            );
        div()
            .id("graph-list-rows")
            .flex_1()
            .min_w(px(0.))
            .overflow_y_scroll()
            .overflow_x_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .into_any_element()
    }
}
