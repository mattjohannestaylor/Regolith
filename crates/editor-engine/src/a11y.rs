//! What a screen reader is told about the editor's text (Regolith patch: `regolith-a11y`, D123, REQ-ED-8, ZG2).
//!
//! The window owns the note and knows what is shown on each line, with hidden markup left out and substitutions in.
//! It hands the editor a function that returns that ([`A11yText`]); the editor turns it into accessibility nodes
//! through GPUI's synthetic-children hook, only when an assistive technology is connected. A plain text field with
//! nothing hidden does not need a function: [`EditorState::set_a11y_plain`](crate::EditorState) reads its own text.
//!
//! The tree is one `TextRun` node for each stretch of at most [`RUN_CHARS`] characters of a line (AccessKit stores
//! word starts in a byte, so a run cannot be longer than 255 characters), under the editor's multi-line text input
//! node, which carries the selection. A line break is the last character of the last run of its line. The runs have
//! no bounds yet, so a screen reader reads and moves through the text, and a magnifier cannot follow the caret.

use std::rc::Rc;

use gpui::A11ySubtreeBuilder;
use gpui::accesskit::{Node, NodeId, Role, TextPosition, TextSelection};

/// The most characters in one text run.
pub const RUN_CHARS: usize = 100;

/// The text, caret and selection as the screen reader should read them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct A11yText {
    /// The shown text of each line, without its line break.
    pub lines: Vec<String>,
    /// Where the selection started, as (line, characters into the shown text of the line). Equal to `focus` for a
    /// caret. `None` when the caret is inside a block widget.
    pub anchor: Option<(usize, usize)>,
    /// The caret, or the moving end of the selection.
    pub focus: Option<(usize, usize)>,
    /// The note cannot be changed (Reading mode).
    pub read_only: bool,
}

/// A function that gives the current [`A11yText`]. It is called when a screen reader asks, not on every frame.
pub type A11yProvider = Rc<dyn Fn() -> A11yText>;

/// Where the editor gets what a screen reader reads.
#[derive(Clone, Default)]
pub(crate) enum A11ySource {
    /// Nothing: the node has a role and no text.
    #[default]
    None,
    /// The editor's own text, as it is stored (a plain text field).
    Plain,
    /// The host's function.
    Provider(A11yProvider),
}

/// One text run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub value: String,
    /// UTF-8 bytes of each character, the line break included.
    pub lengths: Vec<u8>,
    /// The characters where a word starts, other than the very start of a line.
    pub word_starts: Vec<u8>,
}

fn run_count(chars: usize) -> usize {
    chars.div_ceil(RUN_CHARS).max(1)
}

/// The text runs of the text, in order, a line at a time. An empty line is one run holding only its line break (the
/// last line has none).
pub(crate) fn runs_of(text: &A11yText) -> Vec<Run> {
    let mut out = Vec::new();
    let last_line = text.lines.len().saturating_sub(1);
    for (index, line) in text.lines.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let count = run_count(chars.len());
        for part in 0..count {
            let start = part * RUN_CHARS;
            let end = (start + RUN_CHARS).min(chars.len());
            let slice = &chars[start..end];
            let mut value: String = slice.iter().collect();
            let mut lengths: Vec<u8> = slice.iter().map(|c| c.len_utf8() as u8).collect();
            if part + 1 == count && index < last_line {
                value.push('\n');
                lengths.push(1);
            }
            let mut word_starts = Vec::new();
            for (offset, c) in slice.iter().enumerate() {
                let global = start + offset;
                if global > 0 && !c.is_whitespace() && chars[global - 1].is_whitespace() {
                    word_starts.push(offset as u8);
                }
            }
            out.push(Run {
                value,
                lengths,
                word_starts,
            });
        }
    }
    out
}

/// A position (line, characters into the line) as (run, character in that run). A position at the end of a line is on
/// the line break, or after the last character of the last line. `None` for a line that is not there.
pub(crate) fn run_position(text: &A11yText, at: (usize, usize)) -> Option<(usize, usize)> {
    let (line, character) = at;
    let target = text.lines.get(line)?;
    let before: usize = text.lines[..line]
        .iter()
        .map(|l| run_count(l.chars().count()))
        .sum();
    let length = target.chars().count();
    let count = run_count(length);
    let part = (character / RUN_CHARS).min(count - 1);
    let in_run = (length - part * RUN_CHARS).min(RUN_CHARS);
    let index = (character - part * RUN_CHARS).min(in_run);
    Some((before + part, index))
}

/// The line and the characters into it of a byte offset of `content`. An offset inside a character is taken down to
/// the character's start, and carriage returns are not counted.
pub fn position_in(content: &str, byte: usize) -> (usize, usize) {
    let mut at = byte.min(content.len());
    while !content.is_char_boundary(at) {
        at -= 1;
    }
    let before = &content[..at];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let characters = before[line_start..].chars().filter(|c| *c != '\r').count();
    (line, characters)
}

/// The text of a plain editor, with the selection given as `(anchor, head)` byte offsets.
pub(crate) fn plain_text(content: &str, selection: (usize, usize)) -> A11yText {
    A11yText {
        lines: content
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect(),
        anchor: Some(position_in(content, selection.0)),
        focus: Some(position_in(content, selection.1)),
        read_only: false,
    }
}

/// Adds the text runs as children of the editor's node and sets the selection and the read-only flag on it.
pub(crate) fn push_text(builder: &mut A11ySubtreeBuilder<'_>, text: &A11yText) {
    let runs = runs_of(text);
    let ids: Vec<NodeId> = (0..runs.len())
        .map(|k| builder.synthetic_node_id(("run", k)))
        .collect();
    for (run, id) in runs.iter().zip(&ids) {
        let mut node = Node::new(Role::TextRun);
        node.set_value(run.value.clone());
        node.set_character_lengths(run.lengths.clone());
        node.set_word_starts(run.word_starts.clone());
        builder.push_child(*id, node);
    }
    let position = |at: (usize, usize)| {
        run_position(text, at).map(|(run, character_index)| TextPosition {
            node: ids[run],
            character_index,
        })
    };
    if let (Some(anchor), Some(focus)) = (
        text.anchor.and_then(position),
        text.focus.and_then(position),
    ) {
        builder
            .parent_node()
            .set_text_selection(TextSelection { anchor, focus });
    }
    if text.read_only {
        builder.parent_node().set_read_only();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[&str]) -> A11yText {
        A11yText {
            lines: lines.iter().map(|l| (*l).to_string()).collect(),
            ..A11yText::default()
        }
    }

    #[test]
    fn a_line_is_a_run_that_ends_with_its_line_break_and_the_last_line_has_none() {
        let runs = runs_of(&text(&["hello world", "", "ab"]));
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].value, "hello world\n");
        assert_eq!(runs[0].lengths, vec![1; 12]);
        assert_eq!(runs[0].word_starts, vec![6]);
        assert_eq!(
            (runs[1].value.as_str(), runs[1].lengths.clone()),
            ("\n", vec![1])
        );
        assert_eq!(
            (runs[2].value.as_str(), runs[2].lengths.clone()),
            ("ab", vec![1, 1])
        );
    }

    #[test]
    fn a_long_line_is_split_into_runs_of_at_most_the_run_size_and_words_start_across_them() {
        let long = format!("{} {}", "a".repeat(RUN_CHARS - 1), "b".repeat(RUN_CHARS));
        let runs = runs_of(&text(&[&long]));
        // 99 a's, the space and 100 b's are 2 x RUN_CHARS characters, so two runs. `run_position` below
        // reaches run 1 for the 200th character on the same length of line.
        assert_eq!(runs.len(), 2, "{} characters", long.chars().count());
        assert!(runs.iter().all(|r| r.lengths.len() <= RUN_CHARS + 1));
        // The space is the last character of the first run, so the second run starts with a word.
        assert_eq!(runs[1].word_starts, vec![0]);
        assert_eq!(runs[0].value.chars().count(), RUN_CHARS);
    }

    #[test]
    fn a_character_is_counted_by_the_bytes_it_takes() {
        let runs = runs_of(&text(&["é日x"]));
        assert_eq!(runs[0].lengths, vec![2, 3, 1]);
    }

    #[test]
    fn a_position_is_found_in_the_run_that_holds_it() {
        let t = text(&["hello world", "", "ab"]);
        assert_eq!(run_position(&t, (0, 5)), Some((0, 5)));
        assert_eq!(
            run_position(&t, (0, 11)),
            Some((0, 11)),
            "the end of a line is on its line break"
        );
        assert_eq!(run_position(&t, (1, 0)), Some((1, 0)), "an empty line");
        assert_eq!(
            run_position(&t, (2, 2)),
            Some((2, 2)),
            "after the last character"
        );
        assert_eq!(run_position(&t, (3, 0)), None, "no such line");
        let long = text(&[&"x".repeat(2 * RUN_CHARS + 50)]);
        assert_eq!(run_position(&long, (0, RUN_CHARS)), Some((1, 0)));
        assert_eq!(run_position(&long, (0, 2 * RUN_CHARS + 50)), Some((2, 50)));
        let exact = text(&[&"x".repeat(2 * RUN_CHARS)]);
        assert_eq!(
            run_position(&exact, (0, 2 * RUN_CHARS)),
            Some((1, RUN_CHARS)),
            "the end of a full run"
        );
    }

    #[test]
    fn a_byte_offset_is_a_line_and_a_count_of_characters() {
        assert_eq!(position_in("ab\ncd", 0), (0, 0));
        assert_eq!(position_in("ab\ncd", 4), (1, 1));
        assert_eq!(position_in("ab\ncd", 99), (1, 2), "past the end is the end");
        assert_eq!(
            position_in("é日x", 1),
            (0, 0),
            "inside a character is its start"
        );
        assert_eq!(
            position_in("a\r\nb", 3),
            (1, 0),
            "a carriage return is not counted"
        );
    }

    #[test]
    fn a_plain_field_reads_its_own_text_and_selection() {
        let t = plain_text("one\ntwo", (1, 5));
        assert_eq!(t.lines, vec!["one".to_string(), "two".to_string()]);
        assert_eq!((t.anchor, t.focus), (Some((0, 1)), Some((1, 1))));
        assert!(!t.read_only);
    }
}
