//! The navigation panels: backlinks, tags, bases and tasks.
//!
//! Each panel builds its rows from the index and opens them through the shared row target, so the
//! four lists cannot invent different open behaviour.

use super::*;

impl RootView {
    /// Opens one of the navigation-panel tabs (backlinks, tags, tasks), building its rows from the index.
    pub(super) fn open_panel_tab(
        &mut self,
        view: TabView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab().view == view {
            return;
        }
        if self.focus_existing_tab(view, window, cx) {
            cx.notify();
            return;
        }
        let rows = match view {
            TabView::Backlinks => self.backlinks_rows(),
            TabView::Tags => self.tag_rows(),
            TabView::Tasks => self.task_rows(),
            TabView::Bases => self.bases_rows(),
            _ => Vec::new(),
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
            panel: None,
            foreign: None,
            view,
            collapsed: BTreeSet::new(),
        });
        let state = PanelState {
            rows,
            selected: None,
        };
        match view {
            TabView::Backlinks => self.backlinks = Some(state),
            TabView::Tags => self.tags = Some(state),
            TabView::Tasks => self.tasks = Some(state),
            TabView::Bases => self.bases = Some(state),
            _ => {}
        }
        self.log.event("panel", &format!("opened a {view:?} tab"));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Notes that link to the open note, with the link line as context (item 21).
    pub(super) fn backlinks_rows(&self) -> Vec<PanelRow> {
        let Some(path) = self.open_ref().map(|o| o.path.as_str().to_string()) else {
            return Vec::new();
        };
        self.with_session(|s| {
            s.index()
                .backlinks(&path)
                .into_iter()
                .map(|b| PanelRow {
                    label: b.source.clone(),
                    detail: b.snippet,
                    path: b.source,
                    line: 0,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Every tag with its note count, pointing at the first tagged note (item 22).
    pub(super) fn tag_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            let index = s.index();
            index
                .tags()
                .into_iter()
                .map(|tag| {
                    let first = index
                        .notes()
                        .into_iter()
                        .find(|n| n.tags.iter().any(|t| t == &tag.name))
                        .map(|n| n.path.as_str().to_string())
                        .unwrap_or_default();
                    PanelRow {
                        label: format!("#{}", tag.name),
                        detail: format!("{} notes", tag.notes),
                        path: first,
                        line: 0,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// A Bases-style table over the vault: every note with its typed frontmatter properties (item 13). Reading the
    /// index copies is enough; no note is parsed here and nothing is written.
    pub(super) fn bases_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            let index = s.index();
            index
                .notes()
                .into_iter()
                .map(|note| {
                    let props = index.properties(&note.path);
                    let detail = if props.is_empty() {
                        "no frontmatter".to_string()
                    } else {
                        props
                            .iter()
                            .take(6)
                            .map(|p| format!("{}: {}", p.key, property_text(&p.value)))
                            .collect::<Vec<_>>()
                            .join("   ")
                    };
                    PanelRow {
                        label: note.title,
                        detail,
                        path: note.path,
                        line: 0,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// All tasks in the vault, from the index's task rows through the tasks engine (item 25).
    pub(super) fn task_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            regolith_markdown_tasks::tasks_from_rows(&s.index().tasks())
                .into_iter()
                .map(|t| PanelRow {
                    label: format!(
                        "{} {}",
                        if t.task.is_done() { "[x]" } else { "[ ]" },
                        t.task.description
                    ),
                    detail: format!("{}:{}", t.path, t.line + 1),
                    path: t.path,
                    line: t.line,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// The panel state belongs to the tab, not to the window: taking and putting it back on tab change keeps
    /// a Backlinks/Tags/Tasks/Bases tab from showing another tab's rows (items 21/22/25, D179 audit).
    pub(super) fn take_panel(&mut self, view: TabView) -> Option<PanelState> {
        match view {
            TabView::Backlinks => self.backlinks.take(),
            TabView::Tags => self.tags.take(),
            TabView::Tasks => self.tasks.take(),
            TabView::Bases => self.bases.take(),
            _ => None,
        }
    }

    pub(super) fn put_panel(&mut self, view: TabView, state: Option<PanelState>) {
        match view {
            TabView::Backlinks => self.backlinks = state,
            TabView::Tags => self.tags = state,
            TabView::Tasks => self.tasks = state,
            TabView::Bases => self.bases = state,
            _ => {}
        }
    }

    pub(super) fn select_panel_row(&mut self, view: TabView, index: usize, cx: &mut Context<Self>) {
        let changed = match view {
            TabView::Backlinks => self.backlinks.as_mut(),
            TabView::Tags => self.tags.as_mut(),
            TabView::Tasks => self.tasks.as_mut(),
            TabView::Bases => self.bases.as_mut(),
            _ => None,
        };
        if let Some(state) = changed {
            state.selected = Some(index);
            self.log
                .event("panel", &format!("selected row {index} in {view:?}"));
        }
        cx.notify();
    }

    /// Opening a row jumps to its note at the recorded line (items 21/22/25).
    pub(super) fn open_panel_row(
        &mut self,
        view: TabView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = match view {
            TabView::Backlinks => self.backlinks.as_ref(),
            TabView::Tags => self.tags.as_ref(),
            TabView::Tasks => self.tasks.as_ref(),
            TabView::Bases => self.bases.as_ref(),
            _ => None,
        }
        .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned());
        let Some(row) = row else {
            self.status = "Select a row first".to_string();
            cx.notify();
            return;
        };
        if let Ok(path) = VaultPath::new(&row.path) {
            self.open_note(&path, cx);
            self.log
                .event("panel", &format!("opened {} from a row", row.path));
            if row.line > 0 {
                let text = self.editor().read(cx).text().to_string();
                let offset = text.lines().take(row.line).map(|l| l.len() + 1).sum();
                self.jump_to(offset, window, cx);
            }
        }
    }

    /// Toggles the selected task with the engine's verified edit (item 25, REQ-QRY-10).
    pub(super) fn toggle_panel_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .tasks
            .as_ref()
            .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned());
        let Some(row) = row else {
            self.status = "Select a task first".to_string();
            cx.notify();
            return;
        };
        if let Ok(path) = VaultPath::new(&row.path) {
            self.open_note(&path, cx);
            let text = self.editor().read(cx).text().to_string();
            let offset = text
                .lines()
                .take(row.line)
                .map(|l| l.len() + 1)
                .sum::<usize>();
            let end = text[offset.min(text.len())..]
                .find('\n')
                .map_or(text.len(), |i| offset + i);
            let line = &text[offset.min(text.len())..end];
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let today = Clock::from_unix(now, 0, Weekday::Monday).today;
            if let Ok(toggled) = regolith_markdown_tasks::toggle(line, today, &Default::default()) {
                let mut content = text.clone();
                content.replace_range(offset..end, &toggled.lines.join("\n"));
                self.editor().update(cx, |ed, cx| ed.set_text(content, cx));
                self.log
                    .event("tasks", &format!("toggled a task in {}", row.path));
                cx.notify();
            }
        }
        let _ = window;
    }

    /// Shared renderer for the navigation-panel tabs.
    pub(super) fn panel_pane(&mut self, view: TabView, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (title, state) = match view {
            TabView::Backlinks => (self.msg("menu.backlinks"), self.backlinks.as_ref()),
            TabView::Tags => (self.msg("menu.tags"), self.tags.as_ref()),
            TabView::Tasks => (self.msg("menu.tasks"), self.tasks.as_ref()),
            TabView::Bases => (self.msg("menu.bases"), self.bases.as_ref()),
            _ => (String::new(), None),
        };
        let Some(state) = state else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id(("panel-list", view as u32))
            .w(px(420.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("panel.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let label = row.label.clone();
            let detail = row.detail.clone();
            list = list.child(
                div()
                    .id(format!("panel-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.select_panel_row(view, i, cx)),
                    )
                    .child(label)
                    .child(div().text_color(rgb(p.muted)).child(detail)),
            );
        }
        let has_selection = state.selected.is_some();
        let mut detail =
            div()
                .id(("panel-detail", view as u32))
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_6()
                .child(div().text_size(self.metrics.text(3)).child(title))
                .child(
                    div()
                        .id(("panel-open", view as u32))
                        .role(Role::Button)
                        .aria_label(self.msg("panel.open_note"))
                        .px(px(12.))
                        .py(px(6.))
                        .w(px(180.))
                        .border_1()
                        .border_color(rgb(if has_selection { p.accent } else { p.border }))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_panel_row(view, window, cx)
                        }))
                        .child(self.msg("panel.open_note")),
                );
        if view == TabView::Tasks {
            detail = detail.child(
                div()
                    .id("panel-task-toggle")
                    .role(Role::Button)
                    .aria_label(self.msg("panel.toggle_task"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(180.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.toggle_panel_task(window, cx)),
                    )
                    .child(self.msg("panel.toggle_task")),
            );
        }
        div()
            .id(("panel-pane", view as u32))
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }
}
