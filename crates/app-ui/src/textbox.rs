//! A reusable one-line text box (D121, owner decision 2026-11-16). It serves the PDF search bar and the graph filters
//! now, and the search panel, the quick switcher and the command palette when they are drawn.
//!
//! It is the window's own editor (`EditorState`) with its line breaks taken away, not a second text input: typing,
//! selecting, copying, pasting, undo and input methods (Japanese, Chinese, Korean, dead keys) behave exactly as in a
//! note, because they are the same code. What the box adds is four keys the editor would use for something else:
//!
//! - Enter is [`TextBoxEvent::Submit`] and not a new line;
//! - Escape is [`TextBoxEvent::Cancel`];
//! - Up and Down are [`TextBoxEvent::Previous`] and [`TextBoxEvent::Next`], so a list under the box can be walked.
//!
//! The box fills whatever space its parent gives it and takes its text color from the parent, so the caller draws the
//! border and the background.

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};
use regolith_markdown_editor_engine::{Dismiss, Down, EditorEvent, EditorState, Newline, Up};

use crate::oneline::one_line;

/// What a text box tells the view that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextBoxEvent {
    /// The person changed the text by typing, deleting, pasting or an input method.
    Changed,
    /// Enter.
    Submit,
    /// Escape.
    Cancel,
    /// Up.
    Previous,
    /// Down.
    Next,
}

/// A one-line text box. Create it with `cx.new(|cx| TextBox::new("Find", window, cx))`.
pub struct TextBox {
    editor: Entity<EditorState>,
    /// Enter makes a line and Up and Down move between lines, as in a note. Escape is still
    /// [`TextBoxEvent::Cancel`].
    many_lines: bool,
}

impl EventEmitter<TextBoxEvent> for TextBox {}

impl TextBox {
    /// A box showing `placeholder` while it is empty.
    pub fn new(
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = placeholder.into();
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx).with_placeholder(placeholder);
            // A plain field: a screen reader reads its own text, as it is stored (D123).
            editor.set_a11y_plain();
            // Nothing drains this editor's edit queue (the box's text is read directly), so do not
            // queue: the queue would grow for the box's life. Built-in undo is unaffected (D6).
            editor.set_queue_edits(false);
            editor
        });
        cx.subscribe(
            &editor,
            |_this: &mut TextBox, _source, event: &EditorEvent, cx| {
                if matches!(event, EditorEvent::Changed) {
                    cx.emit(TextBoxEvent::Changed);
                }
            },
        )
        .detach();
        TextBox {
            editor,
            many_lines: false,
        }
    }

    /// A box that keeps its line breaks, for a source text such as a diagram's. The caller gives it a
    /// height and scrolls it.
    pub fn many_lines(
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        TextBox {
            many_lines: true,
            ..TextBox::new(placeholder, window, cx)
        }
    }

    /// The text in the box; on one line unless the box has many.
    pub fn text(&self, cx: &App) -> String {
        if self.many_lines {
            return self.editor.read(cx).text().to_string();
        }
        one_line(self.editor.read(cx).text())
    }

    /// Replaces the text. This does not send [`TextBoxEvent::Changed`].
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = if self.many_lines {
            text.to_string()
        } else {
            one_line(text)
        };
        self.editor
            .update(cx, |editor, cx| editor.set_text(text, cx));
    }

    /// Selects a part of the text, so that typing replaces it.
    pub fn select(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_selection(range.start, range.end, cx);
        });
    }

    /// Puts the cursor in the box.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Whether the cursor is in the box. A caller that rewrites the text every frame uses this so it
    /// does not overwrite what is being typed (the PDF page-number box, SURF-6).
    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.read(cx).focus_handle(cx).is_focused(window)
    }

    /// The inner editor's focus handle, for a bordered wrapper's `track_focus` + `focus`
    /// ring (D351): GPUI repaints on focus change, so the ring needs no notify plumbing
    /// (the `is_focused` poll would go stale on blur — the parent is not notified).
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }
}

impl Render for TextBox {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The listeners are on the capture phase, so they run before the editor inside sees the key (GPUI runs the
        // capture listeners from the window down to the focused element, then the bubble listeners back up).
        let frame = if self.many_lines {
            div().w_full()
        } else {
            div().size_full().overflow_hidden()
        };
        frame
            .capture_action(cx.listener(|this, _: &Newline, _window, cx| {
                if this.many_lines {
                    return;
                }
                cx.emit(TextBoxEvent::Submit);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|_this, _: &Dismiss, _window, cx| {
                cx.emit(TextBoxEvent::Cancel);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Up, _window, cx| {
                if this.many_lines {
                    return;
                }
                cx.emit(TextBoxEvent::Previous);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Down, _window, cx| {
                if this.many_lines {
                    return;
                }
                cx.emit(TextBoxEvent::Next);
                cx.stop_propagation();
            }))
            .child(self.editor.clone())
    }
}
