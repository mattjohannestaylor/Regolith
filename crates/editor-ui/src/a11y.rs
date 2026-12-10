//! The accessibility tree, the IME session, spell-check eligibility and font roles.

use std::ops::Range;

use regolith_markdown_editor_core::{
    Applied, Attrs, Change, DecorationKind, Editor, EditorError, EditorMode, LineStyle, MarkStyle,
    NodeId, NodeKind, Origin, Segment, Selection, Transaction,
};

use crate::contract::{
    AccessLine, AccessPosition, AccessRole, AccessTree, FontRole, ImeSession, SpellChecker,
};

/// The end of a display line's source without its line break.
fn content_end(text: &str, end: usize) -> usize {
    if text[..end].ends_with("\r\n") {
        end - 2
    } else if text[..end].ends_with('\n') {
        end - 1
    } else {
        end
    }
}

fn shown_text(text: &str, segments: &[Segment]) -> String {
    let mut out = String::new();
    for seg in segments {
        match seg {
            Segment::Text { src_range, .. } => out.push_str(&text[src_range.clone()]),
            Segment::Substitution { text, .. } => out.push_str(text),
            Segment::Concealed { .. } | Segment::InlineBox { .. } | Segment::BlockSlot { .. } => {}
        }
    }
    out
}

/// Characters of shown text between the start of the line and source offset `at`.
fn shown_chars_before(text: &str, segments: &[Segment], at: usize) -> usize {
    let mut n = 0;
    for seg in segments {
        match seg {
            Segment::Text { src_range, .. } => {
                if src_range.end <= at {
                    n += text[src_range.clone()].chars().count();
                } else if src_range.start < at {
                    n += text[src_range.start..at].chars().count();
                }
            }
            Segment::Substitution {
                src_range,
                text: glyph,
                ..
            } if src_range.end <= at => {
                n += glyph.chars().count();
            }
            _ => {}
        }
    }
    n
}

/// The tree as the text the editor hands to a screen reader (D123): the shown text of each line, and the selection as
/// where it started and where it ends, or the caret twice. `None` positions when the caret is inside a block widget.
#[cfg(feature = "window")]
pub(crate) fn engine_text(tree: &AccessTree) -> regolith_markdown_editor_engine::A11yText {
    let at = |p: AccessPosition| (p.line, p.character);
    let (anchor, focus) = match (tree.selection, tree.caret) {
        (Some((start, end)), _) => (Some(at(start)), Some(at(end))),
        (None, Some(caret)) => (Some(at(caret)), Some(at(caret))),
        (None, None) => (None, None),
    };
    regolith_markdown_editor_engine::A11yText {
        lines: tree.lines.iter().map(|line| line.text.clone()).collect(),
        anchor,
        focus,
        read_only: tree.read_only,
    }
}

pub(crate) fn tree(editor: &dyn Editor) -> AccessTree {
    let text = editor.text();
    let map = editor.display_map();
    let decorations = editor.decorations(0..text.len().max(1));
    let syntax = editor.syntax();
    // Hoisted out of the per-line loop: scanning every node for every line is
    // O(lines × nodes) on a large note.
    let code_ranges: Vec<Range<usize>> = (0..syntax.node_count())
        .filter_map(|k| {
            let n = syntax.node(NodeId(k as u32));
            (n.kind == NodeKind::CodeBlock).then(|| n.range.clone())
        })
        .collect();
    let mut lines = Vec::new();
    for i in 0..map.line_count() {
        let line = map.line(i);
        let start = line.src_range.start;
        let end = content_end(&text, line.src_range.end);
        let role = {
            let mut role = AccessRole::Paragraph;
            for d in &decorations {
                if d.range.start <= start
                    && start < d.range.end.max(d.range.start + 1)
                    && let DecorationKind::LineStyle(style) = &d.kind
                {
                    match style {
                        LineStyle::Heading(n) => role = AccessRole::Heading(*n),
                        LineStyle::Quote(_) if !matches!(role, AccessRole::Heading(_)) => {
                            role = AccessRole::Quote;
                        }
                        LineStyle::Callout(_) if !matches!(role, AccessRole::Heading(_)) => {
                            role = AccessRole::Callout;
                        }
                        _ => {}
                    }
                }
            }
            let in_code = code_ranges
                .iter()
                .any(|r| r.start <= start && start < r.end);
            if in_code { AccessRole::Code } else { role }
        };
        lines.push(AccessLine {
            role,
            text: shown_text(&text, &line.segments),
            src_range: start..end,
        });
    }
    let position = |offset: usize| -> AccessPosition {
        let p = map.src_to_display(offset, regolith_markdown_editor_core::Affinity::Downstream);
        let line = map.line(p.line);
        AccessPosition {
            line: p.line,
            character: shown_chars_before(&text, &line.segments, offset),
        }
    };
    let primary = editor.selections().first().copied();
    AccessTree {
        lines,
        caret: primary.map(|s| position(s.head)),
        selection: primary
            .filter(|s| s.anchor != s.head)
            .map(|s| (position(s.anchor), position(s.head))),
        read_only: editor.mode() == EditorMode::Reading,
    }
}

struct Ime {
    preedit: Option<String>,
}

pub(crate) fn new_ime() -> Box<dyn ImeSession> {
    Box::new(Ime { preedit: None })
}

impl ImeSession for Ime {
    fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    fn preedit(&self) -> Option<&str> {
        self.preedit.as_deref()
    }

    fn set_preedit(&mut self, editor: &mut dyn Editor, text: &str) {
        if text.is_empty() {
            self.preedit = None;
            editor.set_composition(false);
        } else {
            self.preedit = Some(text.to_string());
            editor.set_composition(true);
        }
    }

    fn commit(&mut self, editor: &mut dyn Editor, text: &str) -> Result<Applied, EditorError> {
        self.preedit = None;
        editor.set_composition(false);
        let selections = editor.selections().to_vec();
        let primary: Selection = selections
            .first()
            .copied()
            .unwrap_or_else(|| Selection::caret(0));
        let range: Range<usize> = primary.range();
        let caret = range.start + text.len();
        editor.apply(Transaction {
            changes: vec![Change {
                range,
                insert: text.to_string(),
            }],
            selection_before: selections,
            selection_after: vec![Selection::caret(caret)],
            origin: Origin::Typing,
        })
    }

    fn cancel(&mut self, editor: &mut dyn Editor) {
        self.preedit = None;
        editor.set_composition(false);
    }
}

/// Byte ranges of the source that a spell checker may look at.
pub(crate) fn spell_issues(editor: &dyn Editor, checker: &dyn SpellChecker) -> Vec<Range<usize>> {
    let text = editor.text();
    let syntax = editor.syntax();
    let mut excluded: Vec<Range<usize>> = Vec::new();
    for i in 0..syntax.node_count() {
        let n = syntax.node(NodeId(i as u32));
        let r = n.range.clone();
        match n.kind {
            NodeKind::Frontmatter
            | NodeKind::CodeBlock
            | NodeKind::InlineCode
            | NodeKind::InlineMath
            | NodeKind::MathBlock
            | NodeKind::Embed
            | NodeKind::Autolink
            | NodeKind::FootnoteReference => excluded.push(r),
            NodeKind::Link => {
                excluded.push(r.start..n.content_range.start);
                excluded.push(n.content_range.end..r.end);
            }
            NodeKind::Wikilink => match &n.attrs {
                Attrs::Wikilink(w) => match &w.alias {
                    Some(a) => {
                        excluded.push(r.start..a.start);
                        excluded.push(a.end..r.end);
                    }
                    None => excluded.push(r),
                },
                _ => excluded.push(r),
            },
            _ => {}
        }
    }
    excluded.retain(|r| r.start < r.end);
    excluded.sort_by_key(|r| (r.start, r.end));
    let mut issues = Vec::new();
    let mut at = 0;
    let check = |from: usize, to: usize, issues: &mut Vec<Range<usize>>| {
        if from < to && text.is_char_boundary(from) && text.is_char_boundary(to) {
            for m in checker.misspellings(&text[from..to]) {
                issues.push(from + m.start..from + m.end);
            }
        }
    };
    for r in excluded {
        if r.start > at {
            check(at, r.start, &mut issues);
        }
        at = at.max(r.end);
    }
    check(at, text.len(), &mut issues);
    issues
}

pub(crate) fn font_role(style: &MarkStyle) -> FontRole {
    if style.code {
        FontRole::Code
    } else {
        FontRole::Prose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_the_only_style_that_changes_the_family() {
        assert_eq!(
            font_role(&MarkStyle {
                code: true,
                ..MarkStyle::default()
            }),
            FontRole::Code
        );
        assert_eq!(
            font_role(&MarkStyle {
                bold: true,
                ..MarkStyle::default()
            }),
            FontRole::Prose
        );
    }

    #[test]
    fn a_line_break_is_not_part_of_a_lines_content() {
        assert_eq!(content_end("ab\r\ncd", 4), 2);
        assert_eq!(content_end("ab\ncd", 3), 2);
        assert_eq!(content_end("ab", 2), 2);
    }
}
