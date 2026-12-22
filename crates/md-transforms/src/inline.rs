//! Inline commands: format toggles, clearing formatting, links, math, images.

use std::ops::Range;

use regolith_markdown_text_buffer::Selection;

use crate::contract::InlineFormat;
use crate::edit::{Edit, Outcome};

fn marker_of(format: InlineFormat) -> &'static str {
    match format {
        InlineFormat::Bold => "**",
        InlineFormat::Italic => "*",
        InlineFormat::Strikethrough => "~~",
        InlineFormat::Highlight => "==",
        InlineFormat::InlineCode => "`",
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around a caret (the whole selection when there is one), as a byte range.
pub(crate) fn word_or_selection(text: &str, sel: Selection) -> Range<usize> {
    let r = sel.range();
    if !r.is_empty() {
        return r;
    }
    let at = r.start.min(text.len());
    let mut start = at;
    for (i, c) in text[..at].char_indices().rev() {
        if is_word_char(c) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = at;
    for (i, c) in text[at..].char_indices() {
        if is_word_char(c) {
            end = at + i + c.len_utf8();
        } else {
            break;
        }
    }
    start..end
}

fn run_before(text: &str, at: usize, c: char) -> usize {
    text[..at].chars().rev().take_while(|&x| x == c).count()
}

fn run_after(text: &str, at: usize, c: char) -> usize {
    text[at..].chars().take_while(|&x| x == c).count()
}

fn keep_direction(sel: Selection, start: usize, end: usize) -> Selection {
    if sel.anchor <= sel.head {
        Selection {
            anchor: start,
            head: end,
        }
    } else {
        Selection {
            anchor: end,
            head: start,
        }
    }
}

/// Toggle an inline format (REQ-CMD-3, REQ-CMD-4).
pub(crate) fn toggle_format(text: &str, sel: Selection, format: InlineFormat) -> Outcome {
    let marker = marker_of(format);
    let m = marker.len();
    let r = word_or_selection(text, sel);
    let (start, end) = (r.start, r.end);

    // Star runs carry both bold and italic: one star is italic, two bold, three both.
    if marker.starts_with('*') {
        let outside = run_before(text, start, '*')
            .min(run_after(text, end, '*'))
            .min(3);
        let inside = if outside == 0 {
            let sel_text = &text[start..end];
            let lead = sel_text.chars().take_while(|&c| c == '*').count();
            let trail = sel_text.chars().rev().take_while(|&c| c == '*').count();
            if lead + trail <= sel_text.chars().count() {
                lead.min(trail).min(3)
            } else {
                0
            }
        } else {
            0
        };
        let n = if outside > 0 { outside } else { inside };
        let active = if m == 2 { n >= 2 } else { n == 1 || n == 3 };
        if !active {
            return wrap(sel, start, end, marker);
        }
        if outside > 0 {
            return Outcome {
                edits: vec![Edit::delete(start - m..start), Edit::delete(end..end + m)],
                selection: keep_direction(
                    sel,
                    sel.range().start.saturating_sub(m),
                    sel.range().end.saturating_sub(m),
                ),
            };
        }
        return Outcome {
            edits: vec![Edit::delete(start..start + m), Edit::delete(end - m..end)],
            selection: keep_direction(
                sel,
                sel.range().start,
                sel.range().end.saturating_sub(2 * m),
            ),
        };
    }

    // The marker right outside the text.
    if text[..start].ends_with(marker) && text[end..].starts_with(marker) {
        return Outcome {
            edits: vec![Edit::delete(start - m..start), Edit::delete(end..end + m)],
            selection: keep_direction(
                sel,
                sel.range().start.saturating_sub(m),
                sel.range().end.saturating_sub(m),
            ),
        };
    }
    // The marker inside the selection's ends.
    let inner = &text[start..end];
    if !sel.is_collapsed()
        && inner.len() >= 2 * m
        && inner.starts_with(marker)
        && inner.ends_with(marker)
    {
        return Outcome {
            edits: vec![Edit::delete(start..start + m), Edit::delete(end - m..end)],
            selection: keep_direction(sel, sel.range().start, sel.range().end - 2 * m),
        };
    }
    wrap(sel, start, end, marker)
}

fn wrap(sel: Selection, start: usize, end: usize, marker: &str) -> Outcome {
    let m = marker.len();
    let range = sel.range();
    Outcome {
        edits: vec![Edit::insert(start, marker), Edit::insert(end, marker)],
        selection: keep_direction(sel, range.start + m, range.end + m),
    }
}

/// Remove inline markers inside the selection (or around the caret's chunk).
pub(crate) fn clear_formatting(text: &str, sel: Selection) -> Outcome {
    let r = if sel.is_collapsed() {
        let at = sel.head.min(text.len());
        let start = text[..at]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let end = text[at..]
            .char_indices()
            .find(|(_, c)| c.is_whitespace())
            .map_or(text.len(), |(i, _)| at + i);
        start..end
    } else {
        sel.range()
    };
    let bytes = text.as_bytes();
    let mut edits = Vec::new();
    let mut i = r.start;
    while i < r.end {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        let run = |c: u8| bytes[i..r.end].iter().take_while(|&&x| x == c).count();
        // A marker touches the text it formats. One with space on both sides is a bullet, a rule or an
        // operator (`2 * 3`, `a == b`), and three at the start of a line open a code block (E12).
        if matches!(b, b'*' | b'~' | b'=' | b'`' | b'_') {
            let n = run(b);
            let open = |c: Option<char>| c.is_none_or(char::is_whitespace);
            let alone = open(text[..i].chars().next_back()) && open(text[i + n..].chars().next());
            let line = text[..i].rfind('\n').map_or(0, |at| at + 1);
            let fence = n >= 3 && matches!(b, b'`' | b'~') && text[line..i].trim().is_empty();
            if alone || fence {
                i += n;
                continue;
            }
        }
        match b {
            b'*' | b'~' | b'=' | b'`' => {
                let n = run(b);
                let keep = matches!(b, b'~' | b'=') && n < 2;
                if keep {
                    i += n;
                } else {
                    edits.push(Edit::delete(i..i + n));
                    i += n;
                }
            }
            b'_' => {
                let n = run(b);
                let before = text[..i].chars().next_back();
                let after = text[i + n..].chars().next();
                let boundary = before.is_none_or(|c| !c.is_alphanumeric())
                    || after.is_none_or(|c| !c.is_alphanumeric());
                if boundary {
                    edits.push(Edit::delete(i..i + n));
                }
                i += n;
            }
            _ => i += 1,
        }
    }
    let selection = crate::edit::map_selection(&edits, sel);
    Outcome { edits, selection }
}

/// `[text]()` with the caret in the empty destination.
pub(crate) fn link(text: &str, sel: Selection, image: bool) -> Outcome {
    let r = word_or_selection(text, sel);
    let prefix = if image { "![" } else { "[" };
    let label = &text[r.clone()];
    let new = format!("{prefix}{label}]()");
    let caret = r.start + new.len() - 1;
    Outcome {
        edits: vec![Edit::replace(r, &new)],
        selection: Selection::caret(caret),
    }
}

/// `[[text]]` with the text selected.
pub(crate) fn wikilink(text: &str, sel: Selection) -> Outcome {
    let r = word_or_selection(text, sel);
    let label = text[r.clone()].to_string();
    let new = format!("[[{label}]]");
    let start = r.start + 2;
    let end = start + label.len();
    Outcome {
        edits: vec![Edit::replace(r, &new)],
        selection: if label.is_empty() {
            Selection::caret(start)
        } else {
            keep_direction(sel, start, end)
        },
    }
}

/// Inline `$x$` or a `$$` block.
pub(crate) fn math(text: &str, sel: Selection, block: bool, nl: &str) -> Outcome {
    let r = word_or_selection(text, sel);
    let inner = &text[r.clone()];
    if block {
        if inner.starts_with("$$") && inner.ends_with("$$") && inner.len() >= 4 {
            let body = inner[2..inner.len() - 2].trim_matches(['\r', '\n']);
            return Outcome {
                edits: vec![Edit::replace(r.clone(), body)],
                selection: Selection {
                    anchor: r.start,
                    head: r.start + body.len(),
                },
            };
        }
        let new = format!("$${nl}{inner}{nl}$$");
        let len = new.len();
        return Outcome {
            edits: vec![Edit::replace(r.clone(), &new)],
            selection: Selection {
                anchor: r.start + 2 + nl.len(),
                head: r.start + 2 + nl.len() + inner.len(),
            }
            .clamp_to(r.start + len),
        };
    }
    if text[..r.start].ends_with('$') && text[r.end..].starts_with('$') {
        return Outcome {
            edits: vec![
                Edit::delete(r.start - 1..r.start),
                Edit::delete(r.end..r.end + 1),
            ],
            selection: keep_direction(sel, sel.range().start - 1, sel.range().end - 1),
        };
    }
    Outcome {
        edits: vec![Edit::insert(r.start, "$"), Edit::insert(r.end, "$")],
        selection: keep_direction(sel, sel.range().start + 1, sel.range().end + 1),
    }
}

trait ClampTo {
    fn clamp_to(self, max: usize) -> Self;
}

impl ClampTo for Selection {
    fn clamp_to(self, max: usize) -> Selection {
        Selection {
            anchor: self.anchor.min(max),
            head: self.head.min(max),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::apply_edits;

    fn run(text: &str, a: usize, h: usize, f: InlineFormat) -> (String, Selection) {
        let o = toggle_format(text, Selection { anchor: a, head: h }, f);
        (apply_edits(text, &o.edits), o.selection)
    }

    #[test]
    fn bold_wraps_and_unwraps() {
        let (t, s) = run("hello world", 0, 5, InlineFormat::Bold);
        assert_eq!(
            (t.as_str(), s),
            ("**hello** world", Selection { anchor: 2, head: 7 })
        );
        let (t, s) = run(&t, 2, 7, InlineFormat::Bold);
        assert_eq!(
            (t.as_str(), s),
            ("hello world", Selection { anchor: 0, head: 5 })
        );
    }

    #[test]
    fn bold_over_italic_makes_three_stars() {
        let (t, s) = run("*hello*", 1, 6, InlineFormat::Bold);
        assert_eq!(
            (t.as_str(), s),
            ("***hello***", Selection { anchor: 3, head: 8 })
        );
        let (t, s) = run(&t, 3, 8, InlineFormat::Bold);
        assert_eq!(
            (t.as_str(), s),
            ("*hello*", Selection { anchor: 1, head: 6 })
        );
    }

    #[test]
    fn an_empty_line_gets_an_empty_pair() {
        let (t, s) = run("", 0, 0, InlineFormat::Bold);
        assert_eq!((t.as_str(), s), ("****", Selection::caret(2)));
        let (t, s) = run(&t, 2, 2, InlineFormat::Bold);
        assert_eq!((t.as_str(), s), ("", Selection::caret(0)));
    }

    #[test]
    fn clearing_removes_markers() {
        let o = clear_formatting("**a** *b*", Selection { anchor: 0, head: 9 });
        assert_eq!(apply_edits("**a** *b*", &o.edits), "a b");
    }
}
