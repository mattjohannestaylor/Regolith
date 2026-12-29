//! The Calendar and Todo views: the vault's appointments and tasks gathered by day and by note.
//!
//! Both views are read-only over the index except for a task's one-line checkbox toggle, which
//! goes through the same verified edit as the Tasks panel (`toggle_block_task`). The modal and
//! temporal state (a scheduled date or time, whether it is before or after today) never gates a
//! toggle or row here.
//!
//! Appointment syntax is the tasks crate's: ordinary Markdown lines the index reports through
//! `Index::appointments()`, parsed into `Appointment` values (a date, an optional start/end time, a
//! title and tags). This view only displays them; creating or editing an appointment is not offered
//! by the calendar.

use super::*;
use regolith_markdown_tasks::{CalendarEntry, CalendarFilter, CalendarKind, TaskScope, Weekday};

fn task_scope_name(scope: TaskScope) -> &'static str {
    match scope {
        TaskScope::Open => "Open",
        TaskScope::Done => "Done",
        TaskScope::All => "All",
    }
}

fn month_name_key(month: u8) -> &'static str {
    match month {
        1 => "calendar.month_1",
        2 => "calendar.month_2",
        3 => "calendar.month_3",
        4 => "calendar.month_4",
        5 => "calendar.month_5",
        6 => "calendar.month_6",
        7 => "calendar.month_7",
        8 => "calendar.month_8",
        9 => "calendar.month_9",
        10 => "calendar.month_10",
        11 => "calendar.month_11",
        _ => "calendar.month_12",
    }
}

fn weekday_name_key(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "calendar.weekday_monday",
        Weekday::Tuesday => "calendar.weekday_tuesday",
        Weekday::Wednesday => "calendar.weekday_wednesday",
        Weekday::Thursday => "calendar.weekday_thursday",
        Weekday::Friday => "calendar.weekday_friday",
        Weekday::Saturday => "calendar.weekday_saturday",
        Weekday::Sunday => "calendar.weekday_sunday",
    }
}

impl RootView {
    /// The month heading, `December 2026`, from the catalog's month names.
    pub(super) fn calendar_month_label(&self, date: regolith_markdown_tasks::Date) -> String {
        let month = self.msg(month_name_key(date.month));
        let year = date.year.to_string();
        self.msgf(
            "calendar.month_heading",
            &[("month", month.as_str()), ("year", year.as_str())],
        )
    }

    fn calendar_step_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(state) = self.calendar.as_mut() {
            state.date = crate::surfaces::add_months(state.date, delta);
        }
        self.log.event(
            "calendar",
            if delta < 0 {
                "prev month"
            } else {
                "next month"
            },
        );
        cx.notify();
    }

    fn calendar_go_today(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.calendar.as_mut() {
            state.date = crate::surfaces::today_date();
        }
        self.log.event("calendar", "today");
        cx.notify();
    }

    fn toggle_calendar_appointments(&mut self, cx: &mut Context<Self>) {
        let on = if let Some(state) = self.calendar.as_mut() {
            state.show_appointments = !state.show_appointments;
            state.show_appointments
        } else {
            false
        };
        self.log.event(
            "calendar",
            &format!("appointments {}", if on { "on" } else { "off" }),
        );
        cx.notify();
    }

    fn toggle_calendar_tasks(&mut self, cx: &mut Context<Self>) {
        let on = if let Some(state) = self.calendar.as_mut() {
            state.show_tasks = !state.show_tasks;
            state.show_tasks
        } else {
            false
        };
        self.log.event(
            "calendar",
            &format!("tasks {}", if on { "on" } else { "off" }),
        );
        cx.notify();
    }

    fn set_calendar_scope(&mut self, scope: TaskScope, cx: &mut Context<Self>) {
        if let Some(state) = self.calendar.as_mut() {
            state.task_scope = scope;
        }
        self.log
            .event("calendar", &format!("showing {}", task_scope_name(scope)));
        cx.notify();
    }

    fn set_todo_scope(&mut self, scope: TaskScope, cx: &mut Context<Self>) {
        if let Some(state) = self.todo.as_mut() {
            state.task_scope = scope;
        }
        self.log
            .event("todo", &format!("showing {}", task_scope_name(scope)));
        cx.notify();
    }

    /// Open a calendar or todo row's note and jump to its line, logging on the view's own domain.
    fn open_note_row_at_line(
        &mut self,
        path: String,
        line: usize,
        domain: &'static str,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.log.event(domain, &format!("{action} {path}"));
        if let Ok(vp) = VaultPath::new(&path) {
            self.open_note(&vp, cx);
            if line > 0 {
                let text = self.editor().read(cx).text().to_string();
                let offset = crate::surfaces::line_offset(&text, line);
                self.jump_to(offset, window, cx);
            }
        }
    }

    /// Toggle the task at `(path, line)` through the same verified one-line edit the Tasks panel
    /// uses. The task's schedule never gates the toggle.
    fn toggle_task_at(
        &mut self,
        path: &str,
        line: usize,
        domain: &'static str,
        cx: &mut Context<Self>,
    ) {
        let task = self
            .with_session(|s| crate::surfaces::vault_tasks(&*s))
            .unwrap_or_default()
            .into_iter()
            .find(|t| t.path == path && t.line == line);
        let Some(task) = task else {
            self.log.event(domain, &format!("task not found in {path}"));
            cx.notify();
            return;
        };
        if self.toggle_block_task(&task, cx) {
            self.log.event(domain, &format!("toggled task in {path}"));
        }
        cx.notify();
    }

    fn calendar_source_detail(&self, path: &str, line: usize, key: &str) -> String {
        let note = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".md");
        let line = (line + 1).to_string();
        self.msgf(key, &[("note", note), ("line", line.as_str())])
    }

    fn calendar_entry_title(&self, entry: &CalendarEntry) -> String {
        if matches!(&entry.kind, CalendarKind::Task) {
            entry
                .task
                .as_ref()
                .map(|t| t.description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| entry.title.clone())
        } else if entry.title.is_empty() {
            entry.text.clone()
        } else {
            entry.title.clone()
        }
    }

    fn calendar_time_text(&self, entry: &CalendarEntry) -> Option<String> {
        let start = entry.start.as_ref().map(|t| t.clone().format());
        let end = entry.end.as_ref().map(|t| t.clone().format());
        match (start, end) {
            (Some(start), Some(end)) => Some(self.msgf(
                "calendar.time_range",
                &[("start", start.as_str()), ("end", end.as_str())],
            )),
            (Some(start), None) => Some(start),
            (None, _) if matches!(&entry.kind, CalendarKind::Appointment) => {
                Some(self.msg("calendar.all_day"))
            }
            _ => None,
        }
    }

    /// The Calendar tab: a month agenda of appointments and tasks for the selected month.
    pub(super) fn calendar_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let Some(state) = self.calendar.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let date = state.date;
        let show_appointments = state.show_appointments;
        let show_tasks = state.show_tasks;
        let task_scope = state.task_scope;
        let filter_input = state.filter.clone();
        let query = filter_input
            .as_ref()
            .map(|filter| filter.read(cx).text(cx))
            .unwrap_or_default();
        let (from, to) = crate::surfaces::month_bounds(date);
        let appointments = self
            .with_session(|s| crate::surfaces::vault_appointments(&*s))
            .unwrap_or_default();
        let tasks = self
            .with_session(|s| crate::surfaces::vault_tasks(&*s))
            .unwrap_or_default();
        let filter = CalendarFilter {
            show_appointments,
            show_tasks,
            task_scope,
            query: query.clone(),
            tag: None,
        };
        let days = regolith_markdown_tasks::calendar_days(&appointments, &tasks, from, to, &filter);
        let month_label = self.calendar_month_label(date);

        let header = div()
            .h(px(44. * unit))
            .flex_none()
            .px(px(16. * unit))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4. * unit))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .text_size(TypeRole::PageTitle.size(&self.metrics))
            .font_weight(TypeRole::PageTitle.weight(&self.metrics))
            .child(self.msg("menu.calendar").to_uppercase())
            .child(div().flex_1())
            .child(self.button(
                "calendar-prev",
                Content::Label(self.msg("calendar.prev")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                act(|this, _window, cx| this.calendar_step_month(-1, cx)),
                cx,
            ))
            .child(self.button(
                "calendar-today",
                Content::Label(self.msg("calendar.today")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                act(|this, _window, cx| this.calendar_go_today(cx)),
                cx,
            ))
            .child(self.button(
                "calendar-next",
                Content::Label(self.msg("calendar.next")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                act(|this, _window, cx| this.calendar_step_month(1, cx)),
                cx,
            ))
            .children(
                filter_input
                    .as_ref()
                    .map(|filter| self.filter_box(filter, cx)),
            )
            .child(self.button(
                "calendar-show-appointments",
                Content::Label(self.msg("calendar.appointments")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(show_appointments),
                act(|this, _window, cx| this.toggle_calendar_appointments(cx)),
                cx,
            ))
            .child(self.button(
                "calendar-show-tasks",
                Content::Label(self.msg("calendar.tasks")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(show_tasks),
                act(|this, _window, cx| this.toggle_calendar_tasks(cx)),
                cx,
            ))
            .child(self.calendar_scope_button("calendar-open", TaskScope::Open, task_scope, cx))
            .child(self.calendar_scope_button("calendar-done", TaskScope::Done, task_scope, cx))
            .child(self.calendar_scope_button("calendar-all", TaskScope::All, task_scope, cx));

        let quiet = |text: String| {
            div()
                .px(px(16. * unit))
                .py(px(8. * unit))
                .text_color(rgb(p.muted))
                .child(text)
        };
        let mut list = div()
            .id("calendar-list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        list = list.child(
            div()
                .px(px(16. * unit))
                .pt(px(12. * unit))
                .pb(px(4. * unit))
                .text_size(TypeRole::PageTitle.size(&self.metrics))
                .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                .child(month_label),
        );
        if !days.iter().any(|day| !day.entries.is_empty()) {
            let key = if query.trim().is_empty() {
                "calendar.empty"
            } else {
                "calendar.no_match"
            };
            list = list.child(quiet(self.msg(key)));
        }
        let mut entry_index = 0usize;
        for day in &days {
            if day.entries.is_empty() {
                continue;
            }
            let weekday = self.msg(weekday_name_key(day.date.weekday()));
            let month = self.msg(month_name_key(day.date.month));
            let day_number = day.date.day.to_string();
            let heading = self.msgf(
                "calendar.day_heading",
                &[
                    ("weekday", weekday.as_str()),
                    ("month", month.as_str()),
                    ("day", day_number.as_str()),
                ],
            );
            list = list.child(
                div()
                    .px(px(16. * unit))
                    .pt(px(12. * unit))
                    .pb(px(4. * unit))
                    .text_size(TypeRole::PanelTitle.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(heading.to_uppercase()),
            );
            for entry in &day.entries {
                let idx = entry_index;
                entry_index += 1;
                let title = self.calendar_entry_title(entry);
                let time = self.calendar_time_text(entry);
                let source =
                    self.calendar_source_detail(&entry.path, entry.line, "calendar.source_line");
                let detail = match time {
                    Some(time) => self.msgf(
                        "calendar.entry_time_detail",
                        &[("time", time.as_str()), ("detail", source.as_str())],
                    ),
                    None => source,
                };
                if matches!(&entry.kind, CalendarKind::Task) {
                    let primary = format!("{} {}", if entry.done { "[x]" } else { "[ ]" }, title);
                    let toggle_path = entry.path.clone();
                    let open_path = entry.path.clone();
                    let line = entry.line;
                    let check = self.choice_row(
                        ("calendar-task-check", idx),
                        String::new(),
                        entry.done,
                        false,
                        Some(self.msg("panel.toggle_task")),
                        act(move |this, _window, cx| {
                            this.toggle_task_at(&toggle_path, line, "calendar", cx)
                        }),
                        cx,
                    );
                    let open = self
                        .list_row(
                            ("calendar-task-row", idx),
                            true,
                            false,
                            act(move |this, window, cx| {
                                this.open_note_row_at_line(
                                    open_path.clone(),
                                    line,
                                    "calendar",
                                    "open row",
                                    window,
                                    cx,
                                )
                            }),
                            cx,
                        )
                        .flex_1()
                        .role(Role::ListItem)
                        .aria_label(primary.clone())
                        .aria_selected(false);
                    let open = if entry.done {
                        open.child(self.done_text(primary, detail))
                    } else {
                        open.child(self.row_text(primary, Some(detail)))
                    };
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .pl(px(16. * unit))
                            .child(check)
                            .child(open),
                    );
                } else {
                    let open_path = entry.path.clone();
                    let line = entry.line;
                    let open = self
                        .list_row(
                            ("calendar-appointment", idx),
                            true,
                            false,
                            act(move |this, window, cx| {
                                this.open_note_row_at_line(
                                    open_path.clone(),
                                    line,
                                    "calendar",
                                    "opened",
                                    window,
                                    cx,
                                )
                            }),
                            cx,
                        )
                        .flex_1()
                        .role(Role::ListItem)
                        .aria_label(title.clone())
                        .aria_selected(false)
                        .child(self.row_text(title, Some(detail)));
                    list = list.child(div().px(px(8. * unit)).child(open));
                }
            }
        }
        div()
            .id("calendar-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn calendar_scope_button(
        &self,
        id: &'static str,
        scope: TaskScope,
        current: TaskScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = match scope {
            TaskScope::Open => "tasks.open",
            TaskScope::Done => "tasks.done",
            TaskScope::All => "tasks.all",
        };
        self.button(
            id,
            Content::Label(self.msg(label)),
            Variant::Toggle,
            Size::Sm,
            ButtonState::on(current == scope),
            act(move |this, _window, cx| this.set_calendar_scope(scope, cx)),
            cx,
        )
        .into_any_element()
    }

    /// The Todo tab: every note with tasks, as a list per note with checkbox rows.
    pub(super) fn todo_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let Some(state) = self.todo.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("panel.none_open"))
                .into_any_element();
        };
        let task_scope = state.task_scope;
        let filter_input = state.filter.clone();
        let query = filter_input
            .as_ref()
            .map(|filter| filter.read(cx).text(cx))
            .unwrap_or_default();
        let tasks = self
            .with_session(|s| crate::surfaces::vault_tasks(&*s))
            .unwrap_or_default();
        let lists = regolith_markdown_tasks::todo_lists(&tasks, task_scope, &query);

        let header = div()
            .h(px(44. * unit))
            .flex_none()
            .px(px(16. * unit))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4. * unit))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .text_size(TypeRole::PageTitle.size(&self.metrics))
            .font_weight(TypeRole::PageTitle.weight(&self.metrics))
            .child(self.msg("menu.todo").to_uppercase())
            .child(div().flex_1())
            .children(
                filter_input
                    .as_ref()
                    .map(|filter| self.filter_box(filter, cx)),
            )
            .child(self.todo_scope_button("todo-open", TaskScope::Open, task_scope, cx))
            .child(self.todo_scope_button("todo-done", TaskScope::Done, task_scope, cx))
            .child(self.todo_scope_button("todo-all", TaskScope::All, task_scope, cx));

        let quiet = |text: String| {
            div()
                .px(px(16. * unit))
                .py(px(8. * unit))
                .text_color(rgb(p.muted))
                .child(text)
        };
        let mut list = div()
            .id("todo-list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if lists.is_empty() {
            let key = if query.trim().is_empty() {
                "todo.empty"
            } else {
                "todo.no_match"
            };
            list = list.child(quiet(self.msg(key)));
        }
        let mut entry_index = 0usize;
        for group in &lists {
            let count = group.tasks.len().to_string();
            let heading = self.msgf(
                "todo.list_heading",
                &[
                    ("title", group.title.as_str()),
                    ("count", count.as_str()),
                    ("path", group.path.as_str()),
                ],
            );
            list = list.child(
                div()
                    .px(px(16. * unit))
                    .pt(px(12. * unit))
                    .pb(px(4. * unit))
                    .text_size(TypeRole::PanelTitle.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(heading.to_uppercase()),
            );
            for task in &group.tasks {
                let idx = entry_index;
                entry_index += 1;
                let done = task.task.is_done();
                let primary = format!(
                    "{} {}",
                    if done { "[x]" } else { "[ ]" },
                    task.task.description
                );
                let detail = self.calendar_source_detail(&task.path, task.line, "todo.source_line");
                let toggle_path = task.path.clone();
                let open_path = task.path.clone();
                let line = task.line;
                let check = self.choice_row(
                    ("todo-task-check", idx),
                    String::new(),
                    done,
                    false,
                    Some(self.msg("panel.toggle_task")),
                    act(move |this, _window, cx| {
                        this.toggle_task_at(&toggle_path, line, "todo", cx)
                    }),
                    cx,
                );
                let open = self
                    .list_row(
                        ("todo-row", idx),
                        true,
                        false,
                        act(move |this, window, cx| {
                            this.open_note_row_at_line(
                                open_path.clone(),
                                line,
                                "todo",
                                "open row",
                                window,
                                cx,
                            )
                        }),
                        cx,
                    )
                    .flex_1()
                    .role(Role::ListItem)
                    .aria_label(primary.clone())
                    .aria_selected(false);
                let open = if done {
                    open.child(self.done_text(primary, detail))
                } else {
                    open.child(self.row_text(primary, Some(detail)))
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .pl(px(16. * unit))
                        .child(check)
                        .child(open),
                );
            }
        }
        div()
            .id("todo-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn todo_scope_button(
        &self,
        id: &'static str,
        scope: TaskScope,
        current: TaskScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = match scope {
            TaskScope::Open => "tasks.open",
            TaskScope::Done => "tasks.done",
            TaskScope::All => "tasks.all",
        };
        self.button(
            id,
            Content::Label(self.msg(label)),
            Variant::Toggle,
            Size::Sm,
            ButtonState::on(current == scope),
            act(move |this, _window, cx| this.set_todo_scope(scope, cx)),
            cx,
        )
        .into_any_element()
    }
}
