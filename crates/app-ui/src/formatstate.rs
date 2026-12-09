//! Which formatting the caret is in, for the toolbar's toggle look (D256, TB-5). A read-only scan
//! of the caret's line: nothing is parsed into a tree and nothing is written back (P2). The
//! editor's own highlighting spans are internal to `editor-engine`, so the toolbar asks this
//! instead; it only decides how buttons look, never what a command does.

/// The formatting at the caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatState {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub highlight: bool,
    pub code: bool,
    pub math: bool,
    pub link: bool,
    pub wikilink: bool,
    pub bullet: bool,
    pub numbered: bool,
    pub task: bool,
    pub quote: bool,
    pub callout: bool,
    /// 0 for a paragraph, 1 to 6 for a heading.
    pub heading: u8,
}

impl FormatState {
    /// Whether the toolbar button with this command id shows the toggle-on look.
    pub fn is_on(&self, command: &str) -> bool {
        match command {
            "format.bold" => self.bold,
            "format.italic" => self.italic,
            "format.strike" => self.strike,
            "format.underline" => self.underline,
            "format.highlight" => self.highlight,
            "format.code" => self.code,
            "format.math" => self.math,
            "format.link" => self.link,
            "format.wikilink" => self.wikilink,
            "format.bullet" => self.bullet,
            "format.numbered" => self.numbered,
            "format.task" => self.task,
            "format.quote" => self.quote,
            "format.callout" => self.callout,
            "format.paragraph" => self.heading == 0,
            "format.h1" => self.heading == 1,
            "format.h2" => self.heading == 2,
            "format.h3" => self.heading == 3,
            "format.h4" => self.heading == 4,
            "format.h5" => self.heading == 5,
            "format.h6" => self.heading == 6,
            _ => false,
        }
    }
}

/// Whether `col` (a byte offset in `line`) lies strictly inside a span opened and closed by
/// `marker`, pairing markers left to right.
fn inside_pairs(line: &str, col: usize, marker: &str) -> bool {
    let mut at = 0;
    let mut open: Option<usize> = None;
    while let Some(found) = line[at..].find(marker) {
        let pos = at + found;
        match open {
            None => open = Some(pos + marker.len()),
            Some(start) => {
                if start <= col && col <= pos {
                    return true;
                }
                open = None;
            }
        }
        at = pos + marker.len();
    }
    false
}

/// Whether `col` lies inside `open … close`.
fn inside_delimited(line: &str, col: usize, open: &str, close: &str) -> bool {
    let mut at = 0;
    while let Some(found) = line[at..].find(open) {
        let start = at + found;
        let body = start + open.len();
        let Some(len) = line[body..].find(close) else {
            return false;
        };
        let end = body + len + close.len();
        if start < col && col < end {
            return true;
        }
        at = end;
    }
    false
}

/// The formatting at byte offset `col` of `line` (one line of the note, without its newline).
pub fn format_state(line: &str, col: usize) -> FormatState {
    let col = col.min(line.len());
    let trimmed = line.trim_start();
    let mut state = FormatState::default();
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        state.heading = hashes as u8;
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        let rest = rest.trim_start();
        if rest.starts_with("[!") {
            state.callout = true;
        } else {
            state.quote = true;
        }
    }
    let list_body = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "));
    if let Some(body) = list_body {
        if body.starts_with("[ ] ") || body.starts_with("[x] ") || body.starts_with("[X] ") {
            state.task = true;
        } else {
            state.bullet = true;
        }
    } else {
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && matches!(trimmed.as_bytes().get(digits), Some(b'.') | Some(b')')) {
            state.numbered = true;
        }
    }
    state.code = inside_pairs(line, col, "`");
    if !state.code {
        state.bold = inside_pairs(line, col, "**") || inside_pairs(line, col, "__");
        state.strike = inside_pairs(line, col, "~~");
        state.highlight = inside_pairs(line, col, "==");
        state.math = inside_pairs(line, col, "$");
        state.underline = inside_delimited(line, col, "<u>", "</u>");
        state.wikilink = inside_delimited(line, col, "[[", "]]");
        state.link = !state.wikilink && inside_delimited(line, col, "[", ")");
        // A single `*` or `_` pair that is not part of a double marker.
        let singles: String = line.replace("**", "\u{0}\u{0}").replace("__", "\u{0}\u{0}");
        state.italic = inside_pairs(&singles, col, "*") || inside_pairs(&singles, col, "_");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_spans_are_on_only_inside_them() {
        let line = "a **bold** and *it* and `code` and ~~gone~~ ==hi== $x$";
        let at = |needle: &str| line.find(needle).expect(needle) + 1;
        assert!(format_state(line, at("bold")).bold);
        assert!(!format_state(line, at("and")).bold);
        assert!(format_state(line, at("it*")).italic);
        assert!(!format_state(line, at("bold")).italic, "** is not italic");
        assert!(format_state(line, at("code")).code);
        assert!(format_state(line, at("gone")).strike);
        assert!(format_state(line, at("hi")).highlight);
        assert!(format_state(line, at("x$")).math);
    }

    #[test]
    fn links_and_underline_are_detected() {
        let line = "see [[Note|alias]] and [site](https://x.org) and <u>under</u>";
        let at = |needle: &str| line.find(needle).expect(needle) + 1;
        let wiki = format_state(line, at("Note"));
        assert!(wiki.wikilink && !wiki.link);
        assert!(format_state(line, at("site")).link);
        assert!(format_state(line, at("under")).underline);
        assert!(!format_state(line, at("see")).link);
    }

    #[test]
    fn block_kinds_and_headings_come_from_the_line_start() {
        assert_eq!(format_state("## Title", 4).heading, 2);
        assert_eq!(format_state("#hashtag", 3).heading, 0);
        assert!(format_state("- item", 3).bullet);
        assert!(format_state("- [ ] todo", 7).task);
        assert!(!format_state("- [ ] todo", 7).bullet);
        assert!(format_state("12. step", 5).numbered);
        assert!(format_state("> quoted", 4).quote);
        let callout = format_state("> [!NOTE] Title", 10);
        assert!(callout.callout && !callout.quote);
        assert!(
            FormatState {
                bold: true,
                ..Default::default()
            }
            .is_on("format.bold")
        );
        assert!(!FormatState::default().is_on("format.h1"));
    }

    /// The seven heading commands, in level order: paragraph, then H1 to H6.
    const HEADING_IDS: [&str; 7] = [
        "format.paragraph",
        "format.h1",
        "format.h2",
        "format.h3",
        "format.h4",
        "format.h5",
        "format.h6",
    ];

    fn at_level(level: u8) -> FormatState {
        FormatState {
            heading: level,
            ..Default::default()
        }
    }

    #[test]
    fn each_heading_command_is_on_at_its_own_level() {
        for (level, id) in HEADING_IDS.iter().enumerate() {
            assert!(
                at_level(level as u8).is_on(id),
                "{id} is on at level {level}"
            );
        }
    }

    #[test]
    fn exactly_one_heading_command_is_on_at_every_level() {
        for level in 0..=6u8 {
            let state = at_level(level);
            let on = HEADING_IDS.iter().filter(|id| state.is_on(id)).count();
            assert_eq!(on, 1, "level {level} lights exactly one heading button");
            for (index, id) in HEADING_IDS.iter().enumerate() {
                assert_eq!(
                    state.is_on(id),
                    index as u8 == level,
                    "{id} at level {level}"
                );
            }
        }
    }

    #[test]
    fn d256_overflow_moves_whole_groups_from_the_right() {
        use crate::contract::overflow_groups;
        let groups = [
            ("history", 100.0),
            ("text", 300.0),
            ("headings", 100.0),
            ("lists", 200.0),
            ("blocks", 280.0),
        ];
        assert!(
            overflow_groups(&groups, 1000.0).is_empty(),
            "everything fits"
        );
        assert_eq!(overflow_groups(&groups, 800.0), vec!["blocks"]);
        assert_eq!(overflow_groups(&groups, 550.0), vec!["blocks", "lists"]);
        let with_table = [
            ("history", 100.0),
            ("text", 300.0),
            ("headings", 100.0),
            ("lists", 200.0),
            ("blocks", 280.0),
            ("table", 480.0),
        ];
        let moved = overflow_groups(&with_table, 100.0);
        assert_eq!(moved, vec!["blocks", "lists", "text"]);
        for kept in ["history", "headings", "table"] {
            assert!(!moved.contains(&kept), "{kept} never moves");
        }
    }
}
