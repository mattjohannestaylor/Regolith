//! The `editor-ui` interface contract (task G0-5; REQ-ED-4, REQ-ED-7, REQ-ED-8, REQ-ED-10). A
//! compiling sketch; prose and rationale are in `docs/code_documentation/interfaces/editor-ui.md`.
//!
//! `editor-ui` sits on top of `editor-core` and is the layer a toolkit paints from (section 4.2: it
//! depends on `editor-core` and nothing else in the workspace). Gate 0 fixes the part of it that is
//! not drawing, so it can be tested without a window: the accessibility tree the screen reader sees
//! (REQ-ED-8), the IME composition session (REQ-ED-7), which text is eligible for spell-checking
//! (REQ-ED-10), and which font role a piece of text uses (REQ-ED-4). Painting, scrolling, the
//! widgets, real IME and AccessKit plumbing, and the performance budgets (REQ-ED-9) need the
//! toolkit chosen by the Gate 1 smoke test (D1) and stay pending.

use std::ops::Range;

use regolith_markdown_editor_core::{Applied, Editor, EditorError, MarkStyle};

// ---- accessibility (REQ-ED-8) ---------------------------------------------------------------------

/// What a line is, for a screen reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessRole {
    /// Ordinary text.
    Paragraph,
    /// A heading of level 1 to 6.
    Heading(u8),
    /// A block quote.
    Quote,
    /// A callout.
    Callout,
    /// Code, in a block or inline-only.
    Code,
}

/// One line as the screen reader reads it: the text that is shown, not the markers that are hidden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessLine {
    /// What it is.
    pub role: AccessRole,
    /// The shown text. Concealed markers are left out, substitutions are used, and an inline widget
    /// is one U+FFFC (object replacement) character `[A]`.
    pub text: String,
    /// The source bytes the line covers.
    pub src_range: Range<usize>,
}

/// A position in the tree: a line and a count of Unicode scalar values into its shown text `[A]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessPosition {
    /// Line index.
    pub line: usize,
    /// Characters from the start of the shown text.
    pub character: usize,
}

/// The text, caret and selection a screen reader can read (REQ-ED-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessTree {
    /// Every display line, in order.
    pub lines: Vec<AccessLine>,
    /// The caret: the head of the primary selection. `None` if it is inside a block widget.
    pub caret: Option<AccessPosition>,
    /// The primary selection as (start, end), `None` when it is empty.
    pub selection: Option<(AccessPosition, AccessPosition)>,
    /// Reading mode: the text cannot be edited.
    pub read_only: bool,
}

/// Build the accessibility tree from an editor's display map, decorations and selections. Pure in
/// the sense that it changes nothing.
pub fn access_tree(editor: &dyn Editor) -> AccessTree {
    crate::a11y::tree(editor)
}

/// What the editor hands to a screen reader (D123, REQ-ED-8): the access tree as plain lines and positions, which is
/// what the engine's connection point takes. Built from the editor's display map when asked, never kept.
#[cfg(feature = "window")]
pub fn access_text(editor: &dyn Editor) -> regolith_markdown_editor_engine::A11yText {
    crate::a11y::engine_text(&crate::a11y::tree(editor))
}

/// The same from a tree that is already built.
#[cfg(feature = "window")]
pub fn access_text_of(tree: &AccessTree) -> regolith_markdown_editor_engine::A11yText {
    crate::a11y::engine_text(tree)
}

// ---- IME (REQ-ED-7) ------------------------------------------------------------------------------------

/// One IME composition session for an editor. The text being composed (the preedit) is kept here
/// and drawn by the toolkit at the caret; it is **not** in the buffer, so it is not saved, not
/// counted as an edit, and not in the undo history. Committing makes one ordinary edit.
///
/// This is the model for a host whose toolkit keeps the preedit outside the text buffer. GPUI's
/// does not: it delivers marked text through `EntityInputHandler::replace_and_mark_text_in_range`,
/// and the live engine keeps that preedit inside its own buffer. The engine still meets the rules
/// above at the host seam: a preedit is never queued in `take_edits`, so the document stays clean,
/// autosave writes the text from before the composition and undo never sees it; the commit is the
/// single edit that replaces the marked range. Reveal is frozen through the engine's
/// `set_composition`. Both models satisfy REQ-ED-7; they differ only in where the preedit lives.
pub trait ImeSession {
    /// Whether a non-empty preedit is showing. While it is, the editor's reveal state is frozen
    /// (`Editor::set_composition(true)`, R4); when it ends, it is released.
    fn is_composing(&self) -> bool;

    /// The preedit text, if composing.
    fn preedit(&self) -> Option<&str>;

    /// The IME updated its preedit. An empty string ends the composition without committing. The
    /// buffer, its version and its dirty state are not touched.
    fn set_preedit(&mut self, editor: &mut dyn Editor, text: &str);

    /// The IME committed `text`: it replaces the primary selection (or is inserted at the caret) as one
    /// undo step (`Origin::Command` `[A]`), the caret goes after it, and the composition ends. A commit
    /// with no preedit is an ordinary insertion.
    fn commit(&mut self, editor: &mut dyn Editor, text: &str) -> Result<Applied, EditorError>;

    /// The composition was abandoned: the preedit is dropped; the text, version and undo history are
    /// exactly as before.
    fn cancel(&mut self, editor: &mut dyn Editor);
}

/// Start a session.
pub fn new_ime_session() -> Box<dyn ImeSession> {
    crate::a11y::new_ime()
}

// ---- spell-check (REQ-ED-10) ------------------------------------------------------------------------

/// The operating system's spelling service, behind a trait. The real one wraps Hunspell-compatible
/// system dictionaries or the platform API (Gate 1).
pub trait SpellChecker: Send + Sync {
    /// The misspelled words in `text` as byte ranges into `text`.
    fn misspellings(&self, text: &str) -> Vec<Range<usize>>;
}

/// The misspellings in the whole document as byte ranges into its source, in order. Only prose is
/// sent to the checker: code spans, code blocks, URLs and link destinations, frontmatter, math,
/// HTML and wikilink targets are skipped, while the text of a link and of a wikilink alias is
/// checked `[A]`. The checker sees each piece of prose separately, so a word is never cut by markup.
pub fn spell_issues(editor: &dyn Editor, checker: &dyn SpellChecker) -> Vec<Range<usize>> {
    crate::a11y::spell_issues(editor, checker)
}

// ---- fonts (REQ-ED-4) ---------------------------------------------------------------------------------

/// Which of the three independent fonts (REQ-SET-3) draws a piece of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRole {
    /// Proportional prose.
    Prose,
    /// Monospace, for code.
    Code,
    /// The interface font.
    Ui,
}

/// The font role of text with this style in the editor: `Code` if the style is code, `Prose`
/// otherwise. Interface chrome is `Ui`, and is chosen by the caller, never by this function. Pure.
pub fn editor_font_role(style: &MarkStyle) -> FontRole {
    crate::a11y::font_role(style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_positions_are_plain_values() {
        let p = AccessPosition {
            line: 2,
            character: 5,
        };
        assert_eq!(
            p,
            AccessPosition {
                line: 2,
                character: 5
            }
        );
        assert_ne!(
            p,
            AccessPosition {
                line: 2,
                character: 6
            }
        );
    }

    #[test]
    fn font_roles_are_three_distinct_values() {
        assert_ne!(FontRole::Prose, FontRole::Code);
        assert_ne!(FontRole::Code, FontRole::Ui);
    }
}

// ---- the palette the editor view is styled from (REQ-ED-4, REQ-SET-2) -----------------------------------

/// The colors the editor view needs, as `0xRRGGBB`. `editor-ui` depends on `editor-core` only, so the
/// shell fills this from its theme tokens instead of this crate reading a theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorPalette {
    /// Page background.
    pub background: u32,
    /// A raised surface (menus, code).
    pub surface: u32,
    /// Body text.
    pub text: u32,
    /// Secondary text and syntax markers.
    pub muted: u32,
    /// Accent.
    pub accent: u32,
    /// Lines and borders.
    pub border: u32,
    /// Links.
    pub link: u32,
    /// Errors and destructive actions.
    pub error: u32,
    /// Callout colour groups (D259, ED-4).
    pub success: u32,
    pub warning: u32,
    pub info: u32,
}
