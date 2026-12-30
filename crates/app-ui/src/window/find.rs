//! In-note Find (D357): the second formatting-toolbar row while open, and the Find menu's actions.
//!
//! Matches come from the session document's own `Editor::find` — case, whole-word and regex are
//! the editor-core query's (REQ-ED-12). A loose tab has no session, so its matches come from a
//! throwaway editor over the view text. Ranges are converted to view offsets and painted by the
//! engine's `set_search`; stepping selects the match and scrolls it to the top, `jump_to`'s
//! shape. Replace (D360) shares the same toolbar row: one match and on to the next, or every match
//! as one undo step.

use super::*;

/// The first match at or after `caret`, wrapping to the first when `wrap` allows (D357).
fn first_match_from(matches: &[std::ops::Range<usize>], caret: usize, wrap: bool) -> Option<usize> {
    match matches.iter().position(|m| m.start >= caret) {
        Some(index) => Some(index),
        None if wrap && !matches.is_empty() => Some(0),
        None => None,
    }
}

/// The last match starting before `caret`, wrapping to the last when `wrap` allows (D357).
fn last_match_before(
    matches: &[std::ops::Range<usize>],
    caret: usize,
    wrap: bool,
) -> Option<usize> {
    match matches.iter().rposition(|m| m.start < caret) {
        Some(index) => Some(index),
        None if wrap && !matches.is_empty() => Some(matches.len() - 1),
        None => None,
    }
}

/// The match after (or before) `current`, wrapping at the ends when `wrap` allows (D357).
/// With no current match, stepping starts from the caret: forward takes the first match at or
/// after it, backward the last match before it — so Wrap off never wraps, not even on the
/// first step (D357 review).
fn step_match(
    matches: &[std::ops::Range<usize>],
    current: Option<usize>,
    forward: bool,
    wrap: bool,
    caret: usize,
) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let last = matches.len() - 1;
    let Some(current) = current.map(|index| index.min(last)) else {
        return if forward {
            first_match_from(matches, caret, wrap)
        } else {
            last_match_before(matches, caret, wrap)
        };
    };
    if forward {
        if current < last {
            Some(current + 1)
        } else if wrap {
            Some(0)
        } else {
            Some(current)
        }
    } else if current > 0 {
        Some(current - 1)
    } else if wrap {
        Some(last)
    } else {
        Some(current)
    }
}

impl RootView {
    /// Whether the active tab is a note the find can search (a vault note or a loose file).
    fn findable_tab(&self) -> bool {
        matches!(self.tab().view, TabView::Note | TabView::Loose)
    }

    fn note_find_query(&self, pattern: &str) -> regolith_markdown_editor_core::FindQuery {
        regolith_markdown_editor_core::FindQuery {
            pattern: pattern.to_string(),
            regex: self.note_find_regex,
            case_sensitive: self.note_find_case,
            whole_word: self.note_find_whole_word,
        }
    }

    /// The bar's query text, or empty when its box was never made.
    fn note_find_pattern(&self, cx: &mut Context<Self>) -> String {
        self.note_find
            .as_ref()
            .and_then(|state| state.query.as_ref())
            .map_or_else(String::new, |bx| bx.read(cx).text(cx))
    }

    /// Whether the bar is open on the focused pane's active editor.
    pub(super) fn note_find_open_here(&self) -> bool {
        let owner = self.editor().entity_id().as_u64();
        self.note_find
            .as_ref()
            .is_some_and(|state| state.open && state.editor.entity_id().as_u64() == owner)
    }

    /// Log a bad query once per distinct pattern (D357 review): while a bad regular expression
    /// sits in the box the refresh runs per keystroke and per tick, and one line per run says
    /// it all. The bar carries the state separately (`bad_query`) and says "Bad pattern".
    fn note_find_bad_log<E: std::fmt::Debug>(&mut self, pattern: &str, error: &E) {
        let line = format!("bad query {pattern:?}: {error:?}");
        let already = self
            .note_find
            .as_ref()
            .is_some_and(|state| state.last_bad_log.as_deref() == Some(line.as_str()));
        if !already {
            self.log.event("find", &line);
            if let Some(state) = &mut self.note_find {
                state.last_bad_log = Some(line);
            }
        }
    }

    /// The active note's matches for `pattern`, in view offsets (D357). An empty pattern matches
    /// nothing; a bad regular expression matches nothing, is logged once, and reports `true` so
    /// the bar can say so instead of "No matches".
    fn note_find_matches(
        &mut self,
        pattern: &str,
        cx: &mut Context<Self>,
    ) -> (Vec<std::ops::Range<usize>>, bool) {
        if pattern.is_empty() {
            return (Vec::new(), false);
        }
        let query = self.note_find_query(pattern);
        if let Some(open) = self.tab().open.as_ref() {
            let doc = open.doc;
            let found = self.with_session(|session| {
                let editor = session.editor(doc)?;
                Some(editor.find(&query))
            });
            let ranges = match found.flatten() {
                Some(Ok(ranges)) => ranges,
                Some(Err(error)) => {
                    self.note_find_bad_log(pattern, &error);
                    return (Vec::new(), true);
                }
                None => return (Vec::new(), false),
            };
            let map = &open.map;
            return (
                ranges
                    .iter()
                    .map(|range| map.to_editor(range.start)..map.to_editor(range.end))
                    .collect(),
                false,
            );
        }
        // A loose tab has no session: a throwaway editor over the view text answers the same
        // query, and its ranges are already view offsets.
        let text = self.editor().read(cx).text().to_string();
        let editor = regolith_markdown_editor_core::new_editor(&text);
        match editor.find(&query) {
            Ok(ranges) => (ranges, false),
            Err(error) => {
                self.note_find_bad_log(pattern, &error);
                (Vec::new(), true)
            }
        }
    }

    /// Paint the matches on the engine and, when `select`, put the selection on the current one
    /// and scroll it to the top of the pane (the `jump_to` shape) (D357).
    fn apply_note_find(&mut self, select: bool, cx: &mut Context<Self>) {
        let Some(state) = &self.note_find else {
            return;
        };
        let editor = state.editor.clone();
        let matches = state.matches.clone();
        let current = state.current;
        let range = current.and_then(|index| matches.get(index).cloned());
        editor.update(cx, |ed, cx| {
            ed.set_search(matches, current, cx);
            if select && let Some(range) = &range {
                ed.set_selection(range.start, range.end, cx);
            }
        });
        if select
            && let Some(range) = range
            && let Some(top) = editor.read(cx).offset_screen_top(range.start)
        {
            let scroll = self.scroll();
            let bounds = scroll.bounds();
            let moved = scroll.offset();
            scroll.set_offset(point(moved.x, moved.y - (top - bounds.origin.y)));
        }
    }

    /// Recompute the matches for the bar's text and paint them (D357). `from_caret` picks the
    /// first match at or after the caret (typing and option changes, and logs the count);
    /// otherwise the current index is kept, clamped (the tick following edits, silently).
    fn note_find_refresh(&mut self, from_caret: bool, cx: &mut Context<Self>) {
        if !self.findable_tab() {
            return;
        }
        // The session may not hold the view's latest keystrokes yet (D357 review): push them
        // first, or the matches are computed over stale text and paint wrong ranges.
        let editor = self.editor();
        self.push_editor_edits(&editor, cx);
        let pattern = self.note_find_pattern(cx);
        let (matches, bad_query) = self.note_find_matches(&pattern, cx);
        let current = if from_caret {
            // Anchor at the current match when the selection is still on it (D357 review):
            // after a step the caret sits at the match's end, and anchoring there would
            // advance to the next match on every keystroke in the box.
            let (anchor, head) = self.editor().read(cx).selection();
            let caret = self
                .note_find
                .as_ref()
                .and_then(|state| {
                    state
                        .current
                        .and_then(|index| state.matches.get(index).cloned())
                })
                .filter(|range| range.start == anchor.min(head) && range.end == anchor.max(head))
                .map_or(head, |range| range.start);
            first_match_from(&matches, caret, self.note_find_wrap)
        } else {
            self.note_find
                .as_ref()
                .and_then(|state| state.current)
                .filter(|_| !matches.is_empty())
                .map(|index| index.min(matches.len() - 1))
        };
        let version = self.tab().open.as_ref().map(|open| open.version);
        let total = matches.len();
        if let Some(state) = &mut self.note_find {
            state.matches = matches;
            state.current = current;
            state.version = version;
            state.bad_query = bad_query;
            if !bad_query {
                state.last_bad_log = None;
            }
            state.loose_seen = state.loose_version;
        }
        self.apply_note_find(from_caret, cx);
        if from_caret {
            self.log
                .event("find", &format!("{total} matches for {pattern:?}"));
        }
    }

    /// Open the bar on the active note, making its text box the first time (D357). Another tab's
    /// bar loses its highlights before the state changes hands. `refresh` re-searches at once
    /// (a fresh open or a reopen); stepping passes false and chooses its own match.
    fn open_note_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>, refresh: bool) {
        let editor = self.editor();
        let owner = editor.entity_id().as_u64();
        if let Some(old) = &self.note_find
            && old.editor.entity_id().as_u64() != owner
        {
            let old_editor = old.editor.clone();
            old_editor.update(cx, |ed, cx| ed.set_search(Vec::new(), None, cx));
        }
        let needs_box = self.note_find.as_ref().is_none_or(|state| {
            state.editor.entity_id().as_u64() != owner || state.query.is_none()
        });
        if needs_box {
            let placeholder = self.msg("note_find.placeholder");
            let bx = cx.new(|cx| TextBox::new(placeholder, window, cx));
            cx.subscribe(
                &bx,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_note_find_event(&source, *event, cx);
                },
            )
            .detach();
            self.note_find = Some(NoteFind {
                editor: editor.clone(),
                open: false,
                query: Some(bx),
                matches: Vec::new(),
                current: None,
                version: None,
                replace: None,
                bad_query: false,
                last_bad_log: None,
                loose_version: 0,
                loose_seen: 0,
            });
        }
        if let Some(state) = &mut self.note_find {
            state.open = true;
            state.editor = editor;
        }
        if let Some(bx) = self
            .note_find
            .as_ref()
            .and_then(|state| state.query.clone())
        {
            bx.update(cx, |bx, cx| bx.focus(window, cx));
        }
        if refresh {
            self.note_find_refresh(true, cx);
        }
    }

    /// Close the bar and clear its highlights (D357). The typed query stays in the box for the
    /// next open.
    fn close_note_find(&mut self, cx: &mut Context<Self>) {
        // The box held keyboard focus; unmounting it would strand focus on a handle outside
        // the tree and keys (ctrl-f included) would stop reaching the window. `render` hands
        // focus back to the editor on the next frame (D357 review).
        if self.note_find.as_ref().is_some_and(|state| state.open) {
            self.note_find_refocus = true;
        }
        if let Some(state) = &mut self.note_find {
            state.open = false;
            state.replace = None;
            state.matches = Vec::new();
            state.current = None;
            state.version = None;
            let editor = state.editor.clone();
            editor.update(cx, |ed, cx| ed.set_search(Vec::new(), None, cx));
        }
        self.log.event("find", "closed");
        cx.notify();
    }

    /// Opens the Find bar of the active note, or closes it there (D357, `ctrl-f` on a note; a
    /// PDF keeps its own bar on the same chord).
    pub(super) fn toggle_note_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.findable_tab() {
            self.log.event("find", "refused: no note is open");
            return;
        }
        if self.note_find_open_here() {
            self.close_note_find(cx);
            return;
        }
        self.open_note_find_bar(window, cx, true);
        self.log.event("find", "opened");
        cx.notify();
    }

    /// Move to the next or previous match (D357), opening the bar first when it is shut here.
    pub(super) fn step_note_find(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.findable_tab() {
            self.log.event("find", "refused: no note is open");
            return;
        }
        if !self.note_find_open_here() {
            self.open_note_find_bar(window, cx, false);
        }
        let pattern = self.note_find_pattern(cx);
        let (matches, bad_query) = self.note_find_matches(&pattern, cx);
        let previous = self.note_find.as_ref().and_then(|state| state.current);
        let caret = self.editor().read(cx).cursor();
        let current = step_match(&matches, previous, forward, self.note_find_wrap, caret);
        let version = self.tab().open.as_ref().map(|open| open.version);
        let total = matches.len();
        if let Some(state) = &mut self.note_find {
            state.matches = matches;
            state.current = current;
            state.version = version;
            state.bad_query = bad_query;
            if !bad_query {
                state.last_bad_log = None;
            }
            state.loose_seen = state.loose_version;
        }
        self.apply_note_find(true, cx);
        match current {
            Some(index) => self
                .log
                .event("find", &format!("match {} of {total}", index + 1)),
            None => self.log.event("find", "no match"),
        }
        cx.notify();
    }

    /// Open the bar with its Replace controls, or hide them again.
    pub(super) fn toggle_note_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.findable_tab() {
            self.log.event("find", "refused: no note is open");
            return;
        }
        let was_open = self.note_find_open_here();
        if !was_open {
            self.open_note_find_bar(window, cx, true);
        } else if self.note_find.as_ref().is_some_and(|s| s.replace.is_some()) {
            if let Some(state) = &mut self.note_find {
                state.replace = None;
                // The Replace box may have held the keyboard focus.
                if let Some(query) = state.query.clone() {
                    query.update(cx, |bx, cx| bx.focus(window, cx));
                }
            }
            self.log.event("find", "replace closed");
            cx.notify();
            return;
        }
        if self.note_find.as_ref().is_some_and(|s| s.replace.is_none()) {
            let placeholder = self.msg("note_find.replace_placeholder");
            let bx = cx.new(|cx| TextBox::new(placeholder, window, cx));
            cx.subscribe(&bx, |this: &mut RootView, _, event: &TextBoxEvent, cx| {
                match event {
                    TextBoxEvent::Submit => this.replace_note_find(false, cx),
                    TextBoxEvent::Next => this.step_note_find_inner(true, cx),
                    TextBoxEvent::Previous => this.step_note_find_inner(false, cx),
                    TextBoxEvent::Cancel => this.close_note_find(cx),
                    TextBoxEvent::Changed => {}
                }
                cx.notify();
            })
            .detach();
            // A search is already typed when the bar was open; the next thing to type is this.
            if was_open {
                bx.update(cx, |bx, cx| bx.focus(window, cx));
            }
            if let Some(state) = &mut self.note_find {
                state.replace = Some(bx);
            }
        }
        self.log.event("find", "replace opened");
        cx.notify();
    }

    /// Replace the current match and go to the next one, or replace every match.
    fn replace_note_find(&mut self, all: bool, cx: &mut Context<Self>) {
        if !self.note_find_open_here() {
            return;
        }
        let editor = self.editor();
        if editor.read(cx).is_read_only() {
            self.status = self.msg("note_find.read_only");
            cx.notify();
            return;
        }
        // The matches of the text as it is now, not as it was at the last frame.
        self.note_find_refresh(false, cx);
        let Some(state) = self.note_find.as_ref() else {
            return;
        };
        let Some(with) = state.replace.as_ref().map(|bx| bx.read(cx).text(cx)) else {
            return;
        };
        let ranges = if all {
            state.matches.clone()
        } else {
            state
                .current
                .and_then(|index| state.matches.get(index).cloned())
                .into_iter()
                .collect()
        };
        let Some(first) = ranges.first().cloned() else {
            // Nothing chosen yet: go to a match first, so it is seen before it is replaced.
            self.step_note_find_inner(true, cx);
            return;
        };
        editor.update(cx, |ed, cx| {
            // From the end, so the ranges before stay right. The queue becomes one undo step.
            for range in ranges.iter().rev().filter(|r| !r.is_empty()) {
                ed.replace_range(range.clone(), &with, cx);
            }
            if !all {
                ed.set_cursor(first.start + with.len(), cx);
            }
        });
        self.push_editor_edits(&editor, cx);
        self.refresh_outline(cx);
        self.schedule_autosave(cx);
        self.log
            .event("find", &format!("replaced {} of the matches", ranges.len()));
        if let Some(state) = &mut self.note_find {
            state.current = None;
        }
        self.note_find_refresh(!all, cx);
        self.status = if ranges.len() == 1 {
            self.msg("note_find.replaced_one")
        } else {
            self.msgf(
                "note_find.replaced_many",
                &[("count", &ranges.len().to_string())],
            )
        };
        cx.notify();
    }

    /// Flip one search option (D357); the Find menu and the bar chips share this one path, and
    /// an open bar re-searches at once.
    pub(super) fn toggle_note_find_option(
        &mut self,
        option: NoteFindOption,
        cx: &mut Context<Self>,
    ) {
        // The palette can reach this on a surface with no note (D357 review); the menu rows
        // are greyed off-note, and the option must not flip silently there either.
        if !self.findable_tab() {
            self.log.event("find", "refused: no note is open");
            return;
        }
        let (name, value) = match option {
            NoteFindOption::Case => ("case", &mut self.note_find_case),
            NoteFindOption::WholeWord => ("whole word", &mut self.note_find_whole_word),
            NoteFindOption::Regex => ("regex", &mut self.note_find_regex),
            NoteFindOption::Wrap => ("wrap", &mut self.note_find_wrap),
        };
        *value = !*value;
        self.log.event(
            "find",
            &format!("option {name} {}", if *value { "on" } else { "off" }),
        );
        if self.note_find_open_here() {
            self.note_find_refresh(true, cx);
        }
        cx.notify();
    }

    /// What the Find bar's text box did (D357): a new search as the text changes, a step on
    /// Enter, Up and Down, and the bar closes on Escape — the PDF bar's shape.
    pub(super) fn on_note_find_event(
        &mut self,
        source: &Entity<TextBox>,
        event: TextBoxEvent,
        cx: &mut Context<Self>,
    ) {
        let mine = self.note_find.as_ref().is_some_and(|state| {
            state
                .query
                .as_ref()
                .is_some_and(|bx| bx.entity_id().as_u64() == source.entity_id().as_u64())
                && state.editor.entity_id().as_u64() == self.editor().entity_id().as_u64()
        });
        if !mine {
            return;
        }
        match event {
            TextBoxEvent::Changed => self.note_find_refresh(true, cx),
            TextBoxEvent::Submit | TextBoxEvent::Next => {
                // The window is not at hand in an event closure borrow; stepping needs none.
                self.step_note_find_inner(true, cx);
            }
            TextBoxEvent::Previous => self.step_note_find_inner(false, cx),
            TextBoxEvent::Cancel => self.close_note_find(cx),
        }
        cx.notify();
    }

    /// `step_note_find` for callers without a `Window` (the box's own events): the bar is
    /// already open there, so no focus dance is needed.
    fn step_note_find_inner(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !self.findable_tab() {
            return;
        }
        let pattern = self.note_find_pattern(cx);
        let (matches, bad_query) = self.note_find_matches(&pattern, cx);
        let previous = self.note_find.as_ref().and_then(|state| state.current);
        let caret = self.editor().read(cx).cursor();
        let current = step_match(&matches, previous, forward, self.note_find_wrap, caret);
        let version = self.tab().open.as_ref().map(|open| open.version);
        let total = matches.len();
        if let Some(state) = &mut self.note_find {
            state.matches = matches;
            state.current = current;
            state.version = version;
            state.bad_query = bad_query;
            if !bad_query {
                state.last_bad_log = None;
            }
            state.loose_seen = state.loose_version;
        }
        self.apply_note_find(true, cx);
        match current {
            Some(index) => self
                .log
                .event("find", &format!("match {} of {total}", index + 1)),
            None => self.log.event("find", "no match"),
        }
    }

    /// Follow edits while the bar is open (D357): when the vault document's version moves, the
    /// highlights are recomputed without stealing the selection being typed with. A loose tab
    /// has no document version, so its pushed edits bump `loose_version` instead (D357 review).
    pub(super) fn tick_note_find(&mut self, cx: &mut Context<Self>) {
        if !self.note_find_open_here() {
            return;
        }
        if self.tab().open.is_some() {
            let version = self.tab().open.as_ref().map(|open| open.version);
            if self.note_find.as_ref().and_then(|state| state.version) == version {
                return;
            }
        } else if self
            .note_find
            .as_ref()
            .is_some_and(|state| state.loose_version == state.loose_seen)
        {
            return;
        }
        self.note_find_refresh(false, cx);
    }

    /// The second formatting-toolbar row while Find/Replace is open on the active note or loose
    /// tab (D357, D360): the query box, match count, stepping and option buttons, the Replace box
    /// and buttons while that option is shown, and the close button pinned to the far right. It
    /// fills the bar's full width on one line and replaces the second wrapped row inside the same
    /// bar chrome, leaving the first wrapped row unchanged (see `formatting_bar_for` and
    /// `note_find_toolbar` in `window.rs`).
    pub(super) fn note_find_toolbar_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.note_find.as_ref()?;
        if !state.open || state.editor.entity_id().as_u64() != self.editor().entity_id().as_u64() {
            return None;
        }
        let unit = self.metrics.ui_scale;
        let find = state.query.clone()?;
        let summary = if find.read(cx).text(cx).is_empty() {
            String::new()
        } else if state.bad_query {
            self.msg("note_find.bad_regex")
        } else if state.matches.is_empty() {
            self.msg("note_find.none")
        } else {
            // With Wrap off and the caret past the last match there is no current match; show
            // what the up/down buttons will do rather than a misleading "0 of N".
            self.msgf(
                "note_find.count",
                &[
                    (
                        "current",
                        &state
                            .current
                            .map_or_else(|| "-".to_string(), |index| (index + 1).to_string()),
                    ),
                    ("total", &state.matches.len().to_string()),
                ],
            )
        };
        // The chips are written out, not built by a helper closure, so each literal id is where
        // the control inventory reads it (`scripts/inventory_controls.py`) (D357 review).
        let mut row = div()
            .w_full()
            .min_h(px(FORMAT_BAR_ROW_HEIGHT * unit))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(1))
            .child(self.find_box(find, cx))
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(TypeRole::Row.size(&self.metrics))
                    .text_color(rgb(self.palette.muted))
                    .child(summary),
            )
            .child(self.button(
                "note-find-previous",
                Content::Label(self.msg("pdf.find_previous")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                act(|this, window, cx| {
                    this.log.event("click", "note find previous");
                    this.step_note_find(false, window, cx);
                }),
                cx,
            ))
            .child(self.button(
                "note-find-next",
                Content::Label(self.msg("pdf.find_next")),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default(),
                act(|this, window, cx| {
                    this.log.event("click", "note find next");
                    this.step_note_find(true, window, cx);
                }),
                cx,
            ))
            .child(self.button(
                "note-find-case",
                Content::Label(self.msg("note_find.case")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(self.note_find_case).tip(self.msg("note_find.case_tip")),
                act(|this, _window, cx| {
                    this.log.event("click", "note find note-find-case");
                    this.toggle_note_find_option(NoteFindOption::Case, cx);
                }),
                cx,
            ))
            .child(
                self.button(
                    "note-find-whole-word",
                    Content::Label(self.msg("note_find.whole_word")),
                    Variant::Toggle,
                    Size::Sm,
                    ButtonState::on(self.note_find_whole_word)
                        .tip(self.msg("note_find.whole_word_tip")),
                    act(|this, _window, cx| {
                        this.log.event("click", "note find note-find-whole-word");
                        this.toggle_note_find_option(NoteFindOption::WholeWord, cx);
                    }),
                    cx,
                ),
            )
            .child(self.button(
                "note-find-regex",
                Content::Label(self.msg("note_find.regex")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(self.note_find_regex).tip(self.msg("note_find.regex_tip")),
                act(|this, _window, cx| {
                    this.log.event("click", "note find note-find-regex");
                    this.toggle_note_find_option(NoteFindOption::Regex, cx);
                }),
                cx,
            ))
            .child(self.button(
                "note-find-wrap",
                Content::Label(self.msg("note_find.wrap")),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(self.note_find_wrap).tip(self.msg("note_find.wrap_tip")),
                act(|this, _window, cx| {
                    this.log.event("click", "note find note-find-wrap");
                    this.toggle_note_find_option(NoteFindOption::Wrap, cx);
                }),
                cx,
            ));
        if let Some(with) = state.replace.clone() {
            row = row
                .child(self.find_box(with, cx))
                .child(self.button(
                    "note-replace-one",
                    Content::Label(self.msg("note_find.replace")),
                    Variant::Secondary,
                    Size::Sm,
                    ButtonState::disabled(state.matches.is_empty()),
                    act(|this, _window, cx| {
                        this.log.event("click", "note replace one");
                        this.replace_note_find(false, cx);
                    }),
                    cx,
                ))
                .child(self.button(
                    "note-replace-all",
                    Content::Label(self.msg("note_find.replace_all")),
                    Variant::Secondary,
                    Size::Sm,
                    ButtonState::disabled(state.matches.is_empty()),
                    act(|this, _window, cx| {
                        this.log.event("click", "note replace all");
                        this.replace_note_find(true, cx);
                    }),
                    cx,
                ));
        }
        Some(
            row.child(
                self.button(
                    "note-find-close",
                    Content::Icon("close"),
                    Variant::Ghost,
                    Size::Sm,
                    ButtonState::default().tip(self.msg("note_find.close_tip")),
                    act(|this, _window, cx| {
                        this.log.event("click", "note find close");
                        this.close_note_find(cx);
                    }),
                    cx,
                )
                .ml_auto(),
            ),
        )
    }

    /// A text box of a find bar. It gives up width first so the option buttons and count fit one
    /// line at 1280 px and UI scale 125 %, including when Replace is open.
    pub(super) fn find_box(&self, input: Entity<TextBox>, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        div()
            .flex_1()
            .min_w(px(80. * self.metrics.ui_scale))
            .max_w(px(360. * self.metrics.ui_scale))
            .h(px(26. * self.metrics.ui_scale))
            .px(px(6. * self.metrics.ui_scale))
            .border_1()
            .border_color(rgb(p.border_strong))
            .track_focus(&input.read(cx).focus_handle(cx))
            .focus(|s| s.border_color(rgb(p.focus)))
            .child(input)
    }
}

#[cfg(test)]
mod tests {
    use super::{first_match_from, last_match_before, step_match};

    fn ranges(count: usize) -> Vec<std::ops::Range<usize>> {
        (0..count).map(|i| i * 10..i * 10 + 3).collect()
    }

    #[test]
    fn first_match_from_the_caret_wraps_only_when_asked() {
        let matches = ranges(3);
        assert_eq!(first_match_from(&matches, 0, false), Some(0));
        assert_eq!(first_match_from(&matches, 11, false), Some(2));
        assert_eq!(first_match_from(&matches, 25, false), None);
        assert_eq!(first_match_from(&matches, 25, true), Some(0));
        assert_eq!(first_match_from(&[], 0, true), None);
        assert_eq!(last_match_before(&matches, 25, false), Some(2));
        assert_eq!(last_match_before(&matches, 0, false), None);
        assert_eq!(last_match_before(&matches, 0, true), Some(2));
    }

    #[test]
    fn stepping_wraps_at_the_ends_only_when_asked() {
        let matches = ranges(3);
        assert_eq!(step_match(&matches, Some(0), true, false, 0), Some(1));
        assert_eq!(step_match(&matches, Some(2), true, true, 0), Some(0));
        assert_eq!(step_match(&matches, Some(2), true, false, 0), Some(2));
        assert_eq!(step_match(&matches, Some(0), false, true, 0), Some(2));
        assert_eq!(step_match(&matches, Some(0), false, false, 0), Some(0));
        // No current match steps from the caret, honouring Wrap even on the first step
        // (D357 review: caret 25 is past every match, so only Wrap finds one).
        assert_eq!(step_match(&matches, None, true, false, 0), Some(0));
        assert_eq!(step_match(&matches, None, true, false, 25), None);
        assert_eq!(step_match(&matches, None, true, true, 25), Some(0));
        assert_eq!(step_match(&matches, None, false, false, 25), Some(2));
        assert_eq!(step_match(&matches, None, false, false, 0), None);
        assert_eq!(step_match(&matches, None, false, true, 0), Some(2));
        // A stale index past the end clamps instead of panicking.
        assert_eq!(step_match(&matches, Some(9), true, false, 0), Some(2));
        assert_eq!(step_match(&[], Some(0), true, true, 0), None);
    }
}
