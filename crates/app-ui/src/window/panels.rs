//! The navigation panels: backlinks, tags, frontmatter index and tasks.
//!
//! Each panel builds its rows from the index and opens them through the shared row target, so the
//! four lists cannot invent different open behaviour.

use super::*;
use crate::surfaces::{TaskGroup, TaskShow};

impl RootView {
    /// Opens one of the navigation-panel tabs (backlinks, tags, frontmatter index, tasks), building its rows from the index.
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
        if view == TabView::Tags {
            // Reopening the panel from a command shows every tag again rather than a stale filter.
            let filter = self.tags.as_ref().and_then(|s| s.tag_filter.clone());
            if filter.is_some() {
                let rows = self.tag_rows();
                if let Some(state) = self.tags.as_mut() {
                    state.tag_filter = None;
                    state.rows = rows;
                    state.selected = None;
                }
            }
        }
        let rows = match view {
            TabView::Tags => self.tag_rows(),
            TabView::Tasks => self.task_rows(),
            TabView::FrontmatterIndex => self.frontmatter_index_rows(),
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
        let placeholder = self.msg("panel.filter");
        let filter = cx.new(|cx| TextBox::new(placeholder, window, cx));
        cx.subscribe(
            &filter,
            |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                match event {
                    // The control, never the typed text.
                    TextBoxEvent::Changed => this.log.event("panel", "filter changed"),
                    TextBoxEvent::Cancel if source.read(cx).text(cx).is_empty() => {
                        this.note_find_refocus = true;
                    }
                    TextBoxEvent::Cancel => source.update(cx, |text, cx| text.set_text("", cx)),
                    _ => {}
                }
                cx.notify();
            },
        )
        .detach();
        match view {
            TabView::Tags => {
                self.tags = Some(PanelState {
                    filter: Some(filter),
                    rows,
                    selected: None,
                    table: None,
                    ..Default::default()
                })
            }
            TabView::Tasks => {
                self.tasks = Some(PanelState {
                    filter: Some(filter),
                    rows,
                    selected: None,
                    table: None,
                    ..Default::default()
                })
            }
            TabView::FrontmatterIndex => {
                let table = self.frontmatter_index();
                self.frontmatter_index = Some(PanelState {
                    filter: Some(filter),
                    rows,
                    selected: None,
                    table: Some(table),
                    ..Default::default()
                })
            }
            TabView::Calendar => {
                self.calendar = Some(CalendarState {
                    date: crate::surfaces::today_date(),
                    filter: Some(filter),
                    show_appointments: true,
                    show_tasks: true,
                    task_scope: regolith_markdown_tasks::TaskScope::Open,
                });
            }
            TabView::Todo => {
                self.todo = Some(TodoState {
                    filter: Some(filter),
                    task_scope: regolith_markdown_tasks::TaskScope::Open,
                });
            }
            _ => {}
        }
        self.log.event("panel", &format!("opened a {view:?} tab"));
        if view == TabView::Calendar {
            self.log.event("calendar", "opened");
        } else if view == TabView::Todo {
            self.log.event("todo", "opened");
        }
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
                    group: None,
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
                        group: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// The notes that carry one tag, for the Tags panel opened from a sidebar tag row.
    pub(super) fn tag_note_rows(&self, tag: &str) -> Vec<PanelRow> {
        self.with_session(|s| {
            s.index()
                .notes()
                .into_iter()
                .filter(|n| n.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)))
                .map(|n| PanelRow {
                    label: n.title.clone(),
                    detail: n.path.as_str().to_string(),
                    path: n.path.as_str().to_string(),
                    line: 0,
                    group: None,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Narrow the Tags panel to one tag, opening or focusing the tab first.
    pub(super) fn open_tag_panel(
        &mut self,
        tag: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_panel_tab(TabView::Tags, window, cx);
        let rows = self.tag_note_rows(tag);
        if let Some(state) = self.tags.as_mut() {
            state.tag_filter = Some(tag.to_string());
            state.rows = rows;
            state.selected = None;
        }
        self.log.event("panel", &format!("filtered tags to #{tag}"));
        cx.notify();
    }

    /// The frontmatter index over the vault: every note with its typed frontmatter properties (item 13). It reads
    /// the index, not Obsidian `.base` files; no note is parsed here and nothing is written.
    pub(super) fn frontmatter_index_rows(&self) -> Vec<PanelRow> {
        self.with_session(|s| {
            // D260: the template folder's notes are left out.
            crate::surfaces::frontmatter_index_notes(&*s)
                .into_iter()
                .map(|(note, props)| {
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
                        group: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// All tasks in the vault, from the index's task rows through the tasks engine (item 25).
    pub(super) fn task_rows(&self) -> Vec<PanelRow> {
        let show = self
            .tasks
            .as_ref()
            .map(|s| s.tasks_shown)
            .unwrap_or_default();
        let now = jiff::Zoned::now().date();
        let today = regolith_markdown_tasks::Date {
            year: i32::from(now.year()),
            month: now.month() as u8,
            day: now.day() as u8,
        };
        // D260: the template folder's tasks are left out.
        let tasks = self
            .with_session(|s| crate::surfaces::vault_tasks(&*s))
            .unwrap_or_default();
        crate::surfaces::listed_tasks(tasks, show, today)
            .into_iter()
            .map(|(group, t)| {
                // D260: `note title · line N`.
                let mut detail = format!(
                    "{} · line {}",
                    t.path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&t.path)
                        .trim_end_matches(".md"),
                    t.line + 1
                );
                let day = |d: regolith_markdown_tasks::Date| {
                    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
                };
                let done = t.task.done.filter(|_| group == TaskGroup::Done);
                let date = done
                    .map(|d| ("tasks.done_on", d))
                    .or(t.task.due.map(|d| ("tasks.due", d)))
                    .or(t.task.scheduled.map(|d| ("tasks.scheduled", d)));
                if let Some((message, date)) = date {
                    detail = format!("{} · {detail}", self.msgf(message, &[("date", &day(date))]));
                }
                PanelRow {
                    label: format!(
                        "{} {}",
                        if t.task.is_done() { "[x]" } else { "[ ]" },
                        t.task.description
                    ),
                    detail,
                    path: t.path,
                    line: t.line,
                    group: Some(group),
                }
            })
            .collect()
    }

    /// Open, Done or All in the Tasks view.
    fn show_tasks(&mut self, show: TaskShow, cx: &mut Context<Self>) {
        if let Some(state) = self.tasks.as_mut() {
            state.tasks_shown = show;
            state.selected = None;
        }
        self.log.event("tasks", &format!("showing {show:?}"));
        let rows = self.task_rows();
        if let Some(state) = self.tasks.as_mut() {
            state.rows = rows;
        }
        cx.notify();
    }

    fn task_buttons(&self, shown: TaskShow, cx: &mut Context<Self>) -> Div {
        let show = |show| act(move |this: &mut Self, _window, cx| this.show_tasks(show, cx));
        let (look, size) = (Variant::Toggle, Size::Sm);
        let on = |show| ButtonState::on(shown == show);
        let label = |text| Content::Label(self.msg(text));
        div()
            .flex()
            .flex_row()
            .gap(px(4.))
            .child(self.button(
                "tasks-open",
                label("tasks.open"),
                look,
                size,
                on(TaskShow::Open),
                show(TaskShow::Open),
                cx,
            ))
            .child(self.button(
                "tasks-done",
                label("tasks.done"),
                look,
                size,
                on(TaskShow::Done),
                show(TaskShow::Done),
                cx,
            ))
            .child(self.button(
                "tasks-all",
                label("tasks.all"),
                look,
                size,
                on(TaskShow::All),
                show(TaskShow::All),
                cx,
            ))
    }

    /// The panel state belongs to the tab, not to the window: taking and putting it back on tab change keeps
    /// a Backlinks/Tags/Tasks/Frontmatter Index tab from showing another tab's rows (items 21/22/25, D179 audit).
    pub(super) fn take_panel(&mut self, view: TabView) -> Option<PanelState> {
        match view {
            TabView::Tags => self.tags.take(),
            TabView::Tasks => self.tasks.take(),
            TabView::FrontmatterIndex => self.frontmatter_index.take(),
            _ => None,
        }
    }

    pub(super) fn put_panel(&mut self, view: TabView, state: Option<PanelState>) {
        match view {
            TabView::Tags => self.tags = state,
            TabView::Tasks => self.tasks = state,
            TabView::FrontmatterIndex => self.frontmatter_index = state,
            _ => {}
        }
    }

    pub(super) fn select_panel_row(&mut self, view: TabView, index: usize, cx: &mut Context<Self>) {
        let changed = match view {
            TabView::Tags => self.tags.as_mut(),
            TabView::Tasks => self.tasks.as_mut(),
            TabView::FrontmatterIndex => self.frontmatter_index.as_mut(),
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
            TabView::Tags => self.tags.as_ref(),
            TabView::Tasks => self.tasks.as_ref(),
            TabView::FrontmatterIndex => self.frontmatter_index.as_ref(),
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
                let offset = crate::surfaces::line_offset(&text, row.line);
                self.jump_to(offset, window, cx);
            }
        }
    }

    /// Open a panel row by its index: select it, then open its note (D260: a row opens on click).
    pub(super) fn open_panel_index(
        &mut self,
        view: TabView,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_panel_row(view, index, cx);
        self.open_panel_row(view, window, cx);
    }

    /// Toggle the task of a Tasks row in its note, where it is, without leaving the list (D260, SURF-3): the same
    /// verified one-line edit as a query card's checkbox, written and saved.
    pub(super) fn toggle_task_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.tasks.as_ref().and_then(|s| s.rows.get(index)).cloned() else {
            return;
        };
        let task = self
            .with_session(|s| crate::surfaces::vault_tasks(&*s))
            .unwrap_or_default()
            .into_iter()
            .find(|t| t.path == row.path && t.line == row.line);
        let Some(task) = task else {
            self.status = "That task moved; the list is refreshed".to_string();
            if let Some(state) = self.tasks.as_mut() {
                state.rows = Vec::new();
            }
            let rows = self.task_rows();
            if let Some(state) = self.tasks.as_mut() {
                state.rows = rows;
            }
            cx.notify();
            return;
        };
        if self.toggle_block_task(&task, cx) {
            self.log
                .event("tasks", &format!("toggled a task in {}", row.path));
            let rows = self.task_rows();
            if let Some(state) = self.tasks.as_mut() {
                state.rows = rows;
            }
        }
        cx.notify();
    }

    /// Sort the frontmatter index by a header (`None` is the Note column); a second click reverses it.
    pub(super) fn sort_frontmatter_index_by(
        &mut self,
        column: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.frontmatter_index.as_mut() {
            let ascending = !matches!(state.sort, Some((c, true)) if c == column);
            state.sort = Some((column, ascending));
            if let Some(table) = state.table.as_mut() {
                crate::surfaces::sort_frontmatter_index(table, column, ascending);
            }
            let name = column.map_or("note".to_string(), |c| {
                state
                    .table
                    .as_ref()
                    .and_then(|t| t.columns.get(c).cloned())
                    .unwrap_or_default()
            });
            self.log.event(
                "frontmatter",
                &format!(
                    "sorted by {name} {}",
                    if ascending { "ascending" } else { "descending" }
                ),
            );
        }
        cx.notify();
    }

    /// The frontmatter index of the vault, without template notes.
    pub(super) fn frontmatter_index(&self) -> crate::surfaces::FrontmatterIndex {
        self.with_session(|s| {
            crate::surfaces::frontmatter_index(&crate::surfaces::frontmatter_index_notes(&*s))
        })
        .unwrap_or_default()
    }

    /// Shared renderer for the navigation-panel tabs (D260, plan §9.2): a page title, then full-width rows that open
    /// on a click. Tasks rows start with a checkbox that toggles the task in its note; the frontmatter index is a
    /// table.
    pub(super) fn panel_pane(&mut self, view: TabView, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (title, state) = match view {
            TabView::Tags => {
                let title = match self.tags.as_ref().and_then(|s| s.tag_filter.as_deref()) {
                    Some(tag) => format!("{} · #{tag}", self.msg("menu.tags")),
                    None => self.msg("menu.tags"),
                };
                (title, self.tags.as_ref())
            }
            TabView::Tasks => (self.msg("menu.tasks"), self.tasks.as_ref()),
            TabView::FrontmatterIndex => (
                self.msg("menu.frontmatter_index"),
                self.frontmatter_index.as_ref(),
            ),
            _ => (String::new(), None),
        };
        let Some(state) = state else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let header = div()
            .h(px(44. * self.metrics.ui_scale))
            .flex_none()
            .px(px(16. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .text_size(TypeRole::PageTitle.size(&self.metrics))
            .font_weight(TypeRole::PageTitle.weight(&self.metrics))
            .child(title.to_uppercase())
            .child(div().flex_1())
            .gap(px(8. * self.metrics.ui_scale))
            .children(
                state
                    .filter
                    .as_ref()
                    .map(|filter| self.filter_box(filter, cx)),
            )
            .when(view == TabView::Tasks, |header| {
                header.child(self.task_buttons(state.tasks_shown, cx))
            });
        let filter = state
            .filter
            .as_ref()
            .map(|filter| filter.read(cx).text(cx))
            .unwrap_or_default();
        let (shown, total) = match state.table.as_ref() {
            Some(table) => crate::surfaces::matching_rows(&table.rows, &filter, |row| {
                std::iter::once(row.title.as_str())
                    .chain(std::iter::once(row.path.as_str()))
                    .chain(row.cells.iter().map(String::as_str))
            }),
            None => crate::surfaces::matching_rows(&state.rows, &filter, |row| {
                [row.label.as_str(), row.detail.as_str(), row.path.as_str()].into_iter()
            }),
        };
        let quiet = |text: String| {
            div()
                .px(px(16.))
                .py(px(8.))
                .text_color(rgb(p.muted))
                .child(text)
        };
        let mut list = div()
            .id(("panel-list", view as u32))
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if view == TabView::FrontmatterIndex
            && let Some(table) = state.table.as_ref()
        {
            list = list.child(self.frontmatter_index_grid(table, &shown, state.sort, cx));
        }
        if shown.is_empty() {
            let text = if filter.trim().is_empty() {
                "panel.empty"
            } else {
                "panel.no_match"
            };
            list = list.child(quiet(self.msg(text)));
        }
        if view != TabView::FrontmatterIndex {
            let mut group = None;
            for (i, row) in shown.iter().map(|&i| (i, &state.rows[i])) {
                let chosen = state.selected == Some(i);
                if row.group.is_some() && row.group != group {
                    group = row.group;
                    let (text, colour) = match row.group {
                        Some(TaskGroup::Overdue) => ("tasks.group_overdue", p.error),
                        Some(TaskGroup::Today) => ("tasks.group_today", p.text),
                        Some(TaskGroup::Later) => ("tasks.group_later", p.muted),
                        Some(TaskGroup::Done) => ("tasks.group_done", p.muted),
                        _ => ("tasks.group_no_date", p.muted),
                    };
                    list = list.child(
                        div()
                            .px(px(16. * self.metrics.ui_scale))
                            .pt(px(12. * self.metrics.ui_scale))
                            .pb(px(4. * self.metrics.ui_scale))
                            .text_size(TypeRole::PanelTitle.size(&self.metrics))
                            .text_color(rgb(colour))
                            .child(self.msg(text).to_uppercase()),
                    );
                }
                let (done, label) = match view {
                    TabView::Tasks => match (
                        row.label.strip_prefix("[x] "),
                        row.label.strip_prefix("[ ] "),
                    ) {
                        (Some(rest), _) => (Some(true), rest.to_string()),
                        (_, Some(rest)) => (Some(false), rest.to_string()),
                        _ => (None, row.label.clone()),
                    },
                    _ => (None, row.label.clone()),
                };
                let detail = row.detail.clone();
                let open = self
                    .list_row(
                        format!("panel-row-{i}"),
                        true,
                        chosen,
                        act(move |this, window, cx| this.open_panel_index(view, i, window, cx)),
                        cx,
                    )
                    .flex_1()
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .child(if row.group == Some(TaskGroup::Done) {
                        self.done_text(label.clone(), detail)
                    } else {
                        self.row_text(label.clone(), Some(detail))
                    });
                let line = match done {
                    Some(done) => div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .pl(px(16.))
                        .child(self.choice_row(
                            ("task-check", i),
                            String::new(),
                            done,
                            false,
                            Some(self.msg("panel.toggle_task")),
                            act(move |this, _window, cx| this.toggle_task_row(i, cx)),
                            cx,
                        ))
                        .child(open)
                        .into_any_element(),
                    None => div().px(px(8.)).child(open).into_any_element(),
                };
                list = list.child(line);
            }
        }
        if total > shown.len() {
            let numbers = [
                ("shown", shown.len().to_string()),
                ("total", total.to_string()),
            ];
            let numbers = numbers.each_ref().map(|(name, n)| (*name, n.as_str()));
            list = list.child(quiet(self.msgf("panel.more", &numbers)));
        }
        div()
            .id(("panel-pane", view as u32))
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    /// The frontmatter index (SURF-4): a header of sortable columns, 28 px rows with 1 px subtle dividers, empty
    /// cells where a note has no such key. It scrolls sideways when it is wider than the pane.
    fn frontmatter_index_grid(
        &self,
        table: &crate::surfaces::FrontmatterIndex,
        shown: &[usize],
        sort: Option<(Option<usize>, bool)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        const NOTE_W: f32 = 220.;
        const COL_W: f32 = 160.;
        let arrow = |column: Option<usize>| match sort {
            Some((c, asc)) if c == column => Some(if asc { "sort-asc" } else { "sort-desc" }),
            _ => None,
        };
        let mut head_cell = |id: usize, column: Option<usize>, text: String, w: f32| {
            self.clickable(
                ("frontmatter-index-sort", id),
                act(move |this, _window, cx| this.sort_frontmatter_index_by(column, cx)),
                cx,
            )
            .w(px(w * self.metrics.ui_scale))
            .flex_none()
            .h(px(28. * self.metrics.ui_scale))
            .px(px(8. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .text_size(TypeRole::PanelTitle.size(&self.metrics))
            .text_color(rgb(p.muted))
            .child(text.to_uppercase())
            .children(arrow(column).map(|icon| icon_element(icon, p.muted, 12.0)))
        };
        let mut head = div()
            .flex()
            .flex_row()
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(head_cell(
                0,
                None,
                self.msg("frontmatter_index.note"),
                NOTE_W,
            ));
        for (c, name) in table.columns.iter().enumerate() {
            head = head.child(head_cell(c + 1, Some(c), name.clone(), COL_W));
        }
        let mut grid = div().flex().flex_col().px(px(8.)).child(head);
        for (i, row) in shown.iter().map(|&i| (i, &table.rows[i])) {
            let path = row.path.clone();
            let mut line = self
                .clickable(
                    ("panel-row", i),
                    act(move |this, _window, cx| {
                        this.log
                            .event("panel", &format!("opened {path} from a row"));
                        if let Ok(vp) = VaultPath::new(&path) {
                            this.open_note(&vp, cx);
                        }
                    }),
                    cx,
                )
                .h(px(28. * self.metrics.ui_scale))
                .flex()
                .flex_row()
                .items_center()
                .border_b_1()
                .border_color(rgb(p.border_subtle))
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(p.hover_fill)))
                .text_size(TypeRole::Row.size(&self.metrics))
                .child(
                    div()
                        .w(px(NOTE_W * self.metrics.ui_scale))
                        .flex_none()
                        .px(px(8.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.title.clone()),
                );
            for cell in &row.cells {
                line = line.child(
                    div()
                        .w(px(COL_W * self.metrics.ui_scale))
                        .flex_none()
                        .px(px(8.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(rgb(p.text))
                        .child(cell.clone()),
                );
            }
            grid = grid.child(line);
        }
        div()
            .id("frontmatter-index-scroll")
            .overflow_x_scroll()
            .child(grid)
            .into_any_element()
    }
}
