//! The version-history, trash and restore panes.
//!
//! One module because restoring a note walks both lists: history selects a revision, trash selects a
//! deleted note, and both restore into the vault through the same view methods.

use super::*;
use regolith_markdown_workspace::HistoryState as HistoryAvailability;

impl RootView {
    /// Opens the version history of the active note in its own tab (item 1). Reachable from the Note menu and
    /// the Outline context menu. The backend is the VCS layer (`note_history`/`file_at`/`restore`), which already
    /// has acceptance tests; this adds the missing visible UI.
    pub(super) fn open_history_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, source_view)) = self.open_ref().map(|o| (o.path.clone(), o.view)) else {
            self.status = "Open a note to see its history".to_string();
            cx.notify();
            return;
        };
        if self.tab().view == TabView::History
            && self.history.as_ref().is_some_and(|h| h.path == path)
        {
            return;
        }
        let (entries, load_error) =
            match self.with_session(|s| (s.has_vcs(), s.note_history(&path))) {
                Some((true, Ok(entries))) => (entries, None),
                Some((false, _)) => {
                    // A disabled service returns an empty list, which is not evidence of an empty history.
                    // Keep the stored policy reason visible after its event has been consumed (D186).
                    let reason = self
                        .with_session(|s| s.vcs_unavailable_reason().cloned())
                        .flatten();
                    let message = reason
                        .map(|error| history_read_error("load", &WorkspaceError::Vcs(error)))
                        .unwrap_or_else(|| self.msg("history.off"));
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
                Some((true, Err(error))) => {
                    let message = history_read_error("load", &error);
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
                None => {
                    let message = "The note is no longer open; history is unavailable".to_string();
                    self.status = message.clone();
                    (Vec::new(), Some(message))
                }
            };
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
            view: TabView::History,
            collapsed: BTreeSet::new(),
        });
        self.history = Some(HistoryState {
            path,
            source_view,
            entries,
            show_saves: false,
            view: HistoryView::List,
            diffs: std::collections::BTreeMap::new(),
            load_error,
            selected: None,
            preview: None,
            show_changes: false,
            compared: None,
            preview_error: None,
        });
        self.log.event("history", "opened the version history");
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Selects one version: read the file as it was at that commit and show it as a preview (item 1).
    pub(super) fn select_history_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        if index >= history.entries.len() {
            return;
        }
        let commit = history.entries[index].commit.clone();
        let path = history.path.clone();
        let (preview, preview_error) =
            match self.with_session(|s| (s.has_vcs(), s.file_at(&commit, &path))) {
                Some((true, Ok(Some(bytes)))) => match String::from_utf8(bytes) {
                    Ok(text) => (Some(text), None),
                    Err(_) => {
                        let message = "This version is not valid UTF-8 text".to_string();
                        self.status = message.clone();
                        (None, Some(message))
                    }
                },
                Some((true, Ok(None))) => (Some("(this version has no text)".to_string()), None),
                Some((false, _)) => {
                    // `file_at` returns None without Git; do not present that as a successful empty preview.
                    let reason = self
                        .with_session(|s| s.vcs_unavailable_reason().cloned())
                        .flatten();
                    let message = reason
                        .map(|error| history_read_error("preview", &WorkspaceError::Vcs(error)))
                        .unwrap_or_else(|| self.msg("history.off"));
                    self.status = message.clone();
                    (None, Some(message))
                }
                Some((true, Err(error))) => {
                    let message = history_read_error("preview", &error);
                    self.status = message.clone();
                    (None, Some(message))
                }
                None => {
                    let message = "The note is no longer open; preview is unavailable".to_string();
                    self.status = message.clone();
                    (None, Some(message))
                }
            };
        let succeeded = preview_error.is_none();
        if let Some(history) = self.history.as_mut() {
            // A version whose bytes could not be read must not be restorable: restoring would either
            // transcode invalid bytes or replace a note with an unknown value (REQ-BUF-3, D186).
            history.selected = if succeeded { Some(index) } else { None };
            history.preview = preview;
            history.preview_error = preview_error;
        }
        if succeeded {
            self.log
                .event("history", &format!("previewed version {index}"));
        }
        cx.notify();
    }

    /// Restores the selected version into the source note as one undoable edit (item 1; REQ-GIT-6).
    pub(super) fn restore_history(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_ref() else {
            return;
        };
        let Some(index) = history.selected else {
            self.status = "Select a version before restoring".to_string();
            cx.notify();
            return;
        };
        if history.load_error.is_some() || history.preview_error.is_some() {
            self.status = "This version could not be read; it cannot be restored".to_string();
            cx.notify();
            return;
        }
        let Some(entry) = history.entries.get(index) else {
            return;
        };
        let commit = entry.commit.clone();
        let view = history.source_view;
        let result = self.with_session(|s| s.restore(view, &commit));
        match result {
            Some(Ok(_)) => {
                self.status = self.msgf(
                    "history.restored",
                    &[("time", &crate::humandate::human_date_local(entry.time))],
                );
                self.log
                    .event("history", "restored a version in one undoable step");
                // The note is not the open tab here, and nothing else would write it to its file (D21).
                self.schedule_autosave(cx);
            }
            Some(Err(error)) => {
                self.status = history_read_error("restore", &error);
                if !matches!(
                    error,
                    WorkspaceError::Vcs(VcsError::OfflinePolicyRefusal(_))
                ) {
                    self.log
                        .event("error", &format!("restore failed: {error:?}"));
                }
            }
            None => {
                self.status = "The note is no longer open; restore is unavailable".to_string();
            }
        }
        cx.notify();
    }

    /// The history tab: versions on the left and a read-only preview with Restore on the right
    /// (D268). Automatic saves are hidden behind **Show recent saves**, because a save every thirty
    /// seconds would bury the versions people actually read. The same versions have a second,
    /// display-only timeline view (D268 §8.5).
    pub(super) fn history_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The timeline's hover text needs the diff of every adjacent pair, computed on demand and
        // cached by `(from, to)`. Read them before the immutable borrow of `self.history` below.
        let timeline_shown = self
            .history
            .as_ref()
            .is_some_and(|h| h.view == HistoryView::Timeline);
        if timeline_shown {
            self.ensure_timeline_diffs();
        }
        self.compare_history();
        let p = self.palette;
        let Some(history) = self.history.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("history.none_open"))
                .into_any_element();
        };
        let title = format!(
            "{} — {}",
            self.msg("menu.history"),
            history.path.file_name()
        );
        let (state, has_vcs) = self
            .with_session(|s| (s.history_state(), s.has_vcs()))
            .unwrap_or((HistoryAvailability::Off, false));
        let show_saves = history.show_saves;
        let show_timeline = history.view == HistoryView::Timeline;
        let load_error = history.load_error.clone();
        let mut list = div()
            .id("history-list")
            .w(px(360.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(p.border));
        // D268: the pane header. `Show recent saves` expands the same list; the second row has the
        // view toggle and Pin, because three controls do not fit in the 360 px column.
        let mut header = div().flex().flex_col().gap(px(4.)).px(px(10.)).py(px(6.));
        if has_vcs {
            header = header
                .child(self.choice_row(
                    "history-show-saves",
                    self.msg("history.show_saves"),
                    show_saves,
                    false,
                    Some(self.msg("history.show_saves_tip")),
                    act(|this, _window, cx| this.toggle_history_saves(cx)),
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(self.button(
                            "history-timeline",
                            Content::Label(self.msg(if show_timeline {
                                "history.view_list"
                            } else {
                                "history.view_timeline"
                            })),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::default().tip(self.msg("history.timeline_tip")),
                            act(|this, _window, cx| this.toggle_history_view(cx)),
                            cx,
                        ))
                        .child(self.button(
                            "history-pin",
                            Content::Label(self.msg("history.pin")),
                            Variant::Secondary,
                            Size::Sm,
                            ButtonState::default().tip(self.msg("history.pin_tip")),
                            act(|this, _window, cx| this.pin_version(cx)),
                            cx,
                        )),
                );
        }
        list = list.child(header);
        if let Some(error) = &load_error {
            // Not turned on is an ordinary state, not a failure (U65).
            let off = !has_vcs
                && matches!(
                    state,
                    HistoryAvailability::NeedsAsk
                        | HistoryAvailability::Declined
                        | HistoryAvailability::Off
                );
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(if off { p.muted } else { p.error }))
                    .child(if off {
                        self.msg("history.off")
                    } else {
                        error.clone()
                    }),
            );
            // No repository: offer the turn-on from the empty state (D268 §6.2, §8.6).
            if off {
                list = list.child(div().px(px(10.)).flex().child(self.button(
                    "history-enable",
                    Content::Label(self.msg("history.enable")),
                    Variant::Primary,
                    Size::Md,
                    ButtonState::default(),
                    act(|this, _window, cx| this.enable_history_from_pane(cx)),
                    cx,
                )));
            }
        }
        let visible: Vec<usize> = history
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                show_saves || entry.kind == regolith_markdown_vcs::HistoryKind::Version
            })
            .map(|(i, _)| i)
            .collect();
        // The timeline is the versions only; a save is not a version and has no branch commit to
        // diff against. Keeping it explicit makes the two views the same list filtered.
        let timeline_indices: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|i| history.entries[*i].kind == regolith_markdown_vcs::HistoryKind::Version)
            .collect();
        let shown = if show_timeline {
            &timeline_indices
        } else {
            &visible
        };
        if load_error.is_none() && shown.is_empty() {
            let text = if show_saves || history.entries.is_empty() {
                if history.entries.is_empty() {
                    self.msg("history.empty_versions")
                } else {
                    self.msg("history.empty")
                }
            } else {
                self.msg("history.empty_versions")
            };
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .text_color(rgb(p.muted))
                    .child(text),
            );
        }
        let now = jiff::Timestamp::now().as_second();
        let mut last_day = String::new();
        for (position, index) in shown.iter().copied().enumerate() {
            let entry = &history.entries[index];
            let chosen = history.selected == Some(index);
            let when = entry.time;
            let summary = entry.summary.clone();
            let kind = match entry.kind {
                regolith_markdown_vcs::HistoryKind::Version => self.msg("history.kind_version"),
                regolith_markdown_vcs::HistoryKind::Save => self.msg("history.kind_save"),
            };
            // D268 §8.1: group by local day. GPUI 0.3.9 has no sticky positioning, so the day
            // header is the first row of its group rather than a header pinned over later rows.
            let day = crate::humandate::day_key_local(when);
            if day != last_day {
                list = list.child(
                    div()
                        .w_full()
                        .px(px(10.))
                        .py(px(5.))
                        .bg(rgb(p.hover_fill))
                        .text_size(TypeRole::Caption.size(&self.metrics))
                        .text_color(rgb(p.muted))
                        .child(crate::humandate::day_label_local(when)),
                );
                last_day = day;
            }
            let clock = crate::humandate::time_local(when);
            let ago = crate::humandate::relative(now, when);
            if show_timeline {
                // The timeline tick: the same selection as a list row, on a vertical axis. The
                // hover text is the notes changed between this version and the one before it.
                let pair = timeline_key(history, &timeline_indices, position);
                let tip = timeline_tip(history, &pair);
                let entry_label = format!("{clock} · {ago} · {kind}: {summary}");
                let (hover, tooltip) = self.help_tip(&format!("history-timeline-{index}"), tip, p);
                list = list.child(
                    self.list_row(
                        format!("history-entry-{index}"),
                        true,
                        chosen,
                        act(move |this, _window, cx| this.select_history_entry(index, cx)),
                        cx,
                    )
                    .role(Role::ListItem)
                    .aria_label(entry_label)
                    .aria_selected(chosen)
                    .on_hover(hover)
                    .tooltip(tooltip)
                    .child(
                        div()
                            .w(px(12.))
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_l_1()
                            .border_color(rgb(p.border))
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(rgb(if chosen {
                                p.accent
                            } else {
                                p.border_strong
                            }))),
                    )
                    .child(self.row_text(clock, Some(format!("{ago} · {summary}")))),
                );
            } else {
                let when = crate::humandate::human_date_local(when);
                let entry_label = format!("{when} · {ago} · {kind}: {summary}");
                list = list.child(
                    self.list_row(
                        format!("history-entry-{index}"),
                        true,
                        chosen,
                        act(move |this, _window, cx| this.select_history_entry(index, cx)),
                        cx,
                    )
                    .role(Role::ListItem)
                    .aria_label(entry_label)
                    .aria_selected(chosen)
                    .child(self.row_text(clock, Some(format!("{ago} · {kind} · {summary}")))),
                );
            }
        }
        let preview_failed = history.preview_error.is_some();
        let preview = history
            .preview_error
            .clone()
            .or_else(|| history.preview.clone())
            .unwrap_or_else(|| self.msg("history.select_hint"));
        let selected = history.selected.is_some()
            && history.preview_error.is_none()
            && history.load_error.is_none();
        let comparison = history
            .compared
            .as_ref()
            .filter(|_| selected && history.show_changes)
            .map(|(_, rows)| rows.as_slice());
        let detail = div()
            .id("history-detail")
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_y_scroll()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .child(title),
            )
            .children(selected.then(|| {
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(self.button(
                        "history-restore",
                        Content::Label(self.msg("history.restore")),
                        Variant::Primary,
                        Size::Md,
                        ButtonState::default(),
                        act(|this, _window, cx| this.restore_history(cx)),
                        cx,
                    ))
                    .child(self.button(
                        "history-changes",
                        Content::Label(self.msg("history.changes")),
                        Variant::Toggle,
                        Size::Md,
                        ButtonState::on(history.show_changes).tip(self.msg("history.changes_tip")),
                        act(|this, _window, cx| this.toggle_history_changes(cx)),
                        cx,
                    ))
            }))
            .children(comparison.map(|rows| self.comparison(rows, "history.changes_key")))
            .when(comparison.is_none(), |detail| {
                detail.child(
                    div()
                        .p_3()
                        .min_w(px(0.))
                        .border_1()
                        .border_color(rgb(if preview_failed { p.error } else { p.border }))
                        .text_color(rgb(if preview_failed { p.error } else { p.text }))
                        .whitespace_normal()
                        .child(preview),
                )
            });
        div()
            .id("history-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .child(list)
            .child(detail)
            .into_any_element()
    }

    /// Compare the chosen version with the note as it is now, once for each version and each text.
    fn compare_history(&mut self) {
        let Some(history) = self.history.as_ref().filter(|h| h.show_changes) else {
            return;
        };
        let (view, known) = (history.source_view, history.compared.as_ref().map(|c| c.0));
        let (Some(index), Some(then)) = (history.selected, history.preview.clone()) else {
            return;
        };
        let now = self
            .with_session(|s| {
                let editor = s.editor(s.document_of(view)?)?;
                let key = (index, editor.version());
                Some((key, (known != Some(key)).then(|| editor.text())))
            })
            .flatten();
        let compared = match now {
            Some((_, None)) => return,
            Some((key, Some(now))) => Some((
                key,
                regolith_markdown_workspace::compare_lines(&now, &then, 3),
            )),
            // The note is closed: there is no text to compare with, so the whole version is shown.
            None => None,
        };
        if let Some(history) = self.history.as_mut() {
            history.compared = compared;
        }
    }

    fn toggle_history_changes(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        history.show_changes = !history.show_changes;
        let text = if history.show_changes {
            "showing the changes"
        } else {
            "showing the whole version"
        };
        self.log.event("history", text);
        cx.notify();
    }

    /// What Restore would do: a `+` line comes back, a `−` line goes.
    pub(super) fn comparison(
        &self,
        rows: &[regolith_markdown_workspace::CompareRow],
        key: &str,
    ) -> Div {
        use regolith_markdown_workspace::CompareRow;
        const MOST: usize = 2000;
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let frame = div()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .border_1()
            .border_color(rgb(p.border))
            .py(px(8. * unit));
        let note = |text: String| {
            div()
                .px(px(12. * unit))
                .py(px(4. * unit))
                .text_size(TypeRole::Caption.size(&self.metrics))
                .text_color(rgb(p.muted))
                .child(text)
        };
        if rows.is_empty() {
            return frame.child(note(self.msg("history.same")));
        }
        let line =
            |mark: &'static str, text: &str, colour: u32, tint: Option<u32>| {
                div()
                    .flex()
                    .flex_row()
                    .px(px(12. * unit))
                    .text_color(rgb(colour))
                    .when_some(tint, |line, tint| line.bg(gpui::rgba((tint << 8) | 0x22)))
                    .child(div().w(px(18. * unit)).flex_none().child(mark))
                    .child(div().flex_1().min_w(px(0.)).whitespace_normal().child(
                        if text.is_empty() {
                            " ".to_string()
                        } else {
                            text.to_string()
                        },
                    ))
            };
        let mut frame = frame.child(note(self.msg(key)));
        for row in rows.iter().take(MOST) {
            frame = frame.child(match row {
                CompareRow::Same(text) => line(" ", text, p.muted, None),
                CompareRow::OnlyNow(text) => line("−", text, p.text, Some(p.error)),
                CompareRow::OnlyThen(text) => line("+", text, p.text, Some(p.success)),
                CompareRow::Skipped(n) => {
                    note(self.msgf("history.skipped", &[("n", &n.to_string())]))
                }
            });
        }
        if rows.len() > MOST {
            let more = (rows.len() - MOST).to_string();
            frame = frame.child(note(self.msgf("history.more_changes", &[("n", &more)])));
        }
        frame
    }

    /// Show or hide the automatic saves in the history list (D268).
    fn toggle_history_saves(&mut self, cx: &mut Context<Self>) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        history.show_saves = !history.show_saves;
        let shown = history.show_saves;
        self.log.event(
            "history",
            if shown {
                "showing recent saves"
            } else {
                "hiding recent saves"
            },
        );
        cx.notify();
    }

    /// Switch between the grouped list and the timeline over the same versions (D268 §8.5).
    fn toggle_history_view(&mut self, cx: &mut Context<Self>) {
        let timeline = {
            let Some(history) = self.history.as_mut() else {
                return;
            };
            history.view = match history.view {
                HistoryView::List => HistoryView::Timeline,
                HistoryView::Timeline => HistoryView::List,
            };
            history.view == HistoryView::Timeline
        };
        self.log.event(
            "history",
            if timeline {
                "showing the timeline"
            } else {
                "showing the list"
            },
        );
        if timeline {
            self.ensure_timeline_diffs();
        }
        cx.notify();
    }

    /// Read the notes changed between every adjacent pair of versions that is not cached yet.
    /// `changed_between` is read-only; the result is kept by `(from, to)` so a redraw, a reload or
    /// a return to the timeline does not spawn git again for a pair already read.
    fn ensure_timeline_diffs(&mut self) {
        let keys: Vec<(Option<String>, String)> = {
            let Some(history) = self.history.as_ref() else {
                return;
            };
            let versions: Vec<usize> = history
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.kind == regolith_markdown_vcs::HistoryKind::Version)
                .map(|(index, _)| index)
                .collect();
            (0..versions.len())
                .map(|position| timeline_key(history, &versions, position))
                .filter(|key| !history.diffs.contains_key(key))
                .collect()
        };
        for key in keys {
            let from = key.0.clone().map(regolith_markdown_vcs::CommitId);
            let to = regolith_markdown_vcs::CommitId(key.1.clone());
            let value = match self.with_session(|s| s.changed_between(from.as_ref(), &to)) {
                Some(Ok(paths)) => Ok(paths
                    .into_iter()
                    .map(|path| path.as_str().to_string())
                    .collect()),
                Some(Err(error)) => Err(history_read_error(
                    "read the notes changed between versions in",
                    &error,
                )),
                None => {
                    Err("The note is no longer open; changed notes are unavailable".to_string())
                }
            };
            if let Some(history) = self.history.as_mut() {
                history.diffs.insert(key, value);
            }
        }
    }

    /// Re-read the note's history after a version or a repository change (D268).
    pub(super) fn reload_history(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.history.as_ref().map(|h| h.path.clone()) else {
            return;
        };
        let (entries, load_error) =
            match self.with_session(|s| (s.has_vcs(), s.note_history(&path))) {
                Some((true, Ok(entries))) => (entries, None),
                Some((false, _)) => {
                    let reason = self
                        .with_session(|s| s.vcs_unavailable_reason().cloned())
                        .flatten();
                    let message = reason
                        .map(|error| history_read_error("load", &WorkspaceError::Vcs(error)))
                        .unwrap_or_else(|| self.msg("history.off"));
                    (Vec::new(), Some(message))
                }
                Some((true, Err(error))) => {
                    let message = history_read_error("load", &error);
                    (Vec::new(), Some(message))
                }
                None => (
                    Vec::new(),
                    Some("The note is no longer open; history is unavailable".to_string()),
                ),
            };
        if let Some(history) = self.history.as_mut() {
            history.entries = entries;
            history.load_error = load_error;
            history.selected = None;
            history.preview = None;
            history.preview_error = None;
        }
        cx.notify();
    }

    /// Make a version now from the History pane or the Note menu (D268).
    pub(super) fn pin_version(&mut self, cx: &mut Context<Self>) {
        match self.with_session(|s| s.pin_version(None)) {
            Some(Ok(_)) => {
                self.status = "Version pinned".to_string();
                self.log.event("history", "pinned a version");
                self.reload_history(cx);
            }
            Some(Err(error)) => {
                self.status = match &error {
                    WorkspaceError::Unknown(message) => message.clone(),
                    other => history_read_error("save", other),
                };
                self.log.event("error", &format!("pin failed: {error:?}"));
            }
            None => {
                self.status = "No vault is open".to_string();
            }
        }
        cx.notify();
    }

    /// Turn version history on from the History pane's empty state (D268).
    fn enable_history_from_pane(&mut self, cx: &mut Context<Self>) {
        let _ = crate::themepref::set_history_enabled(true);
        let result = self.with_session(|s| s.enable_history());
        match result {
            Some(Ok(())) => {
                self.status = "Version history is on".to_string();
                self.log.event("history", "turned version history on");
                self.reload_history(cx);
            }
            Some(Err(error)) => {
                self.status = history_read_error("enable", &error);
                self.log
                    .event("error", &format!("enabling history failed: {error:?}"));
            }
            None => {}
        }
        cx.notify();
    }

    /// The turn-on card, drawn over the window when this vault has no repository and has not been
    /// asked (D268 §6.2). Derived from the session state, so answering it removes it.
    pub(super) fn history_ask_card(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.with_session(|s| s.history_state())?;
        // It waits while something else asks for an answer (U11).
        if state != HistoryAvailability::NeedsAsk || self.overlay.is_some() {
            return None;
        }
        let p = self.palette;
        // A repository that was there before Regolith is the person's: say what will be put in it.
        let theirs = self.vault_root.join(".git").exists();
        let (title, body) = if theirs {
            ("history.use_title", "history.use_body")
        } else {
            ("history.turn_on_title", "history.turn_on_body")
        };
        let (title, body) = (self.msg(title), self.msg(body));
        Some(
            div()
                .absolute()
                // A notice in the corner, not a card over the note: the window keeps the keyboard, and
                // what is typed must stay in sight.
                .right(px(16.))
                .bottom(px(40.))
                .child(
                    div()
                        .id("history-ask")
                        .occlude()
                        // D234: the card occludes the root, so it must log the press itself;
                        // otherwise the harness sees no receipt and resends a click that already
                        // landed, which then reaches the note under the card.
                        .capture_any_mouse_down(
                            cx.listener(|this, ev: &MouseDownEvent, _, _| this.note_press(ev)),
                        )
                        .w(px(360.))
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .bg(rgb(p.surface))
                        .child(
                            div()
                                .text_size(TypeRole::Editor.size(&self.metrics))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(TypeRole::Row.size(&self.metrics))
                                .text_color(rgb(p.muted))
                                .child(body),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.))
                                .child(self.button(
                                    "history-card-enable",
                                    Content::Label(self.msg("history.turn_on")),
                                    Variant::Primary,
                                    Size::Md,
                                    ButtonState::default(),
                                    act(|this, _window, cx| {
                                        this.log.event("click", "history turn on");
                                        this.enable_history_from_pane(cx);
                                    }),
                                    cx,
                                ))
                                .child(self.button(
                                    "history-card-decline",
                                    Content::Label(self.msg("history.not_now")),
                                    Variant::Secondary,
                                    Size::Md,
                                    ButtonState::default(),
                                    act(|this, _window, cx| {
                                        let _ = this.with_session(|s| s.decline_history());
                                        this.log.event("click", "history not now");
                                        cx.notify();
                                    }),
                                    cx,
                                )),
                        ),
                )
                .into_any_element(),
        )
    }
    /// Moves the active note to the recycle bin instead of deleting it (item 8). The bytes are preserved under
    /// `.regolith/trash/` with the original path and the deletion time; the note file is only removed after the
    /// copy is safe.
    pub(super) fn trash_active_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.open_ref().map(|o| o.path.clone()) else {
            self.status = "Open a note to move it to the trash".to_string();
            cx.notify();
            return;
        };
        self.trash_path(&path, window, cx);
    }

    /// Move any file of the vault to the trash, open or not (D360).
    pub(super) fn trash_path(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.clone();
        if self.shown_outside_notes(&path) {
            self.status = self.msgf("trash.close_first", &[("name", path.file_name())]);
            self.log
                .event("trash", &format!("refused: {} is open", path.as_str()));
            cx.notify();
            return;
        }
        // The document of any tab that shows it, in either pane.
        let shown: Vec<(DocumentId, Entity<EditorState>)> = self
            .all_tabs()
            .filter_map(|t| {
                let open = t.open.as_ref().filter(|o| o.path == path)?;
                Some((open.doc, t.editor.clone()))
            })
            .collect();
        // D358: push the editor's queued edits first and snapshot the session buffer, not the
        // stale disk file. A dirty note must be trashed with its unsaved edits intact.
        for (_, source) in &shown {
            self.push_editor_edits(source, cx);
        }
        let doc = shown.first().map(|(doc, _)| *doc);
        let disk = self.vault_root.join(path.as_str());
        let bytes = doc
            .and_then(|doc| {
                self.with_session(|s| s.editor(doc).map(|e| e.to_bytes()))
                    .flatten()
            })
            .or_else(|| {
                regolith_markdown_vault_core::read_regular(
                    &disk,
                    regolith_markdown_vault_core::MAX_ATTACHMENT_BYTES,
                )
                .ok()
            });
        let Some(bytes) = bytes else {
            self.status = format!("Could not read {}: it may already be gone", path.as_str());
            cx.notify();
            return;
        };
        let now = now_secs();
        // The file can hold a version this window never loaded (a sync tool, another editor). It is
        // about to be removed, so it goes to the trash as its own entry (D4).
        let unseen = self
            .with_session(|s| {
                // A file no tab shows was just read from the disk, so nothing is unseen.
                let seen = s.document(doc?).and_then(|d| d.disk);
                s.read_file(&path).ok().filter(|file| {
                    file.bytes != bytes && seen.is_none_or(|f| f.hash != file.fingerprint.hash)
                })
            })
            .flatten();
        if let Some(file) = unseen {
            if let Err(e) =
                crate::trash::trash_file(&self.vault_root, path.as_str(), &file.bytes, now)
            {
                self.status = format!("Could not move the note to the trash: {e}");
                self.log.event("error", &format!("trash failed: {e:?}"));
                cx.notify();
                return;
            }
            self.log.event(
                "trash",
                &format!("kept the version of {} found on disk", path.as_str()),
            );
        }
        match crate::trash::trash_file(&self.vault_root, path.as_str(), &bytes, now) {
            Ok(entry) => {
                if let Err(e) = std::fs::remove_file(&disk) {
                    // The copy is in the trash; report the failed unlink rather than losing the note.
                    self.status = format!("Copied to trash; could not remove the original: {e}");
                } else {
                    self.status = format!("Moved {} to the trash", path.as_str());
                    // D358: the file is gone; drop its open views without saving the buffer back
                    // into existence, and discard any recovery snapshot for the path.
                    self.close_trashed_tabs(&path, window, cx);
                    self.refresh_files();
                }
                self.log.event(
                    "trash",
                    &format!("trashed {} as {}", path.as_str(), entry.id),
                );
                // Show the freshest state in the active pane and in any stashed Trash tab (D179 audit).
                self.refresh_trash_state();
            }
            Err(e) => {
                self.status = format!("Could not move the note to the trash: {e}");
                self.log.event("error", &format!("trash failed: {e:?}"));
            }
        }
        cx.notify();
    }

    /// Drop every tab showing a trashed note and release its view with Discard, so a dirty buffer
    /// cannot autosave the deleted file back (D358).
    fn close_trashed_tabs(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.tabs.active().map(|t| t.id);
        // Both panes: a copy left open in the other one would write the file back (U55).
        let mut views = take_tabs_of(&mut self.tabs, path);
        if let Some(other) = self.other.as_mut() {
            views.extend(take_tabs_of(&mut other.tabs, path));
        }
        for view in views {
            self.with_session(|s| s.close_view(view, Some(UnsavedChoice::Discard)));
        }
        if self.other.as_ref().is_some_and(|o| o.tabs.is_empty()) {
            self.other = None;
            self.log
                .event("pane", "split closed: its last note went to the trash");
        } else if self.tabs.is_empty()
            && let Some(other) = self.other.take()
        {
            self.tabs = other.tabs;
            self.log
                .event("pane", "split closed: its last note went to the trash");
        }
        if self.tabs.is_empty() {
            self.show_start(window, cx);
        } else if active != self.tabs.active().map(|t| t.id) {
            self.after_tab_change(window, cx);
        }
        cx.notify();
    }

    /// The trashed notes that can be read. A damaged entry is logged and left where it is; it does not
    /// hide the others (D20).
    fn trash_entries(&self) -> Vec<crate::trash::TrashEntry> {
        match crate::trash::list_readable(&self.vault_root) {
            Ok((entries, problems)) => {
                for problem in problems {
                    self.log.event("error", &format!("trash: {problem}"));
                }
                entries
            }
            Err(e) => {
                self.log.event("error", &format!("trash list failed: {e}"));
                Vec::new()
            }
        }
    }

    /// Refresh the recycle bin in the active pane and in every stashed Trash tab (D179 audit).
    pub(super) fn refresh_trash_state(&mut self) {
        let entries = self.trash_entries();
        let refresh = |state: &mut TrashState| {
            state.entries = entries.clone();
            state.selected = None;
        };
        match self.trash_state.as_mut() {
            Some(state) => refresh(state),
            None => {
                self.trash_state = Some(TrashState {
                    entries: entries.clone(),
                    selected: None,
                    empty_armed: None,
                    delete_armed: None,
                });
            }
        }
        for tab in self.tabs.tabs_mut() {
            if tab.payload.view == TabView::Trash
                && let Some(state) = tab.payload.trash.as_mut()
            {
                refresh(state);
            }
        }
    }

    /// Opens the recycle-bin tab (item 8), listing every trashed note with its age.
    pub(super) fn open_trash_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::Trash {
            // The tab can already be active when a note is trashed from a different view. Refresh
            // instead of returning: a stale `None` would leave "No trash is open" on screen.
            self.refresh_trash_state();
            self.log.event("trash", "refreshed the recycle bin");
            cx.notify();
            return;
        }
        if self.focus_existing_tab(TabView::Trash, window, cx) {
            self.refresh_trash_state();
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
            view: TabView::Trash,
            collapsed: BTreeSet::new(),
        });
        let entries = self.trash_entries();
        self.trash_state = Some(TrashState {
            entries,
            selected: None,
            empty_armed: None,
            delete_armed: None,
        });
        self.log.event("trash", "opened the recycle bin");
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn select_trashed_note(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(state) = self.trash_state.as_mut() {
            state.selected = Some(index);
            self.log
                .event("trash", &format!("selected trashed note {index}"));
        }
        cx.notify();
    }

    /// Restores a trashed note to its original path (item 8).
    pub(super) fn restore_trashed_note(&mut self, cx: &mut Context<Self>) {
        let id = self.trash_state.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.entries.get(i))
                .map(|e| e.id.clone())
        });
        let Some(id) = id else {
            self.status = "Select a trashed note first".to_string();
            cx.notify();
            return;
        };
        match crate::trash::restore(&self.vault_root, &id) {
            Ok(original) => {
                self.status = format!("Restored {original} from the trash");
                self.log.event("trash", &format!("restored {original}"));
                self.trash_state = Some(TrashState {
                    entries: self.trash_entries(),
                    selected: None,
                    empty_armed: None,
                    delete_armed: None,
                });
            }
            Err(e) => self.status = format!("Could not restore from the trash: {e}"),
        }
        cx.notify();
    }

    /// Deletes a trashed note permanently (item 8). The first click arms the button, a second click on the
    /// same entry within four seconds deletes: nothing is lost by one click beside Restore (REQ-VLT-17).
    pub(super) fn purge_trashed_note(&mut self, cx: &mut Context<Self>) {
        let id = self.trash_state.as_ref().and_then(|s| {
            s.selected
                .and_then(|i| s.entries.get(i))
                .map(|e| e.id.clone())
        });
        let Some(id) = id else {
            self.status = "Select a trashed note first".to_string();
            cx.notify();
            return;
        };
        let armed = self
            .trash_state
            .as_ref()
            .is_some_and(|s| delete_is_armed(s, &id));
        if !armed {
            if let Some(state) = self.trash_state.as_mut() {
                state.delete_armed = Some((id, Instant::now()));
            }
            self.log.event("trash", "delete forever armed");
            cx.notify();
            return;
        }
        match crate::trash::purge(&self.vault_root, &id) {
            Ok(()) => {
                self.status = "Deleted the note permanently".to_string();
                self.log.event("trash", "permanently deleted a note");
                self.trash_state = Some(TrashState {
                    entries: self.trash_entries(),
                    selected: None,
                    empty_armed: None,
                    delete_armed: None,
                });
            }
            Err(e) => self.status = format!("Could not delete permanently: {e}"),
        }
        cx.notify();
    }

    /// Restore or delete one row's note (D260: the row's own buttons act on that row).
    pub(super) fn trash_row_action(&mut self, index: usize, purge: bool, cx: &mut Context<Self>) {
        self.select_trashed_note(index, cx);
        if purge {
            self.purge_trashed_note(cx);
        } else {
            self.restore_trashed_note(cx);
        }
    }

    /// Empty trash: the first click arms it, a second click within four seconds deletes every trashed note for
    /// good (D260). Nothing is deleted by one click.
    pub(super) fn empty_trash(&mut self, cx: &mut Context<Self>) {
        let armed = self
            .trash_state
            .as_ref()
            .and_then(|s| s.empty_armed)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        if !armed {
            if let Some(state) = self.trash_state.as_mut() {
                state.empty_armed = Some(Instant::now());
            }
            self.log.event("trash", "empty trash armed");
            cx.notify();
            return;
        }
        let ids: Vec<String> = self
            .trash_state
            .as_ref()
            .map(|s| s.entries.iter().map(|e| e.id.clone()).collect())
            .unwrap_or_default();
        let mut failed = 0usize;
        for id in &ids {
            if crate::trash::purge(&self.vault_root, id).is_err() {
                failed += 1;
            }
        }
        self.trash_state = Some(TrashState {
            entries: self.trash_entries(),
            selected: None,
            empty_armed: None,
            delete_armed: None,
        });
        self.log.event(
            "trash",
            &format!(
                "emptied the trash: {} deleted, {failed} failed",
                ids.len() - failed
            ),
        );
        self.status = if failed == 0 {
            "Emptied the trash".to_string()
        } else {
            format!("Could not delete {failed} trashed notes")
        };
        cx.notify();
    }

    /// The Trash tab (D260, plan §9.2): a title with Empty trash on the right, then one full-width row per trashed
    /// note with its human deletion date and its own Restore and Delete forever buttons.
    pub(super) fn trash_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(state) = self.trash_state.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("trash.none_open"))
                .into_any_element();
        };
        let armed = state
            .empty_armed
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        let header = div()
            .h(px(44. * self.metrics.ui_scale))
            .flex_none()
            .px(px(16. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(
                div()
                    .flex_1()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                    .child(self.msg("menu.trash").to_uppercase()),
            )
            .child(self.button(
                "trash-empty",
                Content::Label(self.msg(if armed {
                    "trash.empty_confirm"
                } else {
                    "trash.empty_all"
                })),
                Variant::Danger,
                Size::Sm,
                ButtonState::disabled(state.entries.is_empty()),
                act(|this, _window, cx| this.empty_trash(cx)),
                cx,
            ));
        let mut list = div()
            .id("trash-list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if state.entries.is_empty() {
            list = list.child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("trash.empty")),
            );
        }
        for (i, entry) in state.entries.iter().enumerate() {
            let chosen = state.selected == Some(i);
            let original = entry.original.clone();
            let deleted = self.msgf(
                "trash.deleted_at",
                &[(
                    "when",
                    &crate::humandate::human_date_local(entry.deleted_at),
                )],
            );
            list = list.child(
                div()
                    .px(self.metrics.space(2))
                    .py(self.metrics.space(1))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(self.metrics.space(2))
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .child(
                        self.list_row(
                            format!("trash-entry-{i}"),
                            true,
                            chosen,
                            act(move |this, _window, cx| this.select_trashed_note(i, cx)),
                            cx,
                        )
                        .flex_1()
                        .role(Role::ListItem)
                        .aria_label(format!("{original}: {deleted}"))
                        .aria_selected(chosen)
                        .child(self.row_text(original, Some(deleted))),
                    )
                    .child(self.button(
                        ("trash-restore", i),
                        Content::Label(self.msg("trash.restore")),
                        Variant::Secondary,
                        Size::Sm,
                        ButtonState::default(),
                        act(move |this, _window, cx| this.trash_row_action(i, false, cx)),
                        cx,
                    ))
                    .child(self.button(
                        ("trash-purge", i),
                        Content::Label(self.msg(if delete_is_armed(state, &entry.id) {
                            "trash.delete_confirm"
                        } else {
                            "trash.delete_forever"
                        })),
                        Variant::Danger,
                        Size::Sm,
                        ButtonState::default(),
                        act(move |this, _window, cx| this.trash_row_action(i, true, cx)),
                        cx,
                    )),
            );
        }
        div()
            .id("trash-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }
}

/// Whether the next click on this entry's Delete forever button deletes it.
fn delete_is_armed(state: &TrashState, id: &str) -> bool {
    state
        .delete_armed
        .as_ref()
        .is_some_and(|(armed, at)| armed == id && at.elapsed() < Duration::from_secs(4))
}

/// The cache key of the version at `position` in `indices` (newest first): the notes its commit
/// changed, against the next older version, or the empty tree for the oldest (D268 §8.5).
fn timeline_key(
    history: &HistoryState,
    indices: &[usize],
    position: usize,
) -> (Option<String>, String) {
    let to = history.entries[indices[position]].commit.0.clone();
    let from = indices
        .get(position + 1)
        .map(|older| history.entries[*older].commit.0.clone());
    (from, to)
}

/// The timeline tick's hover text: the notes changed in that version, or why they could not be read.
fn timeline_tip(history: &HistoryState, key: &(Option<String>, String)) -> String {
    match history.diffs.get(key) {
        Some(Ok(paths)) if paths.is_empty() => "No notes changed".to_string(),
        Some(Ok(paths)) => {
            let shown: Vec<&str> = paths.iter().take(8).map(String::as_str).collect();
            if paths.len() > shown.len() {
                format!(
                    "Changed: {} and {} more",
                    shown.join(", "),
                    paths.len() - shown.len()
                )
            } else {
                format!("Changed: {}", shown.join(", "))
            }
        }
        Some(Err(message)) => message.clone(),
        None => "Changed notes are not loaded".to_string(),
    }
}

/// Take every tab showing `path` out of one pane, and return their views.
fn take_tabs_of(tabs: &mut TabList<NoteTab>, path: &VaultPath) -> Vec<ViewId> {
    let ids: Vec<TabId> = tabs
        .tabs()
        .iter()
        .filter(|t| t.payload.open.as_ref().is_some_and(|o| &o.path == path))
        .map(|t| t.id)
        .collect();
    ids.into_iter()
        .filter_map(|id| tabs.take(id))
        .filter_map(|t| t.payload.open.map(|o| o.view))
        .collect()
}
