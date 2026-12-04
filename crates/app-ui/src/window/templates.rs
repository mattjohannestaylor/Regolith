//! The template picker and the note property editor.
//!
//! Both are side-effect panes over vault data: one inserts a template into a note, the other edits
//! frontmatter through the document model.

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
        let rows = crate::templates::template_choices(&paths, "")
            .into_iter()
            .map(|c| PanelRow {
                label: c.name,
                detail: c.path.clone(),
                path: c.path,
                line: 0,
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
            panel: None,
            foreign: None,
            view: TabView::Templates,
            collapsed: BTreeSet::new(),
        });
        self.templates_panel = Some(PanelState {
            rows,
            selected: None,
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
    pub(super) fn insert_selected_template(&mut self, cx: &mut Context<Self>) {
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
            }
            Some(Err(e)) => self.status = format!("Could not insert the template: {e:?}"),
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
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
        let n = self
            .with_session(|s| s.list_files().map(|fs| fs.len()).unwrap_or(0))
            .unwrap_or(0);
        let target = match VaultPath::new(&format!("New note {n}.md")) {
            Ok(p) => p,
            Err(_) => return,
        };
        let result = self.with_session(|s| s.new_note_from_template(window_id, &target, &template));
        match result {
            Some(Ok(_)) => {
                self.status = format!("Created {} from the template", target.as_str());
                self.log.event(
                    "templates",
                    &format!("created a note from {}", template.as_str()),
                );
            }
            Some(Err(e)) => self.status = format!("Could not create the note: {e:?}"),
            None => self.status = "No vault is open".to_string(),
        }
        cx.notify();
    }

    /// The template picker: a searchable list (the quick-switcher matcher) with insert and new-note actions.
    pub(super) fn templates_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.templates_panel.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("templates.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id("template-list")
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
                    .child(self.msg("templates.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let label = row.label.clone();
            let detail = row.detail.clone();
            list = list.child(
                div()
                    .id(format!("template-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| this.select_template(i, cx)))
                    .child(label)
                    .child(div().text_color(rgb(p.muted)).child(detail)),
            );
        }
        let has_selection = state.selected.is_some();
        let detail = div()
            .id("template-detail")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("menu.templates")),
            )
            .child(
                div()
                    .id("template-insert")
                    .role(Role::Button)
                    .aria_label(self.msg("templates.insert"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(220.))
                    .border_1()
                    .border_color(rgb(if has_selection { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _window, cx| this.insert_selected_template(cx)),
                    )
                    .child(self.msg("templates.insert")),
            )
            .child(
                div()
                    .id("template-new-note")
                    .role(Role::Button)
                    .aria_label(self.msg("templates.new_note"))
                    .px(px(12.))
                    .py(px(6.))
                    .w(px(220.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.new_note_from_selected_template(cx)
                    }))
                    .child(self.msg("templates.new_note")),
            );
        div()
            .id("template-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Opens the Properties panel for the active note (item 23), reading frontmatter with the same syntax scanner
    /// the index uses. Nothing is written until the person edits a value.
    pub(super) fn open_properties_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Properties {
            return;
        }
        self.property_target_view = self.open_ref().map(|o| o.view);
        let text = self.editor().read(cx).text().to_string();
        let rows: Vec<PropertyRow> = scan(&text)
            .frontmatter
            .map(|fm| {
                fm.properties
                    .into_iter()
                    .map(|p| {
                        let kind = match &p.value {
                            regolith_markdown_syntax::PropertyValue::Text(_) => "text",
                            regolith_markdown_syntax::PropertyValue::List(_) => "list",
                            regolith_markdown_syntax::PropertyValue::Number(_) => "number",
                            regolith_markdown_syntax::PropertyValue::Checkbox(_) => "checkbox",
                            regolith_markdown_syntax::PropertyValue::Date(_) => "date",
                            regolith_markdown_syntax::PropertyValue::DateTime(_) => "date-time",
                            regolith_markdown_syntax::PropertyValue::Other(_) => "raw",
                        }
                        .to_string();
                        let value = text[p.lines.clone()].to_string();
                        PropertyRow {
                            key: p.key,
                            kind,
                            value,
                            lines: p.lines,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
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
            view: TabView::Properties,
            collapsed: BTreeSet::new(),
        });
        self.properties = Some(PropertyState {
            rows,
            selected: None,
            input: None,
        });
        self.log.event("properties", "opened the properties panel");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Selects a property and fills the value editor with its exact text.
    pub(super) fn select_property(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self
            .properties
            .as_ref()
            .and_then(|s| s.rows.get(index))
            .map(|r| r.value.clone());
        let Some(value) = value else { return };
        if let Some(key) = self
            .properties
            .as_ref()
            .and_then(|s| s.rows.get(index))
            .map(|r| r.key.clone())
        {
            self.log.event("properties", &format!("selected {key}"));
        }
        let input = cx.new(|cx| crate::textbox::TextBox::new("Property value", window, cx));
        input.update(cx, |box_, cx| box_.set_text(&value, cx));
        cx.subscribe(
            &input,
            move |this: &mut RootView, source, event: &crate::textbox::TextBoxEvent, cx| {
                if matches!(event, crate::textbox::TextBoxEvent::Submit) {
                    this.apply_property_edit(source.read(cx).text(cx), cx);
                }
            },
        )
        .detach();
        if let Some(state) = self.properties.as_mut() {
            state.selected = Some(index);
            state.input = Some(input.clone());
        }
        input.update(cx, |box_, cx| box_.focus(window, cx));
        cx.notify();
    }

    /// Applies the edited value as a targeted byte-range replacement (P2: never reparse and reserialize the note).
    pub(super) fn apply_property_edit(&mut self, value: String, cx: &mut Context<Self>) {
        // Take everything needed out of the panel state first, so the mutable borrow of the source tab below
        // does not overlap the immutable borrow of `self.properties`.
        let (start, end, key) = {
            let Some(state) = self.properties.as_ref() else {
                return;
            };
            let Some(index) = state.selected else { return };
            let Some(row) = state.rows.get(index) else {
                return;
            };
            (
                row.lines.start.min(row.lines.end),
                row.lines.end.max(row.lines.start),
                row.key.clone(),
            )
        };
        let target = self.property_target_view;
        let editor = match target {
            Some(view) => self.slot_mut(view).map(|tab| tab.editor.clone()),
            None => None,
        };
        let Some(editor) = editor else {
            self.status = "The note was closed; reopen the Properties panel".to_string();
            cx.notify();
            return;
        };
        let mut text = editor.read(cx).text().to_string();
        if end > text.len() || start > end {
            self.status = "The note changed; reopen the Properties panel".to_string();
            cx.notify();
            return;
        }
        text.replace_range(start..end, &value);
        editor.update(cx, |ed, cx| ed.set_text(text, cx));
        self.status = format!("Updated the property {key}");
        self.log.event("properties", &format!("edited {key}"));
        cx.notify();
    }

    /// The Properties panel: a list of typed frontmatter keys and a single-line editor for the chosen value.
    pub(super) fn properties_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.properties.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("properties.none_open"))
                .into_any_element();
        };
        let mut list = div()
            .id("properties-list")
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
                    .child(self.msg("properties.empty")),
            );
        }
        for (i, row) in state.rows.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let key = row.key.clone();
            let kind = row.kind.clone();
            let value = row.value.clone();
            let row_label = format!("{key} · {kind}");
            list = list.child(
                div()
                    .id(format!("property-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(row_label.clone())
                    .aria_selected(chosen)
                    .px(px(10.))
                    .py(px(6.))
                    .border_1()
                    .border_color(rgb(if chosen { p.accent } else { p.border }))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_property(i, window, cx)),
                    )
                    .child(row_label)
                    .child(div().text_color(rgb(p.muted)).child(value)),
            );
        }
        let mut detail = div()
            .id("properties-detail")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_size(self.metrics.text(3))
                    .child(self.msg("menu.properties")),
            );
        if let Some(input) = state.input.as_ref() {
            detail = detail.child(
                div()
                    .id("property-input")
                    .w(px(420.))
                    .h(px(32.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(input.clone()),
            );
            let key = state
                .selected
                .and_then(|i| state.rows.get(i))
                .map(|r| r.key.clone())
                .unwrap_or_default();
            detail = detail.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msgf("properties.editing", &[("key", &key)])),
            );
        } else {
            detail = detail.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.msg("properties.select_hint")),
            );
        }
        div()
            .id("properties-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }
}
