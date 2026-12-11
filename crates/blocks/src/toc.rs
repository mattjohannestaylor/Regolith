//! The `[TOC]` widget (6.18.9, REQ-TOC-1): the outline of a note as the rows the window draws.
//!
//! The entries come from the scanner (`md-syntax`, `HeadingRef`); this module only names their
//! shape and sizes the widget. Written, not compiled (D54). The text is the scanner's rendered
//! display string (`HeadingRef::plain`, Md 2), not the heading's raw identity text.

/// One heading of the note: its level (1 to 6), its text and the byte offset of its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TocEntry {
    /// The heading level, 1 to 6.
    pub level: u8,
    /// The heading's rendered display text (inline markup dropped).
    pub text: String,
    /// Byte offset of the heading in the note.
    pub offset: usize,
}

/// The height a `[TOC]` card reserves for `entries` headings, in layout units (clamped).
pub fn toc_height(entries: usize) -> f32 {
    (28.0 + 22.0 * entries as f32).clamp(60.0, 400.0)
}

/// The text that identifies an outline: a card is redrawn when this changes.
pub fn toc_key(entries: &[TocEntry]) -> String {
    entries
        .iter()
        .map(|e| format!("{}\t{}\t{}\n", e.level, e.offset, e.text))
        .collect()
}

/// The indent of an entry in its outline: one step per level below the shallowest heading.
pub fn toc_depth(entries: &[TocEntry], index: usize) -> usize {
    let min = entries.iter().map(|e| e.level).min().unwrap_or(1);
    entries
        .get(index)
        .map_or(0, |e| usize::from(e.level.saturating_sub(min)))
}
