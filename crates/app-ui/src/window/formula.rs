//! The formula editor (owner, 2026-12-22; D360): a dialog with the formula as it looks, edited in place, and its LaTeX
//! under it. Each follows the other.
//!
//! It opens on the formula at the caret, on a formula that is clicked, or empty for a new one. A formula the visual
//! editor cannot hold without losing something (`mathtext::visual`) is shown there and edited as LaTeX. The note is
//! written once, when the person says so, as one undoable edit; a formula that was not changed is not written at all.

use std::ops::Range;

use ratex_gpui::editor::model::Row;
use ratex_gpui::{Draw, MathEditor, MathNav, MathTheme, PAD, Rendered as Drawn};
use regolith_markdown_media::Raster;
use regolith_markdown_render_diagrams::{
    MATH_EM, MATH_PAD_EM, MathBackend, Renderer, Theme, rasterize_for_display,
};

use super::*;
use crate::mathtext::{Problem, latex_of, placed, problem, visual};

/// The size of a letter in the dialog, in layout units, before the text and window scales.
const FORMULA_SIZE: f32 = 28.;

/// The dialog while it is open.
pub(super) struct FormulaDialog {
    /// The editor whose text is written, and whether it is a canvas card's.
    target: Entity<EditorState>,
    is_card: bool,
    /// What is replaced, and what stood there when the dialog opened.
    range: Range<usize>,
    before: String,
    /// The LaTeX inside `range` when the dialog opened; `None` for a new formula.
    old: Option<(String, bool)>,
    block: bool,
    view: Entity<MathEditor>,
    source: Entity<TextBox>,
    /// The LaTeX as it is now.
    latex: String,
    /// Whether `view` holds this formula. Otherwise `picture` shows it.
    visual: bool,
    picture: Option<Drawn>,
    problem: Option<Problem>,
    /// Why the last try to write it failed.
    failed: Option<String>,
}

/// A formula in display style with the room around it that the visual editor counts on.
fn draw(latex: &str, size: f32, density: f32, color: gpui::Hsla) -> Option<Drawn> {
    let c = gpui::Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let foreground = format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b));
    let theme = Theme {
        id: foreground.clone(),
        foreground,
        // A formula is drawn on nothing; the backend does not read this.
        background: String::new(),
    };
    let formula = MathBackend.render_math(latex, true, &theme).ok()?;
    let ink = rasterize_for_display(&formula, size / MATH_EM * density).ok()?;
    let gap = ((PAD - MATH_PAD_EM * size).max(0.) * density).round() as u32;
    let (width, height) = (ink.width + 2 * gap, ink.height + 2 * gap);
    let mut rgba = vec![0_u8; width as usize * height as usize * 4];
    let line = ink.width as usize * 4;
    for (y, row) in ink.rgba.chunks_exact(line).enumerate() {
        let at = ((y + gap as usize) * width as usize + gap as usize) * 4;
        rgba[at..at + line].copy_from_slice(row);
    }
    let image = editor_image::render_image_from_raster(&Raster {
        width,
        height,
        rgba,
    })?;
    Some(Drawn {
        image,
        width: width as f32 / density,
        height: height as f32 / density,
    })
}

impl RootView {
    /// Open the dialog on the formula at the caret, on the selected text, or empty.
    pub(super) fn open_formula(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (target, is_card) = self.format_target();
        let note = matches!(self.tab().view, TabView::Note | TabView::Loose);
        if self.formula.is_some() || !(note || is_card) || target.read(cx).is_read_only() {
            self.log.event("formula", "nothing to edit here");
            return;
        }
        let ed = target.read(cx);
        let (a, b) = ed.selection();
        let range = a.min(b)..a.max(b);
        if range.is_empty()
            && let Some((range, source, inline)) = ed.formula_at(range.start)
        {
            self.formula_dialog(
                target,
                range,
                Some((source.to_string(), !inline)),
                window,
                cx,
            );
            return;
        }
        self.formula_dialog(target, range, None, window, cx);
    }

    /// Open the dialog for `range` of `target`: a formula (its LaTeX, and whether it is a block), or the place of a
    /// new one.
    pub(super) fn formula_dialog(
        &mut self,
        target: Entity<EditorState>,
        range: Range<usize>,
        old: Option<(String, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_card = self.format_target().1;
        let text = target.read(cx).text().to_string();
        let Some(before) = text.get(range.clone()).map(str::to_string) else {
            return;
        };
        let (latex, block) = old.clone().unwrap_or_else(|| {
            // On an empty line a formula of its own, in a line of text one in the line.
            let line_start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
            let line_end = text[range.end..]
                .find('\n')
                .map_or(text.len(), |at| range.end + at);
            let empty = text[line_start..line_end].trim().is_empty();
            (before.trim().to_string(), empty)
        });
        let p = self.palette;
        let theme = MathTheme {
            fg: rgb(p.text).into(),
            muted: rgb(p.muted).into(),
            panel: rgb(p.background).into(),
            border: rgb(p.border_subtle).into(),
            accent: rgb(p.accent).into(),
            accent_bg: with_alpha(p.accent, 0.18),
        };
        let size = FORMULA_SIZE * self.metrics.ui_scale;
        let row = visual(&latex);
        let is_visual = row.is_some();
        let pen: Draw = Rc::new(draw);
        let view = cx.new(|cx| MathEditor::docked(row.unwrap_or_default(), size, theme, pen, cx));
        cx.subscribe_in(
            &view,
            window,
            |this, _, event: &MathNav, window, cx| match event {
                MathNav::Changed => this.formula_drawn(cx),
                MathNav::Submit => this.formula_write(window, cx),
                MathNav::Cancel => this.close_formula("cancelled", window, cx),
                MathNav::Exit { .. } | MathNav::ContextMenu { .. } => {}
            },
        )
        .detach();
        let hint = self.msg("formula.latex_hint");
        let source = cx.new(|cx| TextBox::many_lines(hint, window, cx));
        source.update(cx, |b, cx| b.set_text(&latex, cx));
        cx.subscribe_in(
            &source,
            window,
            |this, _, event: &TextBoxEvent, window, cx| match event {
                TextBoxEvent::Changed => this.formula_typed(window, cx),
                TextBoxEvent::Cancel => this.close_formula("cancelled", window, cx),
                _ => {}
            },
        )
        .detach();
        if is_visual {
            view.read(cx).focus_handle().focus(window, cx);
        } else {
            source.update(cx, |b, cx| b.focus(window, cx));
        }
        self.log.event(
            "formula",
            &format!(
                "opened {} {} {}",
                if old.is_some() { "existing" } else { "new" },
                if block { "block" } else { "inline" },
                if is_visual { "visual" } else { "latex" },
            ),
        );
        self.formula = Some(FormulaDialog {
            target,
            is_card,
            range,
            before,
            old,
            block,
            view,
            source,
            latex,
            visual: is_visual,
            picture: None,
            problem: None,
            failed: None,
        });
        self.formula_check(window.scale_factor(), cx);
    }

    /// The formula was changed in the visual editor.
    fn formula_drawn(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.formula.as_mut() else {
            return;
        };
        let latex = latex_of(dialog.view.read(cx).root());
        dialog.latex.clone_from(&latex);
        dialog.source.update(cx, |b, cx| b.set_text(&latex, cx));
        let density = self.device_scale;
        self.formula_check(density, cx);
    }

    /// The LaTeX was typed.
    fn formula_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.formula.as_mut() else {
            return;
        };
        let latex = dialog.source.read(cx).text(cx);
        let row = visual(&latex);
        dialog.visual = row.is_some();
        dialog.latex = latex;
        if let Some(row) = row {
            dialog
                .view
                .update(cx, |view, cx| view.set_root(row, window, cx));
        }
        self.formula_check(window.scale_factor(), cx);
    }

    /// Look for problems, and draw what the visual editor does not hold.
    fn formula_check(&mut self, density: f32, cx: &mut Context<Self>) {
        let color: gpui::Hsla = rgb(self.palette.text).into();
        let size = FORMULA_SIZE * self.metrics.ui_scale;
        let Some(dialog) = self.formula.as_mut() else {
            return;
        };
        dialog.failed = None;
        dialog.problem = problem(&dialog.latex, dialog.block);
        let mut old = None;
        if dialog.visual {
            old = dialog.picture.take();
        } else if let Some(picture) = draw(&dialog.latex, size, density.max(1.), color) {
            // While a command is half typed the last picture stays.
            old = dialog.picture.replace(picture);
        }
        if let Some(old) = old {
            cx.drop_image(old.image, None);
        }
        cx.notify();
    }

    /// Close without writing.
    pub(super) fn close_formula(&mut self, why: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.formula.take() else {
            return;
        };
        if let Some(picture) = dialog.picture {
            cx.drop_image(picture.image, None);
        }
        self.log.event("formula", why);
        dialog.target.update(cx, |ed, cx| ed.focus(window, cx));
        cx.notify();
    }

    /// Write the formula into the note, as one edit, and close.
    pub(super) fn formula_write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.formula.as_ref() else {
            return;
        };
        if dialog.problem.is_some() {
            self.log.event("formula", "not written: it has a problem");
            return;
        }
        let same = dialog
            .old
            .as_ref()
            .is_some_and(|(latex, block)| *latex == dialog.latex && *block == dialog.block);
        if same {
            self.close_formula("closed unchanged", window, cx);
            return;
        }
        let target = dialog.target.clone();
        let is_card = dialog.is_card;
        let text = target.read(cx).text().to_string();
        // The note may have changed on disk meanwhile: the formula is found again, or nothing is written.
        let range = if text.get(dialog.range.clone()) == Some(dialog.before.as_str()) {
            Some(dialog.range.clone())
        } else if dialog.before.is_empty() || text.matches(dialog.before.as_str()).count() != 1 {
            None
        } else {
            text.find(dialog.before.as_str())
                .map(|at| at..at + dialog.before.len())
        };
        let Some(range) = range else {
            let message = self.msg("formula.note_changed");
            self.log.event("formula", "not written: the note changed");
            if let Some(dialog) = self.formula.as_mut() {
                dialog.failed = Some(message);
            }
            cx.notify();
            return;
        };
        let inside = dialog.old.as_ref().and_then(|(old, block)| {
            // Only the LaTeX is replaced: signs, quote marks and alignment stay as they are.
            let one_line = !dialog.latex.trim().contains('\n');
            (*block == dialog.block && !old.trim().is_empty() && (*block || one_line))
                .then(|| dialog.before.find(old.as_str()))
                .flatten()
                .map(|at| range.start + at..range.start + at + old.len())
        });
        let (range, put, caret) = match inside {
            Some(inside) => {
                let end = range.end - inside.end;
                let put = dialog.latex.trim().to_string();
                let caret = put.len() + end;
                (inside, put, caret)
            }
            None => {
                let (put, caret) = placed(&text, range.clone(), &dialog.latex, dialog.block);
                (range, put, caret)
            }
        };
        let caret = range.start + caret;
        self.log.event(
            "formula",
            &format!(
                "written {} {}",
                if dialog.block { "block" } else { "inline" },
                dialog.latex.trim().replace('\n', " ")
            ),
        );
        target.update(cx, |ed, cx| {
            ed.replace_range(range, &put, cx);
            let caret = caret.min(ed.text().len());
            ed.set_selection(caret, caret, cx);
        });
        if !is_card {
            self.push_editor_edits(&target, cx);
            self.refresh_outline(cx);
            self.schedule_autosave(cx);
        }
        self.close_formula("closed", window, cx);
    }

    /// Keys while the dialog is open. Shortcuts of the window do nothing; the ones that edit a text work in the
    /// visual editor too. Returns whether the key was used here.
    pub(super) fn formula_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.formula.as_ref() else {
            return false;
        };
        let m = &key.modifiers;
        let name = key.key.as_str();
        let (view, source) = (dialog.view.clone(), dialog.source.clone());
        let in_view = view.read(cx).focus_handle().is_focused(window);
        let command = (m.control || m.platform) && !m.alt;
        if command && name == "enter" {
            self.formula_write(window, cx);
            return true;
        }
        if name == "tab" && !(in_view && view.read(cx).typing_command()) {
            if in_view || !dialog.visual {
                source.update(cx, |b, cx| b.focus(window, cx));
            } else {
                view.read(cx).focus_handle().focus(window, cx);
            }
            cx.notify();
            return true;
        }
        if !in_view {
            return false;
        }
        match name {
            "z" | "y" if command => {
                let redo = name == "y" || m.shift;
                view.update(cx, |view, cx| view.undo_redo(redo, window, cx));
            }
            "a" if command => view.update(cx, |view, cx| view.select_all(cx)),
            "c" | "x" if command => {
                let picked = view.read(cx).selected_row();
                let latex = latex_of(picked.as_ref().unwrap_or_else(|| view.read(cx).root()));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(latex));
                if name == "x" && picked.is_some() {
                    view.update(cx, |view, cx| view.insert_row(Row::new(), window, cx));
                }
            }
            "v" if command => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let text = text.trim().trim_matches('$').trim();
                match visual(text) {
                    Some(row) => view.update(cx, |view, cx| view.insert_row(row, window, cx)),
                    None => {
                        let message = self.msg("formula.not_pasted");
                        if let Some(dialog) = self.formula.as_mut() {
                            dialog.failed = Some(message);
                        }
                    }
                }
            }
            _ => return false,
        }
        self.log.event("formula", &format!("key {}", key.unparse()));
        cx.notify();
        true
    }

    /// The dialog, over the panes. `None` while it is closed.
    pub(super) fn formula_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.formula.as_ref()?;
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let gap = self.metrics.space(2);
        let caption = TypeRole::Caption.size(&self.metrics);
        let block_now = dialog.block;
        let toggle = |view: &Self, id: &'static str, block: bool, cx: &mut Context<Self>| {
            let label = if block {
                "formula.block"
            } else {
                "formula.inline"
            };
            view.button(
                id,
                Content::Label(view.msg(label)),
                Variant::Toggle,
                Size::Md,
                ButtonState::on(block_now == block),
                act(move |this, _window, cx| {
                    if let Some(dialog) = this.formula.as_mut() {
                        dialog.block = block;
                    }
                    this.log
                        .event("formula", if block { "kind block" } else { "kind inline" });
                    let density = this.device_scale;
                    this.formula_check(density, cx);
                }),
                cx,
            )
        };
        let kinds = div()
            .flex()
            .gap(self.metrics.space(1))
            .child(toggle(self, "formula-inline", false, cx))
            .child(toggle(self, "formula-block", true, cx));
        let formula = if dialog.visual {
            dialog.view.clone().into_any_element()
        } else {
            let shown = dialog.picture.as_ref().map(|picture| {
                img(picture.image.clone())
                    .w(px(picture.width))
                    .h(px(picture.height))
                    .m_auto()
            });
            div()
                .id("formula-picture")
                .h(px(150.))
                .overflow_scroll()
                .flex()
                .border_1()
                .border_color(rgb(p.border_subtle))
                .bg(rgb(p.background))
                .children(shown)
                .into_any_element()
        };
        let (line, bad) = match (&dialog.failed, &dialog.problem) {
            (Some(failed), _) => (failed.clone(), true),
            (None, Some(Problem::Dollar)) => (self.msg("formula.dollar"), true),
            (None, Some(Problem::Latex { message, place })) => {
                let text = match place {
                    Some((line, column)) => self.msgf(
                        "formula.wrong_at",
                        &[
                            ("line", &line.to_string()),
                            ("column", &column.to_string()),
                            ("reason", message),
                        ],
                    ),
                    None => self.msgf("formula.wrong", &[("reason", message)]),
                };
                (text, true)
            }
            (None, _) if !dialog.visual => (self.msg("formula.only_latex"), false),
            _ => (self.msg("formula.help"), false),
        };
        let write = if dialog.old.is_some() {
            "formula.change"
        } else {
            "formula.insert"
        };
        let source_focus = dialog.source.read(cx).focus_handle(cx);
        let card = div()
            .id("formula-card")
            .role(Role::Dialog)
            .aria_label(self.msg("formula.title"))
            .occlude()
            // D234: the card hides the scrim from the pointer, so it logs its own presses.
            .capture_any_mouse_down(cx.listener(|this, ev, _, _| this.note_press(ev)))
            .w_full()
            .max_w(px(660. * unit))
            .max_h_full()
            .overflow_y_scroll()
            .p(self.metrics.space(4))
            .flex()
            .flex_col()
            .gap(gap)
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(p.border_strong))
            .bg(rgb(p.surface))
            .text_color(rgb(p.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(TypeRole::PanelTitle.size(&self.metrics))
                            .font_weight(TypeRole::PanelTitle.weight(&self.metrics))
                            .child(self.msg("formula.title").to_uppercase()),
                    )
                    .child(kinds),
            )
            .child(formula)
            .child(
                div()
                    .text_size(caption)
                    .text_color(rgb(p.muted))
                    .child(self.msg("formula.latex")),
            )
            .child(
                div()
                    .id("formula-latex")
                    .h(px(84. * unit))
                    .flex_none()
                    .overflow_y_scroll()
                    .px(px(8. * unit))
                    .py(px(6. * unit))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .bg(rgb(p.background))
                    .text_size(TypeRole::Body.size(&self.metrics))
                    .track_focus(&source_focus)
                    .focus(|s| s.border_color(rgb(p.focus)))
                    .child(dialog.source.clone()),
            )
            .child(
                div()
                    .min_h(px(32. * unit))
                    .text_size(caption)
                    .text_color(rgb(if bad { p.error } else { p.muted }))
                    .child(line),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(gap)
                    .child(self.button(
                        "formula-cancel",
                        Content::Label(self.msg("formula.cancel")),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(|this, window, cx| this.close_formula("cancelled", window, cx)),
                        cx,
                    ))
                    .child(self.button(
                        "formula-write",
                        Content::Label(self.msg(write)),
                        Variant::Primary,
                        Size::Md,
                        ButtonState::disabled(dialog.problem.is_some()),
                        act(|this, window, cx| this.formula_write(window, cx)),
                        cx,
                    )),
            );
        Some(
            div()
                .id("formula-scrim")
                .occlude()
                .capture_any_mouse_down(cx.listener(|this, ev, _, _| this.note_press(ev)))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .p(self.metrics.space(4))
                .bg(with_alpha(p.background, 0.6))
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }
}
