//! What Tab, Enter and the emphasis toggles do to the text, as plain functions over the source
//! (D360). Each returns the edit and the selection after it, so the rules are tested without a
//! window. The one rule behind all of them: a key that formats or indents never removes the
//! user's words.

use crate::markdown_syntax::{blockquote_prefix, list_prefix, task_prefix};
use std::ops::Range;

/// One replacement and the selection that follows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyEdit {
    pub(crate) range: Range<usize>,
    pub(crate) text: String,
    pub(crate) selection: Range<usize>,
}

/// The lines a selection touches, as one byte range without the last newline. A selection that ends
/// at the very start of a line does not reach into that line.
fn selected_lines(content: &str, sel: &Range<usize>) -> Range<usize> {
    let start = content[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    let last = if sel.end > sel.start && content[..sel.end].ends_with('\n') {
        sel.end - 1
    } else {
        sel.end
    };
    let end = content[last..]
        .find('\n')
        .map_or(content.len(), |i| last + i);
    start..end.max(start)
}

/// Rewrite each selected line, carrying the selection with the text it covers. `rewrite` returns
/// how many leading bytes to drop and what to put in their place.
fn rewrite_lines(
    content: &str,
    sel: &Range<usize>,
    rewrite: impl Fn(&str) -> (usize, String),
) -> Option<KeyEdit> {
    let range = selected_lines(content, sel);
    let mut text = String::with_capacity(range.len() + 16);
    let (mut start, mut end) = (sel.start, sel.end);
    let mut at = range.start;
    for (i, line) in content[range.clone()].split('\n').enumerate() {
        if i > 0 {
            text.push('\n');
        }
        let new_line = range.start + text.len();
        let (dropped, added) = rewrite(line);
        // An endpoint inside the dropped prefix lands after the new one; one at the line's own start
        // stays there, so whole-line selections keep covering whole lines.
        let map = |offset: usize| {
            let column = offset - at;
            if column == 0 {
                new_line
            } else {
                new_line + added.len() + column.saturating_sub(dropped)
            }
        };
        if (at..=at + line.len()).contains(&sel.start) {
            start = map(sel.start);
        }
        if (at..=at + line.len()).contains(&sel.end) {
            end = map(sel.end);
        } else if sel.end > at + line.len() {
            // A selection ending at the start of the next, untouched line keeps its newline.
            end = new_line + added.len() + line.len() - dropped + 1;
        }
        text.push_str(&added);
        text.push_str(&line[dropped..]);
        at += line.len() + 1;
    }
    (text != content[range.clone()]).then_some(KeyEdit {
        range,
        text,
        selection: start..end,
    })
}

/// Tab over a selection: every selected line that has text moves one level in.
pub(crate) fn indent_lines(content: &str, sel: &Range<usize>, spaces: usize) -> Option<KeyEdit> {
    let pad = " ".repeat(spaces);
    rewrite_lines(content, sel, |line| {
        if line.trim().is_empty() {
            return (0, String::new());
        }
        // Spaces before a quote's marker would make it code. A list in the quote moves in after the marker; any
        // other line goes one quote deeper.
        match blockquote_prefix(line) {
            Some(quote) if list_prefix(&line[quote..]).is_some() => {
                (quote, format!("{}{pad}", &line[..quote]))
            }
            Some(_) => (0, "> ".to_string()),
            None => (0, pad.clone()),
        }
    })
}

/// Shift+Tab: every selected line loses one leading tab or up to `spaces` leading spaces.
pub(crate) fn outdent_lines(content: &str, sel: &Range<usize>, spaces: usize) -> Option<KeyEdit> {
    rewrite_lines(content, sel, |line| {
        if let Some(quote) = blockquote_prefix(line) {
            let body = &line[quote..];
            let spaces = body.bytes().take(spaces).take_while(|b| *b == b' ').count();
            if spaces > 0 && list_prefix(body).is_some() {
                return (quote + spaces, line[..quote].to_string());
            }
            if line[..quote].matches('>').count() > 1 {
                return (1 + usize::from(line[1..].starts_with(' ')), String::new());
            }
        }
        let dropped = if line.starts_with('\t') {
            1
        } else {
            line.bytes().take(spaces).take_while(|b| *b == b' ').count()
        };
        (dropped, String::new())
    })
}

/// Where a list item's text starts, and the marker of the item after it: same indent and bullet, the
/// next number with the same `.` or `)`, an open box after a task.
pub(crate) fn next_item(line: &str) -> Option<(usize, String)> {
    let (marker_len, indent, ordered, number) = list_prefix(line)?;
    let task = task_prefix(line);
    let mut marker = if ordered {
        let end = line[indent..]
            .chars()
            .find(|c| !c.is_ascii_digit())
            .unwrap_or('.');
        format!("{}{}{end} ", &line[..indent], number.saturating_add(1))
    } else {
        line[..marker_len].to_string()
    };
    if task.is_some() {
        marker.push_str("[ ] ");
    }
    Some((task.map_or(marker_len, |(len, ..)| len), marker))
}

/// Enter in a quote or a callout: the next line is in the quote too, and in its list when there is one.
/// On an empty quote line the marker goes, which ends the quote.
pub(crate) fn quote_newline(content: &str, caret: usize) -> Option<KeyEdit> {
    let line = selected_lines(content, &(caret..caret));
    let text = &content[line.clone()];
    let quote_len = blockquote_prefix(text)?;
    let column = caret - line.start;
    let edit = |range: Range<usize>, text: String| {
        let after = range.start + text.len();
        Some(KeyEdit {
            range,
            text,
            selection: after..after,
        })
    };
    // Inside the marker the whole line moves down, so the marker stays in one piece.
    if column < quote_len {
        return Some(KeyEdit {
            range: line.start..line.start,
            text: "\n".to_string(),
            selection: caret + 1..caret + 1,
        });
    }
    let body = &text[quote_len..];
    if body.trim().is_empty() {
        return edit(line, String::new());
    }
    let mut quote = text[..quote_len].to_string();
    if !quote.ends_with(' ') {
        quote.push(' ');
    }
    match next_item(body) {
        Some((start, _)) if body[start..].trim().is_empty() => edit(line, quote),
        Some((start, marker)) if column >= quote_len + start => {
            edit(caret..caret, format!("\n{quote}{marker}"))
        }
        _ => edit(caret..caret, format!("\n{quote}")),
    }
}

/// A web address pasted over selected words makes them a link to it. `None` when it is an ordinary paste: no
/// single address on the clipboard, a selection that is an address itself or holds brackets or a line break,
/// or one that is already the address of a link.
pub(crate) fn link_paste(content: &str, sel: &Range<usize>, pasted: &str) -> Option<KeyEdit> {
    let url = pasted.trim();
    let is_url = |s: &str| {
        ["https://", "http://", "mailto:"]
            .iter()
            .any(|scheme| s.len() > scheme.len() && s.starts_with(scheme))
            && !s.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
    };
    let target = trimmed(content, sel)?;
    let words = &content[target.clone()];
    if !is_url(url)
        || is_url(words)
        || words.contains(['\n', '[', ']'])
        || content[..target.start].ends_with("](")
    {
        return None;
    }
    // A bracket in the address would end the link early.
    let url = url.replace('(', "%28").replace(')', "%29");
    let text = format!("[{words}]({url})");
    let end = target.start + text.len();
    Some(KeyEdit {
        range: target,
        text,
        selection: end..end,
    })
}

/// The length of the run of `marker` ending at `at` and of the run starting there.
fn runs_around(text: &str, at: Range<usize>, marker: u8) -> (usize, usize) {
    let before = text.as_bytes()[..at.start]
        .iter()
        .rev()
        .take_while(|b| **b == marker)
        .count();
    let after = text.as_bytes()[at.end..]
        .iter()
        .take_while(|b| **b == marker)
        .count();
    (before, after)
}

/// Whether a run of `len` markers carries the `width`-wide style: `***` is bold and italic, so `**`
/// is not italic and `*` is not bold.
fn carries(len: usize, width: usize) -> bool {
    if width == 1 {
        len % 2 == 1
    } else {
        len >= width
    }
}

/// The marker runs of `text` that carry the style, in order. A backslash hides the next byte.
fn carrying_runs(text: &str, marker: u8, width: usize) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == marker {
            let start = i;
            while i < bytes.len() && bytes[i] == marker {
                i += 1;
            }
            let touches_text = |b: Option<&u8>| b.is_some_and(|b| !b.is_ascii_whitespace());
            // ` * ` between spaces is an operator or a bullet, never emphasis.
            let flanks = touches_text(start.checked_sub(1).and_then(|p| bytes.get(p)))
                || touches_text(bytes.get(i));
            if carries(i - start, width) && flanks {
                runs.push(start..i);
            }
        } else {
            i += 1;
        }
    }
    runs
}

/// Drop `width` markers from each of `runs`.
fn without_runs(text: &str, runs: &[Range<usize>], width: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for run in runs {
        out.push_str(&text[at..run.start]);
        at = run.start + width;
    }
    out.push_str(&text[at..]);
    out
}

/// Toggle a symmetric marker (`**`, `*`, `~~`, `==`, `` ` ``) over the selection.
///
/// - The whole selection is one styled span, or sits just inside one: the markers go.
/// - Part of it is styled: the inner markers go and one pair wraps it all.
/// - Otherwise it is wrapped. Spaces at the edges stay outside, because `**word **` is not bold.
///
/// With nothing selected the word under the caret is used; with no word there, an empty pair is
/// written around the caret, and an empty pair already around it is taken away.
pub(crate) fn toggle_marker(content: &str, sel: &Range<usize>, marker: &str) -> Option<KeyEdit> {
    let width = marker.len();
    let byte = marker.as_bytes()[0];
    let target = if sel.is_empty() {
        word_at(content, sel.start)
    } else {
        trimmed(content, sel)
    };
    let Some(target) = target else {
        if !sel.is_empty() {
            return None;
        }
        let (before, after) = runs_around(content, sel.start..sel.start, byte);
        return Some(if before == width && after == width {
            KeyEdit {
                range: sel.start - width..sel.start + width,
                text: String::new(),
                selection: sel.start - width..sel.start - width,
            }
        } else {
            KeyEdit {
                range: sel.start..sel.start,
                text: format!("{marker}{marker}"),
                selection: sel.start + width..sel.start + width,
            }
        });
    };
    let caret = sel.is_empty().then(|| sel.start - target.start);
    let select = |start: usize, len: usize| match caret {
        Some(offset) => start + offset.min(len)..start + offset.min(len),
        None => start..start + len,
    };
    let text = &content[target.clone()];
    let runs = carrying_runs(text, byte, width);
    // The markers are inside the selection's edges, and they pair with each other.
    if runs.len() == 2 && runs[0].start == 0 && runs[1].end == text.len() {
        let inner = without_runs(text, &runs, width);
        return Some(KeyEdit {
            selection: select(target.start, inner.len()),
            range: target,
            text: inner,
        });
    }
    // They are just outside it.
    let (before, after) = runs_around(content, target.clone(), byte);
    if runs.is_empty() && carries(before, width) && carries(after, width) {
        return Some(KeyEdit {
            range: target.start - width..target.end + width,
            text: text.to_string(),
            selection: select(target.start - width, text.len()),
        });
    }
    let inner = if runs.len() >= 2 && runs.len().is_multiple_of(2) {
        without_runs(text, &runs, width)
    } else {
        text.to_string()
    };
    Some(KeyEdit {
        selection: select(target.start + width, inner.len()),
        range: target,
        text: format!("{marker}{inner}{marker}"),
    })
}

/// The selection without the whitespace at its edges; `None` when nothing is left.
fn trimmed(content: &str, sel: &Range<usize>) -> Option<Range<usize>> {
    let text = &content[sel.clone()];
    let start = sel.start + (text.len() - text.trim_start().len());
    let end = sel.end - (text.len() - text.trim_end().len());
    (start < end).then_some(start..end)
}

/// The word that contains or touches `at`.
fn word_at(content: &str, at: usize) -> Option<Range<usize>> {
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let start = at
        - content[..at]
            .chars()
            .rev()
            .take_while(word)
            .map(char::len_utf8)
            .sum::<usize>();
    let end = at
        + content[at..]
            .chars()
            .take_while(word)
            .map(char::len_utf8)
            .sum::<usize>();
    (start < end).then_some(start..end)
}

/// Which lines start inside a fenced code block. A fence closes only with its own character, at
/// least as long as it opened, and nothing after it (CommonMark 4.5), so `~~~` blocks and four
/// backticks around three are read correctly.
pub fn fenced_lines(lines: &[&str]) -> Vec<bool> {
    fence_scan(lines).0
}

/// [`fenced_lines`], and whether each line is itself the fence that opens or closes a block.
pub fn fence_scan(lines: &[&str]) -> (Vec<bool>, Vec<bool>) {
    let mut open: Option<(u8, usize)> = None;
    lines
        .iter()
        .map(|line| {
            let inside = open.is_some();
            let mut mark = false;
            if let Some((marker, len, rest)) = fence_run(line) {
                match open {
                    None => {
                        open = Some((marker, len));
                        mark = true;
                    }
                    Some((m, n)) if m == marker && len >= n && rest.trim().is_empty() => {
                        open = None;
                        mark = true;
                    }
                    Some(_) => {}
                }
            }
            (inside, mark)
        })
        .unzip()
}

/// Whether each line belongs to a `%%` comment of several lines: from a line that starts with `%%` and has no
/// second one, to the next line that ends with `%%`. Without an end it is text. The rule is `md-syntax`'s.
pub fn comment_lines(lines: &[&str], fenced: &[bool]) -> Vec<bool> {
    let mut out = vec![false; lines.len()];
    let Some(last_end) = lines.iter().rposition(|l| l.trim_end().ends_with("%%")) else {
        return out;
    };
    let mut row = 0;
    while row < last_end {
        let opens = !fenced[row]
            && lines[row]
                .trim_start()
                .strip_prefix("%%")
                .is_some_and(|rest| !rest.contains("%%"));
        if !opens {
            row += 1;
            continue;
        }
        let end = (row + 1..=last_end)
            .find(|&r| lines[r].trim_end().ends_with("%%"))
            .unwrap_or(last_end);
        out[row..=end].fill(true);
        row = end + 1;
    }
    out
}

/// The fence marker a line starts with, its length and the text after it.
pub(crate) fn fence_run(line: &str) -> Option<(u8, usize, &str)> {
    let line = line.trim_start();
    let marker = *line.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let len = line.bytes().take_while(|b| *b == marker).count();
    let rest = &line[len..];
    // An info string after backticks may not hold a backtick: that is inline code.
    (len >= 3 && !(marker == b'`' && rest.contains('`'))).then_some((marker, len, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(content: &str, edit: Option<KeyEdit>) -> (String, String) {
        let edit = edit.expect("an edit");
        let mut out = content.to_string();
        out.replace_range(edit.range, &edit.text);
        let selected = out[edit.selection].to_string();
        (out, selected)
    }

    #[test]
    fn tab_over_a_selection_indents_every_line_and_loses_no_text() {
        let doc = "first\n\nsecond\nthird\n";
        let (out, selected) = apply(doc, indent_lines(doc, &(0..doc.len()), 4));
        assert_eq!(out, "    first\n\n    second\n    third\n");
        assert_eq!(selected, out, "the same lines stay selected");
        let (out, selected) = apply(doc, indent_lines(doc, &(1..3), 4));
        assert_eq!(out, "    first\n\nsecond\nthird\n");
        assert_eq!(selected, "ir", "a selection inside one line keeps its text");
    }

    #[test]
    fn tab_in_a_quote_goes_one_level_deeper_and_shift_tab_comes_back() {
        for (before, after) in [
            ("> words", "> > words"),
            ("> - item", ">     - item"),
            ("> > deep", "> > > deep"),
            ("> 1. one", ">     1. one"),
        ] {
            let (text, _) = apply(before, indent_lines(before, &(3..3), 4));
            assert_eq!(text, after);
            let (text, _) = apply(after, outdent_lines(after, &(3..3), 4));
            assert_eq!(text, before);
        }
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line_alone() {
        let doc = "one\ntwo\nthree";
        let (out, selected) = apply(doc, indent_lines(doc, &(0..4), 2));
        assert_eq!(out, "  one\ntwo\nthree");
        assert_eq!(selected, "  one\n");
    }

    #[test]
    fn shift_tab_undoes_tab() {
        let doc = "- a\n- é\n\ttab\nplain";
        let all = 0..doc.len();
        let (inn, _) = apply(doc, indent_lines(doc, &all, 4));
        let (out, _) = apply(&inn, outdent_lines(&inn, &(0..inn.len()), 4));
        assert_eq!(out, doc);
        let (out, selected) = apply(doc, outdent_lines(doc, &all, 4));
        assert_eq!(out, "- a\n- é\ntab\nplain");
        assert_eq!(selected, out);
        assert_eq!(outdent_lines("plain", &(0..5), 4), None);
    }

    #[test]
    fn the_next_list_item_keeps_the_marker() {
        for (line, start, marker) in [
            ("- a", 2, "- "),
            ("  * a", 4, "  * "),
            ("9) a", 3, "10) "),
            ("- [x] a", 6, "- [ ] "),
            ("1. [x] a", 7, "2. [ ] "),
            ("4294967295. a", 12, "4294967295. "),
        ] {
            assert_eq!(next_item(line), Some((start, marker.to_string())), "{line}");
        }
        assert_eq!(next_item("plain"), None);
    }

    #[test]
    fn enter_continues_a_quote_and_ends_an_empty_one() {
        let enter = |doc: &str, caret: usize| {
            let edit = quote_newline(doc, caret).expect("an edit");
            let at = edit.selection.start;
            (apply(doc, Some(edit)).0, at)
        };
        assert_eq!(enter("> one", 5), ("> one\n> ".into(), 8));
        assert_eq!(enter("> one two", 6), ("> one \n> two".into(), 9));
        assert_eq!(
            enter("> [!note] Title", 15).0,
            "> [!note] Title\n> ",
            "a callout's text follows its title"
        );
        assert_eq!(enter(">tight", 6).0, ">tight\n> ");
        assert_eq!(enter(">> deep", 7).0, ">> deep\n>> ");
        assert_eq!(enter("> 1. a", 6).0, "> 1. a\n> 2. ");
        assert_eq!(enter("> a\n> - ", 8), ("> a\n> ".into(), 6));
        assert_eq!(enter("> a\n> ", 6), ("> a\n".into(), 4));
        assert_eq!(enter("> a", 1), ("\n> a".into(), 2));
        assert_eq!(quote_newline("plain", 3), None);
    }

    #[test]
    fn an_address_pasted_over_words_makes_a_link() {
        let paste = |doc: &str, sel: Range<usize>, url: &str| {
            link_paste(doc, &sel, url).map(|edit| apply(doc, Some(edit)).0)
        };
        let url = "https://example.com/a";
        assert_eq!(
            paste("see this page", 4..8, url).as_deref(),
            Some("see [this](https://example.com/a) page")
        );
        assert_eq!(
            paste("see this page", 4..9, " https://e.com/x_(y)\n").as_deref(),
            Some("see [this](https://e.com/x_%28y%29) page"),
            "spaces stay outside the link"
        );
        assert_eq!(paste("see this", 4..4, url), None, "nothing selected");
        assert_eq!(paste("see this", 4..8, "two words"), None);
        assert_eq!(paste("see this", 4..8, "https://"), None);
        assert_eq!(paste("a\nb", 0..3, url), None);
        assert_eq!(paste("http://old.com", 0..14, url), None);
        assert_eq!(paste("[a](old)", 4..7, url), None, "the link's own address");
        assert_eq!(paste("[a](old)", 0..8, url), None);
    }

    #[test]
    fn toggling_one_style_keeps_the_other() {
        assert_eq!(
            apply("**bold**", toggle_marker("**bold**", &(2..6), "*")).0,
            "***bold***"
        );
        assert_eq!(
            apply("***x***", toggle_marker("***x***", &(3..4), "*")).0,
            "**x**"
        );
        assert_eq!(
            apply("***x***", toggle_marker("***x***", &(0..7), "**")).0,
            "*x*"
        );
        assert_eq!(
            apply("*it*", toggle_marker("*it*", &(0..4), "**")).0,
            "***it***"
        );
    }

    #[test]
    fn a_selection_across_two_spans_becomes_one() {
        let doc = "**a** and **b**";
        let (out, selected) = apply(doc, toggle_marker(doc, &(0..doc.len()), "**"));
        assert_eq!(out, "**a and b**");
        assert_eq!(selected, "a and b");
        let (back, _) = apply(&out, toggle_marker(&out, &(2..9), "**"));
        assert_eq!(back, "a and b");
    }

    #[test]
    fn wrapping_keeps_edge_spaces_outside_and_toggles_back() {
        let (out, selected) = apply("a word b", toggle_marker("a word b", &(1..7), "**"));
        assert_eq!((out.as_str(), selected.as_str()), ("a **word** b", "word"));
        assert_eq!(
            apply(&out, toggle_marker(&out, &(4..8), "**")).0,
            "a word b"
        );
        assert_eq!(toggle_marker("a   b", &(1..4), "**"), None, "only spaces");
        let doc = "2 * 3 * 4";
        assert_eq!(
            apply(doc, toggle_marker(doc, &(0..9), "*")).0,
            "*2 * 3 * 4*"
        );
    }

    #[test]
    fn with_no_selection_the_word_or_an_empty_pair_is_used() {
        let edit = toggle_marker("one two", &(5..5), "**").expect("an edit");
        assert_eq!(edit.selection, 7..7, "the caret stays between w and o");
        assert_eq!(apply("one two", Some(edit)).0, "one **two**");
        let edit = toggle_marker("a  b", &(2..2), "`").expect("an edit");
        assert_eq!(edit.selection, 3..3);
        assert_eq!(apply("a  b", Some(edit)).0, "a `` b");
        assert_eq!(
            apply("a `` b", toggle_marker("a `` b", &(3..3), "`")).0,
            "a  b"
        );
    }

    #[test]
    fn fences_close_only_with_their_own_marker() {
        let doc = "~~~\n```\n~~~\nx\n````\n```\n````\ny\n```rust\n```no\n```\nz\n`a```b`";
        let lines: Vec<&str> = doc.split('\n').collect();
        let inside: Vec<bool> = fenced_lines(&lines);
        let open: Vec<&str> = lines
            .iter()
            .zip(&inside)
            .filter(|(_, i)| **i)
            .map(|(l, _)| *l)
            .collect();
        assert_eq!(open, ["```", "~~~", "```", "````", "```no", "```"]);
        assert_eq!(fence_run("```a`b"), None);
        let marks: Vec<usize> = (0..lines.len())
            .filter(|&r| fence_scan(&lines).1[r])
            .collect();
        assert_eq!(marks, [0, 2, 4, 6, 8, 10], "the fences themselves");
    }
}
