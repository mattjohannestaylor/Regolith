//! The list under the caret while a link or a tag is typed (D360). What is asked for and how the
//! offers are ordered is in `crate::completion`; this draws the list and writes the choice.

use regolith_markdown_editor_engine::{Dismiss, Down, Indent, Newline, Up};
use regolith_markdown_vault_core::{NewLinkFormat, format_new_link};

use super::*;
use crate::completion::{Asked, Offer, SHOWN, Wanted, asked_at, rank};

/// The open list.
pub(super) struct Completing {
    editor: Entity<EditorState>,
    asked: Asked,
    offers: Vec<Offer>,
    selected: usize,
}

impl RootView {
    /// The note's text or caret changed. Typing opens the list; moving the caret only keeps or
    /// closes it.
    pub(super) fn update_completion(
        &mut self,
        source: &Entity<EditorState>,
        typed: bool,
        cx: &mut Context<Self>,
    ) {
        let was = self.completing.take();
        if !typed && was.is_none() {
            return;
        }
        if *source != self.editor() || !matches!(self.tab().view, TabView::Note | TabView::Loose) {
            return;
        }
        let asked = {
            let editor = source.read(cx);
            let (anchor, head) = editor.selection();
            (anchor == head)
                .then(|| asked_at(editor.text(), head))
                .flatten()
                .filter(|asked| !in_code(editor.text(), asked.replace.start))
        };
        let Some(asked) = asked else {
            self.completion_refused = None;
            return;
        };
        let start = asked.replace.start;
        if self.completion_refused == Some(start)
            || (!typed && was.is_some_and(|w| w.asked.replace.start != start))
        {
            return;
        }
        let offers = self.completion_offers(&asked);
        if !offers.is_empty() {
            self.completing = Some(Completing {
                editor: source.clone(),
                asked,
                offers,
                selected: 0,
            });
        }
        cx.notify();
    }

    fn completion_offers(&self, asked: &Asked) -> Vec<Offer> {
        match &asked.wanted {
            Wanted::Note => self
                .with_session(|s| s.index().quick_switch(&asked.typed, SHOWN))
                .unwrap_or_default()
                .into_iter()
                .map(|hit| {
                    let (label, detail) = crate::overlays::title_and_folder(&hit.path);
                    Offer {
                        label,
                        detail,
                        value: hit.path,
                    }
                })
                .collect(),
            Wanted::Heading(page) => {
                let headings = self.linked_headings(page).into_iter().map(|text| Offer {
                    label: text.clone(),
                    detail: String::new(),
                    value: text,
                });
                rank(headings, &asked.typed)
            }
            Wanted::Tag => {
                let tags = self
                    .with_session(|s| s.index().tags())
                    .unwrap_or_default()
                    .into_iter()
                    // The tag under the caret may already be in the index as far as it is typed.
                    .filter(|tag| tag.name != asked.typed)
                    .map(|tag| Offer {
                        label: tag.name.clone(),
                        detail: String::new(),
                        value: tag.name,
                    });
                rank(tags, &asked.typed)
            }
        }
    }

    /// The headings of the note a link names, or of the open note for an empty name.
    fn linked_headings(&self, page: &str) -> Vec<String> {
        let Some(from) = self.open_ref().map(|open| open.path.clone()) else {
            return Vec::new();
        };
        self.with_session(|s| match s.resolve_link(&from, page) {
            Resolution::Resolved(path) => s.index().headings(path.as_str()),
            _ => Vec::new(),
        })
        .unwrap_or_default()
        .into_iter()
        .map(|heading| heading.text)
        .collect()
    }

    /// Write the chosen offer in place of what was typed.
    fn complete(&mut self, chosen: usize, cx: &mut Context<Self>) {
        let Some(list) = self.completing.take() else {
            return;
        };
        let Some(offer) = list.offers.get(chosen) else {
            return;
        };
        let Asked {
            wanted, replace, ..
        } = list.asked;
        let text = match &wanted {
            Wanted::Tag => format!("#{}", offer.value),
            Wanted::Heading(page) => heading_link(page, &offer.value),
            Wanted::Note => self.link_to(&offer.value),
        };
        self.log
            .event("complete", &format!("{wanted:?}: {}", offer.label));
        self.completion_refused = Some(replace.start);
        let editor = list.editor;
        editor.update(cx, |ed, cx| {
            let end = replace.end.min(ed.text().len());
            ed.replace_range(replace.start..end, &text, cx);
        });
        self.push_editor_edits(&editor, cx);
        self.refresh_outline(cx);
        self.schedule_autosave(cx);
        cx.notify();
    }

    /// The shortest wiki-link that leads from the open note to `path`.
    fn link_to(&self, path: &str) -> String {
        let plain = || format!("[[{}]]", path.strip_suffix(".md").unwrap_or(path));
        let (Some(from), Ok(target)) = (
            self.open_ref().map(|open| open.path.clone()),
            VaultPath::new(path),
        ) else {
            return plain();
        };
        self.with_session(|s| {
            format_new_link(
                &NewLinkFormat::default(),
                &from,
                &target,
                None,
                None,
                false,
                &s.link_candidates(),
            )
        })
        .unwrap_or_else(plain)
    }

    fn move_completion(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let Some(list) = self.completing.as_mut() else {
            return false;
        };
        let count = list.offers.len() as isize;
        list.selected = (list.selected as isize + step).rem_euclid(count) as usize;
        cx.notify();
        true
    }

    fn choose_completion(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(selected) = self.completing.as_ref().map(|list| list.selected) else {
            return false;
        };
        self.complete(selected, cx);
        true
    }

    /// The keys the open list takes before the editor sees them.
    pub(super) fn completion_keys(&self, pane: Div, cx: &mut Context<Self>) -> Div {
        pane.capture_action(cx.listener(|this, _: &Up, _, cx| {
            if this.move_completion(-1, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Down, _, cx| {
            if this.move_completion(1, cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Newline, _, cx| {
            if this.choose_completion(cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Indent, _, cx| {
            if this.choose_completion(cx) {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Dismiss, _, cx| {
            if let Some(list) = this.completing.take() {
                this.completion_refused = Some(list.asked.replace.start);
                this.log.event("complete", "closed");
                cx.notify();
                cx.stop_propagation();
            }
        }))
    }

    pub(super) fn completion_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let list = self.completing.as_ref()?;
        if list.editor != self.editor() || self.overlay.is_some() {
            return None;
        }
        let caret = list.editor.read(cx).caret_screen_bounds()?;
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let size = window.viewport_size();
        let row_height = 28.0 * unit;
        let width = 320.0 * unit;
        let height = list.offers.len() as f32 * row_height + 10.0 * unit;
        let (left, top) = (f32::from(caret.origin.x), f32::from(caret.origin.y));
        let below = top + f32::from(caret.size.height) + 4.0 * unit;
        // Above the line when there is no room under it.
        let y = if below + height > f32::from(size.height) {
            (top - height - 4.0 * unit).max(0.0)
        } else {
            below
        };
        let x = left.min(f32::from(size.width) - width).max(0.0);
        let rows: Vec<AnyElement> = list
            .offers
            .iter()
            .enumerate()
            .map(|(i, offer)| {
                let selected = i == list.selected;
                self.list_row(
                    ("completion-row", i),
                    false,
                    selected,
                    act(move |this, _window, cx| {
                        this.log.event("click", &format!("completion row {i}"));
                        this.complete(i, cx)
                    }),
                    cx,
                )
                .role(Role::ListItem)
                .aria_label(offer.label.clone())
                .aria_selected(selected)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(offer.label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(width * 0.4))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(TypeRole::Caption.size(&self.metrics))
                        .text_color(rgb(p.muted))
                        .child(offer.detail.clone()),
                )
                .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("completion-list")
                .role(Role::List)
                .absolute()
                .occlude()
                .capture_any_mouse_down(cx.listener(|this, ev, _, _| this.note_press(ev)))
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .p(px(4. * unit))
                .flex()
                .flex_col()
                .border_1()
                .border_color(rgb(p.border_strong))
                .rounded(self.metrics.radius())
                .bg(rgb(p.surface))
                .text_size(TypeRole::Row.size(&self.metrics))
                .children(rows)
                .into_any_element(),
        )
    }
}

/// Whether the byte at `at` is inside a code block.
fn in_code(text: &str, at: usize) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    let line = text[..at].matches('\n').count();
    regolith_markdown_editor_engine::fenced_lines(&lines)
        .get(line)
        .copied()
        .unwrap_or(false)
}
