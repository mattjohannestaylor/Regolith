//! The template picker: inserts a template into a note or makes a new note from one. Properties are
//! edited in the sidebar (D260).

use super::*;

impl RootView {
    /// Opens the template picker (item 24). The backend already implements expansion and insertion; the module
    /// `templates.rs` was orphaned with no action, menu or catalog entry. This wires it into a visible tab.
    pub(super) fn open_templates_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Templates {
            return;
        }
        self.template_target_view = self.open_ref().map(|o| o.view);
        let paths: Vec<String> = self
            .with_session(|s| {
                s.templates()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.as_str().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let rows: Vec<PanelRow> = crate::templates::template_choices(&paths, "")
            .into_iter()
            .map(|c| PanelRow {
                label: c.name,
                detail: c.path.clone(),
                path: c.path,
                line: 0,
                group: None,
            })
            .collect();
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
            view: TabView::Templates,
            collapsed: BTreeSet::new(),
        });
        // The first one is chosen, so that Enter alone is enough.
        let selected = (!rows.is_empty()).then_some(0);
        self.templates_panel = Some(PanelState {
            rows,
            selected,
            ..Default::default()
        });
        self.log.event("templates", "opened the template picker");
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn select_template(&mut self, index: usize, cx: &mut Context<Self>) {
        self.log
            .event("templates", &format!("selected template {index}"));
        if let Some(state) = self.templates_panel.as_mut() {
            state.selected = Some(index);
        }
        cx.notify();
    }

    /// Inserts the selected template at the caret of the note that was active before the picker opened.
    pub(super) fn insert_selected_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (path, view) = self
            .templates_panel
            .as_ref()
            .and_then(|s| s.selected.and_then(|i| s.rows.get(i)).cloned())
            .map(|r| (r.path, self.template_target_view))
            .unwrap_or_default();
        let (Some(path), Some(view)) = (VaultPath::new(&path).ok(), view) else {
            self.status = "Select a template with a note open first".to_string();
            cx.notify();
            return;
        };
        let result = self.with_session(|s| s.insert_template(view, &path));
        match result {
            Some(Ok(_)) => {
                self.status = format!("Inserted the template {}", path.as_str());
                self.log
                    .event("templates", &format!("inserted {}", path.as_str()));
                self.leave_templates(Some(view), window, cx);
            }
            Some(Err(e)) => {
                self.status = format!("Could not insert the template: {}", self.failure_text(&e))
            }
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
    }

    /// Close the picker, and show the note it was opened from.
    fn leave_templates(
        &mut self,
        back: Option<ViewId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = std::mem::take(&mut self.status);
        self.close_active_tab(window, cx);
        let note = self.tabs.tabs().iter().find_map(|t| {
            let open = t.payload.open.as_ref()?;
            (Some(open.view) == back).then_some(t.id)
        });
        if let Some(id) = note {
            self.switch_tab(id, window, cx);
        }
        self.status = status;
    }

    /// Keys in the picker: the arrows choose, Enter inserts (or makes a note, when no note was open), Escape goes
    /// back to the note.
    pub(super) fn templates_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.templates_panel.as_ref() else {
            return;
        };
        let (count, at) = (state.rows.len(), state.selected);
        match key {
            "down" if count > 0 => {
                self.select_template(at.map_or(0, |i| (i + 1).min(count - 1)), cx);
            }
            "up" if count > 0 => self.select_template(at.map_or(0, |i| i.saturating_sub(1)), cx),
            "enter" if self.template_target_view.is_some() => {
                self.insert_selected_template(window, cx);
            }
            "enter" => self.new_note_from_selected_template(cx),
            "escape" => self.leave_templates(self.template_target_view, window, cx),
            _ => {}
        }
    }

    /// Creates a new note from the selected template and opens it.
    pub(super) fn new_note_from_selected_template(&mut self, cx: &mut Context<Self>) {
        let path = self.templates_panel.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.rows.get(i))
                .map(|r| r.path.clone())
        });
        let (Some(template), Some(window_id)) = (path, self.window_id) else {
            self.status = "Select a template first".to_string();
            cx.notify();
            return;
        };
        let Ok(template) = VaultPath::new(&template) else {
            return;
        };
        let taken: Vec<VaultPath> = self
            .with_session(|s| s.list_files().unwrap_or_default())
            .unwrap_or_default()
            .into_iter()
            .map(|file| file.path)
            .collect();
        let Some(target) = safety::untitled_path("", &taken) else {
            return;
        };
        let result = self.with_session(|s| s.new_note_from_template(window_id, &target, &template));
        match result {
            Some(Ok(opened)) => {
                self.refresh_files();
                self.deferred
                    .push(Deferred::OpenNote(opened.path.clone(), None));
                self.status = format!("Created {} from the template", target.as_str());
                self.log.event(
                    "templates",
                    &format!("created a note from {}", template.as_str()),
                );
            }
            Some(Err(e)) => {
                self.status = format!("Could not create the note: {}", self.failure_text(&e))
            }
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
    }

    /// The template picker (D260, plan §9.2): a title with Insert at the caret and New note from template on the
    /// right (both disabled until a template is chosen), then one full-width row per template: its name, with its
    /// folder as the second line.
    pub(super) fn templates_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.templates_panel.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("templates.none_open"))
                .into_any_element();
        };
        let has_selection = state.selected.is_some();
        let has_note = self.template_target_view.is_some();
        let header = div()
            .h(px(44. * self.metrics.ui_scale))
            .flex_none()
            .px(px(16. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(2))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(
                div()
                    .flex_1()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                    .child(self.msg("menu.templates").to_uppercase()),
            )
            .child(self.button(
                "template-insert",
                Content::Label(self.msg("templates.insert")),
                Variant::Primary,
                Size::Sm,
                if has_note {
                    ButtonState::disabled(!has_selection)
                } else {
                    ButtonState::disabled(true).tip(self.msg("menu.reason.no_note"))
                },
                act(|this, window, cx| this.insert_selected_template(window, cx)),
                cx,
            ))
            .child(self.button(
                "template-new-note",
                Content::Label(self.msg("templates.new_note")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::disabled(!has_selection),
                act(|this, _window, cx| this.new_note_from_selected_template(cx)),
                cx,
            ));
        let mut list = div()
            .id("template-list")
            .flex_1()
            .overflow_y_scroll()
            .px(px(8.))
            .flex()
            .flex_col();
        if state.rows.is_empty() {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("templates.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let label = row.label.clone();
            let folder = row
                .detail
                .rsplit_once('/')
                .map_or(String::new(), |(folder, _)| folder.to_string());
            list = list.child(
                self.list_row(
                    format!("template-row-{i}"),
                    true,
                    chosen,
                    act(move |this, _window, cx| this.select_template(i, cx)),
                    cx,
                )
                .role(Role::ListItem)
                .aria_label(label.clone())
                .aria_selected(chosen)
                .child(self.row_text(label, Some(folder))),
            );
        }
        div()
            .id("template-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }
}
