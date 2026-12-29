//! The graph tab, its map, its list and its local-graph controls.
//!
//! The tab keeps its own map state (REQ-GRPH-1), so a note, a graph and a PDF can be open at once.

use super::*;

/// The scale and shift that show every node. The strip at the bottom is kept for the zoom buttons.
pub(super) fn graph_fit(
    positions: &Positions,
    map_w: f32,
    map_h: f32,
    ui_scale: f32,
) -> graphview::Fit {
    let height = (map_h - 36. * ui_scale).max(1.);
    graphview::fit(positions, map_w, height, MAP_MARGIN)
}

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
            trail: Default::default(),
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
        if !open {
            // Closing the row unmounts the box that held focus; hand it back on the next frame.
            self.note_find_refocus = true;
        }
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
                self.note_find_refocus = true;
            }
            TextBoxEvent::Submit | TextBoxEvent::Previous | TextBoxEvent::Next => {}
        }
        cx.notify();
    }

    /// Makes `id` the node under the pointer and reads its preview (REQ-GRPH-6). Only note nodes have one. The read
    /// is bounded to four lines and 200 characters, and a note that cannot be read has none.
    /// Drops the hover target and preview when the pointer leaves the hovered node or the map.
    pub(super) fn clear_graph_hover(&mut self, cx: &mut Context<Self>) {
        let had_hover = self.graph.as_mut().is_some_and(|g| {
            let had = g.hovered.is_some() || g.preview.is_some();
            g.hovered = None;
            g.preview = None;
            had
        });
        if had_hover {
            cx.notify();
        }
    }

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
    /// The note a local graph is drawn around: the open one, or the last tab's when this tab has none.
    fn graph_centre(&self) -> Option<String> {
        self.open_ref()
            .or_else(|| {
                self.tabs
                    .tabs()
                    .iter()
                    .rev()
                    .find_map(|tab| tab.payload.open.as_ref())
            })
            .map(|open| open.path.as_str().to_string())
    }

    pub(super) fn toggle_local(&mut self, cx: &mut Context<Self>) {
        // REQ-GRPH-2: the graph tab itself has no open note, so fall back to the note tab it replaced.
        // Without this, clicking Local from the graph only logged a toggle and changed nothing.
        let centre = self.graph_centre();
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
                    self.status = self.msg("graph.local_needs_note");
                    cx.notify();
                    return;
                }
            },
        };
        let whole = matches!(next, graphview::Scope::Global);
        g.scope = next;
        self.status.clear();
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

    /// MENU-2 item 4 (D287): the Graph menu's "Whole vault" row. `toggle_local` flips whichever
    /// scope is shown, so it cannot express "go back to the whole vault" on its own: from the
    /// whole vault it would turn local back on. This row sets the global scope and nothing else.
    /// The graph row that opens the tab is unguarded; this one needs a graph open (D281).
    pub(super) fn show_whole_vault(&mut self, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Graph, "whole vault") {
            return;
        }
        let already_global = self
            .graph
            .as_ref()
            .is_some_and(|g| matches!(g.scope, graphview::Scope::Global));
        if already_global {
            self.log.event("graph", "already showing the whole vault");
            return;
        }
        if let Some(g) = self.graph.as_mut() {
            g.scope = graphview::Scope::Global;
        }
        self.log.event("graph", "whole-vault scope");
        self.refresh_graph(cx);
    }

    /// MENU-2 item 4 (D287): the Graph menu's "Filter by name…" and "Filter by tag…" rows. They
    /// reuse the filter row's own boxes (D95) instead of a second pair: the row is opened when it is
    /// closed, and the caret goes into the asked box. Guarded like the other graph leaves, because
    /// the palette reaches this without drawing a menu.
    pub(super) fn open_graph_filter(
        &mut self,
        tags: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.surface_ready(
            TabView::Graph,
            if tags { "tag filter" } else { "name filter" },
        ) {
            return;
        }
        if !self.graph.as_ref().is_some_and(|g| g.filters_open) {
            // `toggle_graph_filters` makes both boxes the first time and focuses the name box.
            self.toggle_graph_filters(window, cx);
        }
        let box_ = self.graph.as_ref().and_then(|g| {
            if tags {
                g.tag_box.clone()
            } else {
                g.text_box.clone()
            }
        });
        if let Some(box_) = box_ {
            box_.update(cx, |box_, cx| box_.focus(window, cx));
        }
        self.log.event(
            "graph",
            if tags {
                "tag filter opened"
            } else {
                "name filter opened"
            },
        );
        cx.notify();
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

    /// MENU-2: the map/list switch, callable from the View ▸ Graph submenu. The toolbar drew it in an
    /// inline closure, so the menu would otherwise need a second copy of the same four lines.
    pub(super) fn graph_set_list(&mut self, list: bool, cx: &mut Context<Self>) {
        self.log
            .event("graph", if list { "list view" } else { "map view" });
        if let Some(g) = self.graph.as_mut() {
            g.list = list;
        }
        cx.notify();
    }

    /// The four graph filters (MENU-2), one method each for the same reason as `graph_set_list`.
    pub(super) fn graph_toggle_orphans(&mut self, cx: &mut Context<Self>) {
        self.log.event("graph", "orphans filter");
        self.edit_graph_filter(|f, _| f.orphans = !f.orphans, cx);
    }

    pub(super) fn graph_toggle_attachments(&mut self, cx: &mut Context<Self>) {
        self.log.event("graph", "attachments filter");
        self.edit_graph_filter(|f, _| f.attachments = !f.attachments, cx);
    }

    pub(super) fn graph_toggle_unresolved(&mut self, cx: &mut Context<Self>) {
        self.log.event("graph", "unresolved filter");
        self.edit_graph_filter(|f, _| f.unresolved = !f.unresolved, cx);
    }

    pub(super) fn graph_toggle_folder(&mut self, cx: &mut Context<Self>) {
        self.log.event("graph", "folder filter");
        self.edit_graph_filter(
            |f, folder| f.folder = if f.folder.is_some() { None } else { folder },
            cx,
        );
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
        let flags: &[&str] = if self.graph_centre().is_some() {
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
            self.status = self.msg("graph.local_needs_note");
            cx.notify();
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
        let direction_key = match direction {
            Direction::Both => "graph.both",
            Direction::Outgoing => "graph.outgoing",
            Direction::Incoming => "graph.incoming",
        };
        let less = self.button(
            "graph-less",
            Content::Label(self.msg("graph.less")),
            Variant::Secondary,
            Size::Md,
            ButtonState::disabled(depth <= 1),
            act(|this, _window, cx| {
                this.log.event("graph", "less depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = depth.saturating_sub(1).max(1);
                    }
                });
            }),
            cx,
        );
        let more = self.button(
            "graph-more",
            Content::Label(self.msg("graph.more")),
            Variant::Secondary,
            Size::Md,
            ButtonState::disabled(depth >= graphview::MAX_DEPTH),
            act(|this, _window, cx| {
                this.log.event("graph", "more depth");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = (*depth + 1).min(graphview::MAX_DEPTH);
                    }
                });
            }),
            cx,
        );
        let direction_button = self.button(
            "graph-direction",
            Content::Label(self.msg(direction_key)),
            Variant::Secondary,
            Size::Md,
            ButtonState::default(),
            act(|this, _window, cx| {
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
            }),
            cx,
        );
        let pin_button = self.button(
            "graph-pin",
            Content::Label(self.msg("graph.pin")),
            Variant::Toggle,
            Size::Md,
            ButtonState::on(pinned),
            act(|this, _window, cx| {
                this.log.event("graph", "pin toggled");
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { pinned, .. } = s {
                        *pinned = !*pinned;
                    }
                });
            }),
            cx,
        );
        let depth_label = div()
            .h(px(26. * self.metrics.ui_scale))
            .px(px(6. * self.metrics.ui_scale))
            .flex()
            .items_center()
            .text_size(TypeRole::Row.size(&self.metrics))
            .child(self.msgf("graph.depth", &[("n", &depth.to_string())]));
        Some(
            self.toolbar_group(
                &self.msg("graph.group_local"),
                vec![
                    less.into_any_element(),
                    depth_label.into_any_element(),
                    more.into_any_element(),
                    direction_button.into_any_element(),
                    pin_button.into_any_element(),
                ],
                true,
            )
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
        let local = matches!(view.scope, graphview::Scope::Local { .. });
        let status = if view.pending {
            self.msg("graph.laying_out")
        } else if let Some(n) = &view.notice {
            self.msgf("graph.large_notice", &[("nodes", &n.nodes.to_string())])
        } else {
            String::new()
        };
        let controls = self.local_controls(view, cx);
        let orphans_on = view.filter.orphans;
        let attachments_on = view.filter.attachments;
        let unresolved_on = view.filter.unresolved;
        let folder_on = view.filter.folder.is_some();
        // SURF-5: one Toggle look for every on/off control (VIS-2 removed the pink "on" fill).
        let toggle = |this: &Self,
                      id: &'static str,
                      key: &str,
                      on: bool,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            this.button(
                id,
                Content::Label(this.msg(key)),
                Variant::Toggle,
                Size::Md,
                ButtonState::on(on),
                action,
                cx,
            )
            .into_any_element()
        };
        let view_group = vec![
            toggle(
                self,
                "graph-map",
                "graph.map",
                !list,
                act(|this, _window, cx| this.graph_set_list(false, cx)),
                cx,
            ),
            toggle(
                self,
                "graph-list",
                "graph.list",
                list,
                act(|this, _window, cx| this.graph_set_list(true, cx)),
                cx,
            ),
            toggle(
                self,
                "graph-local",
                "graph.local",
                local,
                act(|this, _window, cx| this.toggle_local(cx)),
                cx,
            ),
        ];
        let filter_group = vec![
            toggle(
                self,
                "graph-filter-orphans",
                "graph.filter_orphans",
                orphans_on,
                act(|this, _window, cx| this.graph_toggle_orphans(cx)),
                cx,
            ),
            toggle(
                self,
                "graph-filter-attachments",
                "graph.filter_attachments",
                attachments_on,
                act(|this, _window, cx| this.graph_toggle_attachments(cx)),
                cx,
            ),
            toggle(
                self,
                "graph-filter-unresolved",
                "graph.filter_unresolved",
                unresolved_on,
                act(|this, _window, cx| this.graph_toggle_unresolved(cx)),
                cx,
            ),
            toggle(
                self,
                "graph-filter-folder",
                "graph.filter_folder",
                folder_on,
                act(|this, _window, cx| this.graph_toggle_folder(cx)),
                cx,
            ),
            toggle(
                self,
                "graph-filters",
                "graph.filters",
                filters_open,
                act(|this, window, cx| {
                    this.log.event("graph", "filters toggled");
                    this.toggle_graph_filters(window, cx);
                }),
                cx,
            ),
        ];
        let close_button = self.button(
            "graph-close",
            Content::Label(self.msg("graph.close")),
            Variant::Ghost,
            Size::Md,
            ButtonState::default(),
            act(|this, window, cx| {
                this.log.event("graph", "closed the graph");
                this.close_graph_tab(window, cx);
            }),
            cx,
        );
        let mut zoom_button = |id: &'static str, content, tip: &str, action| {
            let state = ButtonState::default().tip(self.msg(tip));
            self.button(id, content, Variant::Ghost, Size::Md, state, action, cx)
                .into_any_element()
        };
        let zoom_buttons = [
            zoom_button(
                "graph-zoom-out",
                Content::Label("−".to_string()),
                "graph.zoom_out",
                act(|this, _window, cx| this.graph_zoom(0.8, cx)),
            ),
            zoom_button(
                "graph-zoom-in",
                Content::Label("+".to_string()),
                "graph.zoom_in",
                act(|this, _window, cx| this.graph_zoom(1.25, cx)),
            ),
            zoom_button(
                "graph-fit",
                Content::Label(self.msg("graph.fit")),
                "graph.fit_tip",
                act(|this, _window, cx| {
                    this.log.event("graph", "fit");
                    if let Some(graph) = this.graph.as_mut() {
                        graph.viewport = Viewport::default();
                    }
                    cx.notify();
                }),
            ),
        ];
        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .gap_y(px(4.))
            .px(px(8.))
            .pt(px(4.))
            .pb(px(6.))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(self.toolbar_group(&self.msg("graph.group_view"), view_group, false))
            .child(self.toolbar_group(&self.msg("graph.group_filter"), filter_group, true))
            .children(controls)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(TypeRole::Caption.size(&self.metrics))
                            .text_color(rgb(p.muted))
                            .child(status),
                    )
                    .child(close_button),
            );
        let filter_row: Option<Div> = if filters_open {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(12.))
                .py(px(4.))
                .bg(rgb(p.chrome))
                .border_b_1()
                .border_color(rgb(p.border));
            for filter in [&filter_boxes.0, &filter_boxes.1].into_iter().flatten() {
                row = row.child(self.filter_box(filter, cx));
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
        // The preview lies over the map and must not move it: otherwise the node slides out from under the
        // pointer and the click lands on empty space (found by the graph XTEST).
        let unit = self.metrics.ui_scale;
        let preview = (!list && !preview_text.is_empty()).then(|| {
            div()
                .absolute()
                .top(px(8. * unit))
                .left(px(8. * unit))
                .max_w(px(420. * unit))
                .max_h(px(100. * unit))
                .overflow_hidden()
                .px(px(12. * unit))
                .py(px(8. * unit))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .child(preview_text)
        });
        let lone = view.data.nodes.len() == 1 && view.data.edges.is_empty();
        let message = if view.data.nodes.is_empty() {
            Some("graph.nothing")
        } else {
            (local && lone).then_some("graph.no_links")
        };
        let alone = message.filter(|_| !list).map(|text| {
            div()
                .absolute()
                .top(px(24. * unit))
                .w_full()
                .flex()
                .justify_center()
                .text_color(rgb(p.muted))
                .child(self.msg(text))
        });
        let zoom = (!list).then(|| {
            div()
                .absolute()
                .bottom(px(12. * unit))
                .left(px(12. * unit))
                .occlude()
                // D234: the map under it does not get these presses, so they are logged here.
                .capture_any_mouse_down(cx.listener(|this, ev, _, _| this.note_press(ev)))
                .flex()
                .flex_row()
                .gap(px(4. * unit))
                .bg(rgb(p.background))
                .children(zoom_buttons)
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
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .child(body)
                    .children(alone)
                    .children(preview)
                    .children(zoom),
            )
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
        let fit = graph_fit(positions, map_w, map_h, self.metrics.ui_scale);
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
        // SURF-5 (D260): measured with CommitMono's advance at the label size (wide characters one em), placed
        // most-linked first, never over a node's circle, and kept inside the map.
        let label_size = f32::from(TypeRole::Row.size(&self.metrics));
        let unit = self.metrics.ui_scale;
        // D358: each label sits on a surface-coloured backing so dense labels stay legible over
        // edges and the map ground; reserve its 2 px side padding in placement too.
        let label_pad = 2.0 * unit;
        let label_widths: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| {
                n.label
                    .chars()
                    .map(|c| if (c as u32) >= 0x2E80 { 1.0 } else { 0.56 })
                    .sum::<f32>()
                    * label_size
                    + 2.0 * label_pad
            })
            .collect();
        let label_nodes: Vec<(f32, f32, f32)> = screen
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    p.map_or(-1000.0, |q| q.0),
                    p.map_or(-1000.0, |q| q.1),
                    radii[i],
                )
            })
            .collect();
        let mut degree = vec![0usize; data.nodes.len()];
        for e in &data.edges {
            for end in [&e.from, &e.to] {
                if let Some(k) = data.nodes.iter().position(|n| &n.id == end) {
                    degree[k] += 1;
                }
            }
        }
        let mut order: Vec<usize> = (0..data.nodes.len())
            .filter(|&i| screen[i].is_some())
            .collect();
        order.sort_by(|&a, &b| degree[b].cmp(&degree[a]).then(a.cmp(&b)));
        let label_boxes = graphview::place_labels_ranked(
            &label_nodes,
            &label_widths,
            label_size * 1.45,
            &order,
            (map_w, map_h),
        );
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
            move |bounds, window, _cx| {
                // SURF-5: the surface fills the pane. Nodes are placed in the size measured here
                // on the previous frame; when it changes, render the view again so both agree.
                let measured = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                let known = map_size.get();
                if measured.0 > 1.0
                    && measured.1 > 1.0
                    && ((measured.0 - known.0).abs() > 0.5 || (measured.1 - known.1).abs() > 0.5)
                {
                    map_size.set(measured);
                    // A notice sent while the window draws is dropped, so it goes out after the frame.
                    window.on_next_frame(move |_window, cx| cx.notify(me));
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
                self.clickable_event(
                    ("graph-node", i),
                    Rc::new(
                        move |this: &mut RootView,
                              ev: &ClickEvent,
                              window: &mut Window,
                              cx: &mut Context<RootView>| {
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
                        },
                    ),
                    cx,
                )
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
                .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                    if *inside {
                        if this
                            .graph
                            .as_ref()
                            .is_some_and(|g| g.hovered.as_deref() != Some(hover_id.as_str()))
                        {
                            this.set_graph_hover(hover_id.clone(), cx);
                        }
                    } else if this
                        .graph
                        .as_ref()
                        .is_some_and(|g| g.hovered.as_deref() == Some(hover_id.as_str()))
                    {
                        this.clear_graph_hover(cx);
                    }
                }))
                .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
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
                        .px(px(label_pad))
                        .py(px(unit))
                        .rounded(self.metrics.radius())
                        .bg(rgb(p.background))
                        .text_color(rgb(label_colour))
                        .text_size(TypeRole::Row.size(&self.metrics))
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(node.label.clone())
                        .into_any_element(),
                );
            }
        }
        div()
            .id("graph-canvas-area")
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
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !*inside {
                    this.clear_graph_hover(cx);
                }
            }))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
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
                self.clickable(
                    ("graph-row", i),
                    act(move |this, window, cx| {
                        this.log.event("graph", &format!("row clicked {}", id));
                        this.open_graph_node(&id, window, cx);
                    }),
                    cx,
                )
                .role(Role::ListItem)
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
                .hover(move |s| s.bg(rgb(p.hover_fill)))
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
            .bg(rgb(p.chrome))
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
