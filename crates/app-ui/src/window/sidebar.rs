//! The right sidebar (D260, plan §9.1, SURF-2/10/11/14): five tabs — Outline, Backlinks, Tags, Properties, History —
//! over the active note. It follows the active tab: on a tab that shows no note it says so and nothing else.
//!
//! What a tab shows is computed from the session and cached by (note, tab, vault event position), so the index and
//! git are not asked again on every frame. The Properties tab edits a value in place: Enter replaces only that
//! value's bytes in the note, as one undoable edit (P2).

use super::components::{ButtonState, Content, Size, Variant, act};
use super::*;

/// The sidebar's tabs, in their order on the tab row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SidebarTab {
    #[default]
    Outline,
    Backlinks,
    Tags,
    Properties,
    History,
}

impl SidebarTab {
    pub(crate) const ALL: [SidebarTab; 5] = [
        SidebarTab::Outline,
        SidebarTab::Backlinks,
        SidebarTab::Tags,
        SidebarTab::Properties,
        SidebarTab::History,
    ];

    /// The name stored in `state.toml` and written to the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            SidebarTab::Outline => "outline",
            SidebarTab::Backlinks => "backlinks",
            SidebarTab::Tags => "tags",
            SidebarTab::Properties => "properties",
            SidebarTab::History => "history",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    fn icon(self) -> &'static str {
        match self {
            SidebarTab::Outline => "outline",
            SidebarTab::Backlinks => "link",
            SidebarTab::Tags => "tag",
            SidebarTab::Properties => "properties",
            SidebarTab::History => "history",
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            SidebarTab::Outline => "outline.title",
            SidebarTab::Backlinks => "menu.backlinks",
            SidebarTab::Tags => "menu.tags",
            SidebarTab::Properties => "menu.properties",
            SidebarTab::History => "menu.history",
        }
    }
}

/// One row the sidebar lists: what it says and what a click does.
#[derive(Clone, Debug)]
pub(super) struct SideRow {
    pub(super) primary: String,
    pub(super) secondary: Option<String>,
    /// The part of `secondary` drawn in the accent colour (a backlink's linked term).
    pub(super) accent: Option<std::ops::Range<usize>>,
    pub(super) action: SideAction,
}

#[derive(Clone, Debug)]
pub(super) enum SideAction {
    OpenNote(String),
    OpenTag(String),
    OpenHistory(usize),
    /// A property: its key, and the byte range of its value in the note.
    Property(String, std::ops::Range<usize>),
}

/// The in-place editor of one property value.
pub(super) struct SideEdit {
    pub(super) key: String,
    pub(super) range: std::ops::Range<usize>,
    pub(super) input: Entity<crate::textbox::TextBox>,
}

/// A snippet with its markup made plain (D260, SURF-11): `[[t|alias]]` → `alias`, `[[t]]` → `t`, backticks dropped.
/// Returns the text and the range of the first link whose target is `term`, compared without case.
pub(super) fn plain_snippet(snippet: &str, term: &str) -> (String, Option<std::ops::Range<usize>>) {
    let mut out = String::with_capacity(snippet.len());
    let mut hit = None;
    let mut rest = snippet;
    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open].replace('`', ""));
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else {
            out.push_str(&rest[open..].replace('`', ""));
            rest = "";
            break;
        };
        let inner = &after[..close];
        let (target, shown) = match inner.split_once('|') {
            Some((t, a)) => (t, a),
            None => (inner, inner),
        };
        let page = target.split('#').next().unwrap_or(target);
        let page_name = page.rsplit('/').next().unwrap_or(page);
        let start = out.len();
        out.push_str(shown);
        if hit.is_none() && !term.is_empty() && page_name.eq_ignore_ascii_case(term) {
            hit = Some(start..out.len());
        }
        rest = &after[close + 2..];
    }
    out.push_str(&rest.replace('`', ""));
    (out, hit)
}

/// The value range of every top-level `key: value` line in the frontmatter at the top of `text`, first key wins
/// (SURF-10: no repeated key). A value is the line's text after `key:` and its spaces; an empty value is followed
/// by its block-list lines, which belong to it.
pub(super) fn frontmatter_values(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut out: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return out;
    };
    if first.trim_end() != "---" {
        return out;
    }
    let mut at = first.len();
    for line in lines {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.trim_end() == "---" || body.trim_end() == "..." {
            return out;
        }
        let indented = body.starts_with(' ') || body.starts_with('\t');
        if indented {
            // A block-list item: the previous empty value grows to cover it.
            if let Some(last) = out.last_mut()
                && last.1.end == at.saturating_sub(1).max(last.1.start)
            {
                last.1.end = at + body.len();
            }
        } else if let Some((key, value)) = body.split_once(':') {
            let key = key.trim();
            if !key.is_empty() && !out.iter().any(|(k, _)| k == key) {
                let value_start = at + key.len() + 1 + (value.len() - value.trim_start().len());
                let value_end = at + body.len();
                out.push((key.to_string(), value_start.min(value_end)..value_end));
            }
        }
        at += line.len();
    }
    // No closing fence: not frontmatter.
    Vec::new()
}

impl RootView {
    /// Choose a sidebar tab (a click on the tab row, or a command that used to open the panel as a tab).
    pub(super) fn set_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        self.sidebar_tab = tab;
        self.sidebar_edit = None;
        self.log.event("sidebar", &format!("tab {}", tab.name()));
        self.schedule_layout_save(cx);
        cx.notify();
    }

    /// The note the sidebar follows: the active tab's note (session note or loose Markdown file), if it shows one.
    fn sidebar_note(&self) -> Option<VaultPath> {
        match self.tab().view {
            TabView::Note => self.open_ref().map(|o| o.path.clone()),
            TabView::Loose => self
                .tab()
                .loose
                .as_ref()
                .and_then(|l| l.path.strip_prefix(&self.vault_root).ok())
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .and_then(|relative| VaultPath::new(&relative).ok()),
            _ => None,
        }
    }

    /// Log when the followed note changes (`sidebar follows <note>` / `sidebar no note`).
    fn note_sidebar_follow(&mut self, note: Option<&VaultPath>) {
        let now = note.map(|p| p.as_str().to_string());
        if now == self.sidebar_followed {
            return;
        }
        match &now {
            Some(path) => self.log.event("sidebar", &format!("follows {path}")),
            None => self.log.event("sidebar", "no note"),
        }
        self.sidebar_followed = now;
        self.sidebar_edit = None;
    }

    /// The rows of a list tab for `note`, from the cache when nothing changed since.
    fn sidebar_rows(&mut self, note: &VaultPath, cx: &mut Context<Self>) -> Vec<SideRow> {
        let key = (
            note.as_str().to_string(),
            self.sidebar_tab,
            self.event_cursor,
            self.files_version,
            self.editor().read(cx).text().len(),
        );
        if let Some((k, rows)) = &self.sidebar_cache
            && *k == key
        {
            return rows.clone();
        }
        let rows = match self.sidebar_tab {
            SidebarTab::Outline => Vec::new(),
            SidebarTab::Backlinks => {
                let term = note
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".md")
                    .to_string();
                self.backlinks_rows()
                    .into_iter()
                    .map(|r| {
                        let (text, accent) = plain_snippet(&r.detail, &term);
                        let title = r
                            .path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&r.path)
                            .trim_end_matches(".md")
                            .to_string();
                        SideRow {
                            primary: title,
                            secondary: Some(text),
                            accent,
                            action: SideAction::OpenNote(r.path),
                        }
                    })
                    .collect()
            }
            SidebarTab::Tags => self
                .with_session(|s| {
                    let index = s.index();
                    let mine = index
                        .notes()
                        .into_iter()
                        .find(|n| n.path == note.as_str())
                        .map(|n| n.tags)
                        .unwrap_or_default();
                    let counts = index.tags();
                    mine.into_iter()
                        .map(|tag| {
                            let n = counts.iter().find(|t| t.name == tag).map_or(1, |t| t.notes);
                            SideRow {
                                primary: format!("#{tag}"),
                                secondary: Some(format!(
                                    "{n} note{}",
                                    if n == 1 { "" } else { "s" }
                                )),
                                accent: None,
                                action: SideAction::OpenTag(tag),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
            SidebarTab::Properties => {
                let text = self.editor().read(cx).text().to_string();
                frontmatter_values(&text)
                    .into_iter()
                    .map(|(key, range)| SideRow {
                        primary: key.clone(),
                        secondary: Some(text[range.clone()].trim().to_string()),
                        accent: None,
                        action: SideAction::Property(key, range),
                    })
                    .collect()
            }
            SidebarTab::History => {
                let now = jiff::Timestamp::now().as_second();
                self.with_session(|s| s.note_history(note).unwrap_or_default())
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let kind = match e.kind {
                            regolith_markdown_vcs::HistoryKind::Version => {
                                self.msg("history.kind_version")
                            }
                            regolith_markdown_vcs::HistoryKind::Save => {
                                self.msg("history.kind_save")
                            }
                        };
                        SideRow {
                            primary: crate::humandate::human_date_local(e.time),
                            secondary: Some(format!(
                                "{} · {kind}",
                                crate::humandate::relative(now, e.time)
                            )),
                            accent: None,
                            action: SideAction::OpenHistory(i),
                        }
                    })
                    .collect()
            }
        };
        self.sidebar_cache = Some((key, rows.clone()));
        rows
    }

    fn run_side_action(&mut self, action: SideAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            SideAction::OpenNote(path) => {
                self.log.event("sidebar", &format!("row opens {path}"));
                if let Ok(vp) = VaultPath::new(&path) {
                    self.open_note(&vp, cx);
                }
            }
            SideAction::OpenTag(tag) => {
                self.log.event("sidebar", &format!("row opens #{tag}"));
                self.open_tag_panel(&tag, window, cx);
            }
            SideAction::OpenHistory(i) => {
                self.log.event("sidebar", &format!("row opens version {i}"));
                self.open_history_tab(window, cx);
                // The sidebar lists versions and saves; the history pane hides saves by default,
                // so reveal them before selecting a save or the chosen row is invisible.
                if self
                    .history
                    .as_ref()
                    .and_then(|h| h.entries.get(i))
                    .is_some_and(|e| e.kind == regolith_markdown_vcs::HistoryKind::Save)
                    && self.history.as_ref().is_some_and(|h| !h.show_saves)
                    && let Some(history) = self.history.as_mut()
                {
                    history.show_saves = true;
                }
                self.select_history_entry(i, cx);
            }
            SideAction::Property(key, range) => self.start_property_edit(key, range, window, cx),
        }
        cx.notify();
    }

    /// Put a one-line box over a property value (a double-click on it).
    fn start_property_edit(
        &mut self,
        key: String,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A read-only editor would refuse the eventual `replace_range` silently, so refuse
        // the edit box itself instead of letting it open over a value that cannot change.
        if self.editor().read(cx).is_read_only() {
            self.status = "This note is read-only, so the property was not edited".to_string();
            return;
        }
        let text = self.editor().read(cx).text().to_string();
        let Some(value) = text.get(range.clone()) else {
            return;
        };
        let input = cx.new(|cx| crate::textbox::TextBox::new("Property value", window, cx));
        input.update(cx, |b, cx| b.set_text(value, cx));
        cx.subscribe(
            &input,
            |this: &mut RootView, source, event: &crate::textbox::TextBoxEvent, cx| match event {
                crate::textbox::TextBoxEvent::Submit => {
                    let value = source.read(cx).text(cx);
                    this.finish_property_edit(value, cx);
                }
                crate::textbox::TextBoxEvent::Cancel => {
                    this.sidebar_edit = None;
                    this.note_find_refocus = true;
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        self.log
            .event("sidebar", &format!("editing property {key}"));
        input.update(cx, |b, cx| b.focus(window, cx));
        self.sidebar_edit = Some(SideEdit { key, range, input });
    }

    /// Enter in the property box: replace only the value's bytes, as one undoable edit (P2).
    fn finish_property_edit(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(edit) = self.sidebar_edit.take() else {
            return;
        };
        let editor = self.editor();
        // The mode can change while the box is open; `replace_range` no-ops on a read-only
        // editor, so check here too or the log/status below would claim an edit that never
        // landed.
        if editor.read(cx).is_read_only() {
            self.status = "This note is read-only, so the property was not edited".to_string();
            cx.notify();
            return;
        }
        let fits = editor.read(cx).text().get(edit.range.clone()).is_some();
        if !fits {
            self.status = "The note changed; edit the property again".to_string();
            cx.notify();
            return;
        }
        let mut value = value.replace('\n', " ");
        // A block-list value starts right after `key:`; YAML needs a space there.
        let after_colon = edit.range.start > 0
            && editor.read(cx).text().as_bytes().get(edit.range.start - 1) == Some(&b':');
        if after_colon && !value.is_empty() && !value.starts_with(' ') {
            value.insert(0, ' ');
        }
        editor.update(cx, |ed, cx| {
            ed.replace_range(edit.range.clone(), &value, cx)
        });
        // `replace_range` queues the edit without emitting `Changed`; push it now, or the
        // session (and its dirty flag) never sees it and closing the tab drops it.
        self.push_editor_edits(&editor, cx);
        self.refresh_outline(cx);
        self.schedule_autosave(cx);
        self.log.event("property", &format!("edited {}", edit.key));
        self.status = format!("Updated the property {}", edit.key);
        self.note_find_refocus = true;
        cx.notify();
    }

    /// The right column: the tab row, the tab's header, its content.
    pub(super) fn sidebar_panel(
        &mut self,
        outline: Vec<AnyElement>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let note = self.sidebar_note();
        self.note_sidebar_follow(note.as_ref());
        // D277: a collapsed pane is the rail, and its tab and rows come back on expand.
        if self.outline_collapsed {
            return self.panel_rail(PanelSide::Outline, cx);
        }
        let tabs: Vec<AnyElement> = SidebarTab::ALL
            .into_iter()
            .enumerate()
            .map(|(i, tab)| {
                let title = self.msg(tab.title_key());
                self.button(
                    ("sidebar-tab", i),
                    Content::Icon(tab.icon()),
                    Variant::Toggle,
                    Size::Sm,
                    ButtonState::on(self.sidebar_tab == tab).tip(title),
                    act(move |this, _window, cx| this.set_sidebar_tab(tab, cx)),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        let tab_row = div()
            .h(px(28. * self.metrics.ui_scale))
            .flex_none()
            .px(px(6. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(1))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .children(tabs);
        let title = self.msg(self.sidebar_tab.title_key());
        let caption_size = TypeRole::Caption.size(&self.metrics);
        let unit = self.metrics.ui_scale;
        let caption = move |text: String| {
            div()
                .px(px(10. * unit))
                .py(px(6. * unit))
                .text_size(caption_size)
                .text_color(rgb(p.muted))
                .child(text)
                .into_any_element()
        };
        let body: Vec<AnyElement> = match (&note, self.sidebar_tab) {
            (None, _) => vec![caption(self.msg("sidebar.no_note"))],
            (Some(_), SidebarTab::Outline) if outline.is_empty() => {
                vec![caption(self.msg("outline.empty"))]
            }
            (Some(_), SidebarTab::Outline) => outline,
            (Some(note), tab) => {
                let rows = self.sidebar_rows(note, cx);
                if rows.is_empty() {
                    let key = match tab {
                        SidebarTab::Backlinks => "sidebar.no_backlinks",
                        SidebarTab::Tags => "sidebar.no_tags",
                        SidebarTab::Properties => "sidebar.no_properties",
                        _ => "sidebar.no_history",
                    };
                    vec![caption(self.msg(key))]
                } else {
                    rows.into_iter()
                        .enumerate()
                        .map(|(i, row)| self.side_row(i, row, cx))
                        .collect()
                }
            }
        };
        div()
            .id("sidebar-pane")
            .w(px(width))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(tab_row)
            .child(self.panel_header(
                &title,
                vec![
                    self.button(
                        "sidebar-pane-collapse",
                        Content::Icon("chevron-right"),
                        Variant::Icon,
                        Size::Sm,
                        ButtonState::default().tip(self.msg("pane.outline.collapse")),
                        act(|this, _window, cx| this.collapse_pane(PanelSide::Outline, cx)),
                        cx,
                    )
                    .into_any_element(),
                ],
            ))
            .children(body)
            .into_any_element()
    }

    fn side_row(&self, i: usize, row: SideRow, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if let SideAction::Property(key, range) = &row.action {
            // Properties: the key in a 120 px muted column, the value beside it; a double-click edits it.
            let editing = self
                .sidebar_edit
                .as_ref()
                .filter(|e| e.key == *key)
                .map(|e| e.input.clone());
            let (key2, range2) = (key.clone(), range.clone());
            let value: AnyElement = match editing {
                Some(input) => div().flex_1().child(input).into_any_element(),
                None => self
                    .clickable_event(
                        ("property-value", i),
                        Rc::new(move |this: &mut RootView, ev: &ClickEvent, window, cx| {
                            if ev.click_count() >= 2 {
                                this.run_side_action(
                                    SideAction::Property(key2.clone(), range2.clone()),
                                    window,
                                    cx,
                                );
                            }
                        }),
                        cx,
                    )
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .cursor_text()
                    .child(row.secondary.clone().unwrap_or_default())
                    .into_any_element(),
            };
            return div()
                .id(("sidebar-property", i))
                .h(px(28. * self.metrics.ui_scale))
                .flex_none()
                .px(px(10. * self.metrics.ui_scale))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6. * self.metrics.ui_scale))
                .text_size(TypeRole::Row.size(&self.metrics))
                .child(
                    div()
                        .w(px(120. * self.metrics.ui_scale))
                        .flex_none()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(TypeRole::Caption.size(&self.metrics))
                        .text_color(rgb(p.muted))
                        .child(row.primary.clone()),
                )
                .child(value)
                .into_any_element();
        }
        let action = row.action.clone();
        let secondary: Option<AnyElement> =
            row.secondary.clone().map(|text| match row.accent.clone() {
                Some(r) if r.end <= text.len() => div()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(gpui::StyledText::new(text.clone()).with_highlights(vec![(
                        r,
                        gpui::HighlightStyle {
                            color: Some(rgb(p.link).into()),
                            ..Default::default()
                        },
                    )]))
                    .into_any_element(),
                _ => div()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(text)
                    .into_any_element(),
            });
        self.list_row(
            ("sidebar-row", i),
            secondary.is_some(),
            false,
            act(move |this, window, cx| this.run_side_action(action.clone(), window, cx)),
            cx,
        )
        .role(Role::ListItem)
        .aria_label(row.primary.clone())
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(row.primary),
                )
                .children(secondary),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d260_snippets_read_as_plain_text_with_the_term_marked() {
        let (text, hit) = plain_snippet(
            "See [[notes/Welcome|home]] and `code` [[Other]].",
            "Welcome",
        );
        assert_eq!(text, "See home and code Other.");
        assert_eq!(hit.map(|r| &text[r]), Some("home"));
        let (text, hit) = plain_snippet("no links here", "Welcome");
        assert_eq!((text.as_str(), hit), ("no links here", None));
    }

    #[test]
    fn d260_frontmatter_values_cover_only_the_value_and_keys_do_not_repeat() {
        let note = "---\ntitle: Welcome\naliases: [Home, Start here]\ntags:\n  - demo\ntitle: again\n---\nbody\n";
        let values = frontmatter_values(note);
        let shown: Vec<(&str, &str)> = values
            .iter()
            .map(|(k, r)| (k.as_str(), &note[r.clone()]))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("title", "Welcome"),
                ("aliases", "[Home, Start here]"),
                ("tags", "\n  - demo"),
            ]
        );
        assert!(frontmatter_values("no front\n").is_empty());
        assert!(frontmatter_values("---\nopen: yes\n").is_empty());
    }

    #[test]
    fn d260_tab_names_round_trip() {
        for tab in SidebarTab::ALL {
            assert_eq!(SidebarTab::from_name(tab.name()), Some(tab));
        }
        assert_eq!(SidebarTab::from_name("nope"), None);
    }
}
