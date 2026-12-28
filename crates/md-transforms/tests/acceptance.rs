//! Acceptance tests for `md-transforms` (task G0-6), written from the specification: REQ-CMD-3 and
//! REQ-CMD-4 (commands), REQ-TBL-2 and REQ-TBL-4 to REQ-TBL-7 (tables), REQ-XLS-1 and REQ-XLS-2
//! (paste conversion) and INV-RT-3 (a command changes only its intended bytes).
//!
//! The tests use the form the specification asks for in 6.12: `(text, selection)` in,
//! `(text, selection)` out. They compare table cell grids and not padding, because padding is
//! exactly what REQ-TBL-5 says may change only while a table is being edited.
//!
//! `apply_to_str`, `convert_paste` and `copy_table` are `todo!()` until Gate 1 task B4. These tests
//! fail until then and must pass unedited afterwards.
//!
//! Where the specification is silent, the expected value is an assumption, marked `[A]` in the
//! comment and recorded in `docs/code_documentation/interfaces/md-transforms.md`.

use regolith_markdown_syntax::Alignment;
use regolith_markdown_testkit::notes::f1;
use regolith_markdown_testkit::rng::{DEFAULT_SEED, Rng};
use regolith_markdown_text_buffer::Selection;
use regolith_markdown_transforms::{
    ClipboardPayload, Command, InlineFormat, Key, ListKind, Move, PasteOptions, PasteOutcome,
    TableCommand, TableCopyFormat, TransformError, apply_key_to_str, apply_to_str, convert_paste,
    copy_table,
};

// ---- helpers ------------------------------------------------------------------------------------

fn sel(anchor: usize, head: usize) -> Selection {
    Selection { anchor, head }
}

fn run(text: &str, selection: Selection, command: Command) -> (String, Selection) {
    match apply_to_str(&command, text, selection) {
        Ok(result) => result,
        Err(e) => panic!("{command:?} on {text:?} failed: {e:?}"),
    }
}

/// Split a table line into trimmed cells at unescaped pipes. The outer pipes are dropped.
fn split_row(line: &str) -> Vec<String> {
    let mut cells: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = line.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            current.push(c);
            if let Some(next) = chars.next() {
                current.push(next);
            }
        } else if c == '|' {
            cells.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(c);
        }
    }
    if !current.trim().is_empty() {
        cells.push(current.trim().to_string());
    }
    if cells.first().is_some_and(|c| c.is_empty()) {
        cells.remove(0);
    }
    cells
}

fn is_delimiter_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            let core = c.trim_matches(':');
            !core.is_empty() && core.chars().all(|ch| ch == '-')
        })
}

struct Parsed {
    rows: Vec<Vec<String>>,
    delimiter: Option<Vec<String>>,
}

fn parse_table(md: &str) -> Parsed {
    let mut rows = Vec::new();
    let mut delimiter = None;
    for line in md.lines().filter(|l| l.trim_start().starts_with('|')) {
        let cells = split_row(line);
        if delimiter.is_none() && is_delimiter_row(&cells) {
            delimiter = Some(cells);
        } else {
            rows.push(cells);
        }
    }
    Parsed { rows, delimiter }
}

fn grid(md: &str) -> Vec<Vec<String>> {
    parse_table(md).rows
}

fn g(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|r| r.iter().map(|c| c.to_string()).collect())
        .collect()
}

/// Offsets of the unescaped pipes in a line.
fn pipes(line: &str) -> Vec<usize> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'|' {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// A caret offset inside the cell at (row, column), where row 0 is the header and the delimiter row is not counted.
fn caret_in_cell(text: &str, row: usize, column: usize) -> Selection {
    let mut start = 0;
    let mut table_row = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches('\n');
        if bare.trim_start().starts_with('|') {
            if is_delimiter_row(&split_row(bare)) {
                start += line.len();
                continue;
            }
            if table_row == row {
                let p = pipes(bare);
                let open = p[column];
                let next = p.get(column + 1).copied().unwrap_or(bare.len());
                let mut at = open + 1;
                while at < next && bare.as_bytes()[at] == b' ' {
                    at += 1;
                }
                if at >= next {
                    at = open + 1;
                }
                return Selection::caret(start + at);
            }
            table_row += 1;
        }
        start += line.len();
    }
    panic!("no cell ({row}, {column}) in {text:?}");
}

/// The (row, column) of the cell containing `offset`, with the same counting as `caret_in_cell`.
fn cell_at(text: &str, offset: usize) -> (usize, usize) {
    let mut start = 0;
    let mut table_row = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches('\n');
        let end = start + line.len();
        if bare.trim_start().starts_with('|') {
            let delimiter = is_delimiter_row(&split_row(bare));
            if offset >= start && offset < end.max(start + 1) && !delimiter {
                let before = pipes(bare)
                    .into_iter()
                    .filter(|p| start + p < offset)
                    .count();
                return (table_row, before.saturating_sub(1));
            }
            if !delimiter {
                table_row += 1;
            }
        }
        start = end;
    }
    panic!("offset {offset} is not in a table cell of {text:?}");
}

const T: &str = "| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";

fn table_cmd(text: &str, selection: Selection, command: TableCommand) -> (String, Selection) {
    run(text, selection, Command::Table(command))
}

// ---- REQ-CMD-4: format toggles are idempotent and invertible -----------------------------------

#[test]
fn req_cmd_4_inline_toggles_table() {
    // [A] with an empty selection the caret keeps its place in the word; with a selection the
    // selection keeps covering the same text, now inside the markers.
    let cases: &[(&str, Selection, InlineFormat, &str, Selection)] = &[
        (
            "hello world",
            sel(2, 2),
            InlineFormat::Bold,
            "**hello** world",
            sel(4, 4),
        ),
        (
            "hello world",
            sel(0, 5),
            InlineFormat::Bold,
            "**hello** world",
            sel(2, 7),
        ),
        (
            "hello world",
            sel(6, 11),
            InlineFormat::Italic,
            "hello *world*",
            sel(7, 12),
        ),
        (
            "a b",
            sel(0, 3),
            InlineFormat::Strikethrough,
            "~~a b~~",
            sel(2, 5),
        ),
        (
            "mark me",
            sel(0, 4),
            InlineFormat::Highlight,
            "==mark== me",
            sel(2, 6),
        ),
        (
            "run it",
            sel(0, 3),
            InlineFormat::InlineCode,
            "`run` it",
            sel(1, 4),
        ),
        (
            "\u{65E5}\u{672C}\u{8A9E} text",
            sel(0, 9),
            InlineFormat::Bold,
            "**\u{65E5}\u{672C}\u{8A9E}** text",
            sel(2, 11),
        ),
        ("", sel(0, 0), InlineFormat::Bold, "****", sel(2, 2)),
        (
            "*hello*",
            sel(1, 6),
            InlineFormat::Bold,
            "***hello***",
            sel(3, 8),
        ),
    ];
    for (text, selection, format, expected_text, expected_selection) in cases {
        let (out, out_sel) = run(text, *selection, Command::Format(*format));
        assert_eq!(&out, expected_text, "{format:?} on {text:?}");
        assert_eq!(
            out_sel, *expected_selection,
            "{format:?} on {text:?}: selection"
        );
        // Invertible: the same command again restores text and selection.
        let (back, back_sel) = run(&out, out_sel, Command::Format(*format));
        assert_eq!(&back, text, "{format:?} twice on {text:?}");
        assert_eq!(
            back_sel, *selection,
            "{format:?} twice on {text:?}: selection"
        );
    }
}

#[test]
fn req_cmd_4_a_caret_inside_marked_text_toggles_it_off() {
    let (out, s) = run(
        "**hello** world",
        sel(4, 4),
        Command::Format(InlineFormat::Bold),
    );
    assert_eq!((out.as_str(), s), ("hello world", sel(2, 2)));
    let (out, s) = run(
        "**hello** world",
        sel(2, 7),
        Command::Format(InlineFormat::Bold),
    );
    assert_eq!((out.as_str(), s), ("hello world", sel(0, 5)));
}

#[test]
fn req_cmd_4_toggling_twice_is_the_identity_on_generated_text() {
    // Property test over F1: pick plain words from paragraph lines, toggle each format twice.
    let note = f1(DEFAULT_SEED).text;
    let mut rng = Rng::derive(DEFAULT_SEED, "cmd-4-property");
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut line_start = 0;
    let mut in_fence = false;
    for line in note.split_inclusive('\n') {
        if line.starts_with("```") {
            in_fence = !in_fence;
        }
        let first = line.chars().next().unwrap_or('\n');
        // Plain paragraph lines only: not inside a fence, and starting with a lowercase letter.
        if !in_fence && first.is_ascii_lowercase() {
            let mut at = line_start;
            for token in line.split_inclusive(' ') {
                let word = token.trim_end();
                if word.len() >= 3 && word.chars().all(|c| c.is_ascii_lowercase()) {
                    words.push((at, at + word.len()));
                }
                at += token.len();
            }
        }
        line_start += line.len();
    }
    assert!(words.len() > 100);
    let formats = [
        (InlineFormat::Bold, 2usize),
        (InlineFormat::Italic, 1),
        (InlineFormat::Strikethrough, 2),
        (InlineFormat::Highlight, 2),
        (InlineFormat::InlineCode, 1),
    ];
    for _ in 0..200 {
        let (start, end) = *rng.pick(&words);
        let (format, marker) = *rng.pick(&formats);
        let selection = sel(start, end);
        let (once, once_sel) = run(&note, selection, Command::Format(format));
        // INV-RT-3: only the two markers are new; every other byte is where it was.
        assert_eq!(once.len(), note.len() + 2 * marker, "{format:?}");
        assert_eq!(
            &once[..start],
            &note[..start],
            "{format:?}: text before the selection"
        );
        assert_eq!(
            &once[end + 2 * marker..],
            &note[end..],
            "{format:?}: text after the selection"
        );
        assert_eq!(
            &once[start + marker..end + marker],
            &note[start..end],
            "{format:?}: the selected text"
        );
        let (twice, twice_sel) = run(&once, once_sel, Command::Format(format));
        assert_eq!(twice, note, "{format:?} twice must restore the text");
        assert_eq!(
            twice_sel, selection,
            "{format:?} twice must restore the selection"
        );
    }
}

// ---- REQ-CMD-3: the command set -----------------------------------------------------------------

#[test]
fn req_cmd_3_block_commands() {
    assert_eq!(
        run("title", sel(0, 0), Command::Heading(Some(2))),
        ("## title".to_string(), sel(3, 3))
    );
    assert_eq!(
        run("## title", sel(3, 3), Command::Heading(None)).0,
        "title",
        "paragraph removes the heading marker"
    );
    assert_eq!(
        run("## title", sel(3, 3), Command::Heading(Some(1))).0,
        "# title",
        "a new level replaces the old"
    );
    assert_eq!(
        run("a\nb", sel(0, 3), Command::List(ListKind::Bullet)),
        ("- a\n- b".to_string(), sel(0, 7))
    );
    assert_eq!(
        run("a\nb", sel(0, 3), Command::List(ListKind::Numbered)).0,
        "1. a\n2. b"
    );
    assert_eq!(
        run("a", sel(0, 1), Command::List(ListKind::Task)).0,
        "- [ ] a"
    );
    assert_eq!(run("a\nb", sel(0, 3), Command::Quote).0, "> a\n> b");
    assert_eq!(
        run(
            "text",
            sel(0, 4),
            Command::Callout {
                callout_type: "note".to_string()
            }
        )
        .0,
        "> [!note]\n> text"
    );
    // Toggling a list or quote off restores the text.
    assert_eq!(
        run("- a\n- b", sel(0, 7), Command::List(ListKind::Bullet)).0,
        "a\nb"
    );
    assert_eq!(run("> a\n> b", sel(0, 7), Command::Quote).0, "a\nb");
}

#[test]
fn req_cmd_3_inline_and_insert_commands() {
    assert_eq!(
        run("site", sel(0, 4), Command::Link),
        ("[site]()".to_string(), sel(7, 7)),
        "[A] the caret lands in the empty destination"
    );
    assert_eq!(
        run("Note", sel(0, 4), Command::Wikilink),
        ("[[Note]]".to_string(), sel(2, 6))
    );
    assert_eq!(
        run("x^2", sel(0, 3), Command::Math { block: false }).0,
        "$x^2$"
    );
    assert_eq!(
        run("x^2", sel(0, 3), Command::Math { block: true }).0,
        "$$\nx^2\n$$"
    );
    assert_eq!(
        run("**a** *b*", sel(0, 9), Command::ClearFormatting).0,
        "a b"
    );
    let (code, _) = run(
        "let x = 1;",
        sel(0, 10),
        Command::CodeBlock {
            language: Some("rust".to_string()),
        },
    );
    assert!(
        code.starts_with("```rust\n")
            && code.contains("let x = 1;")
            && code.trim_end().ends_with("```"),
        "{code:?}"
    );
    let (note, _) = run("text", sel(4, 4), Command::Footnote);
    assert!(note.contains("[^1]") && note.contains("[^1]: "), "{note:?}");
    let (hr, _) = run("text", sel(4, 4), Command::HorizontalRule);
    assert!(hr.contains("\n---"), "{hr:?}");
}

#[test]
fn req_cmd_2_clear_formatting_leaves_bullets_operators_and_fences() {
    for (text, cleared) in [
        ("* one **two**\n* three", "* one two\n* three"),
        ("2 * 3 and a == b", "2 * 3 and a == b"),
        ("```rust\nx\n```", "```rust\nx\n```"),
        ("***\n==hi== ~~no~~ `c`", "***\nhi no c"),
    ] {
        let out = run(text, sel(0, text.len()), Command::ClearFormatting).0;
        assert_eq!(out, cleared);
    }
}

#[test]
fn req_cmd_2_a_rule_under_a_line_of_text_does_not_make_it_a_heading() {
    assert_eq!(
        run("text\n", sel(5, 5), Command::HorizontalRule).0,
        "text\n\n---"
    );
    assert_eq!(run("", sel(0, 0), Command::HorizontalRule).0, "---");
}

#[test]
fn req_cmd_3_insert_table_makes_the_requested_grid() {
    let (out, _) = run(
        "",
        sel(0, 0),
        Command::InsertTable {
            rows: 2,
            columns: 3,
        },
    );
    let parsed = parse_table(&out);
    assert_eq!(parsed.rows.len(), 3, "a header row and two body rows");
    assert!(parsed.rows.iter().all(|r| r.len() == 3));
    assert_eq!(parsed.delimiter.expect("a delimiter row").len(), 3);
}

#[test]
fn req_cmd_3_a_zero_column_table_is_refused() {
    match apply_to_str(
        &Command::InsertTable {
            rows: 1,
            columns: 0,
        },
        "",
        sel(0, 0),
    ) {
        Err(TransformError::InvalidArgument(_)) => {}
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
    match apply_to_str(&Command::Heading(Some(7)), "x", sel(0, 0)) {
        Err(TransformError::InvalidArgument(_)) => {}
        other => panic!("heading level 7 must be refused, got {other:?}"),
    }
}

#[test]
fn req_cmd_3_indent_and_outdent_are_inverses() {
    let text = "- a\n- b";
    let (indented, s) = run(text, sel(4, 4), Command::Indent);
    let second = indented.lines().nth(1).expect("second line");
    assert!(
        second.starts_with(char::is_whitespace) && second.trim_start() == "- b",
        "{indented:?}"
    );
    assert_eq!(
        indented.lines().next(),
        Some("- a"),
        "the first line is untouched"
    );
    let (back, _) = run(&indented, s, Command::Outdent);
    assert_eq!(back, text);
}

#[test]
fn req_cmd_3_no_command_emits_html() {
    // "No HTML color or font spans": every command speaks markdown.
    let commands = [
        Command::Format(InlineFormat::Bold),
        Command::Format(InlineFormat::Highlight),
        Command::Heading(Some(3)),
        Command::List(ListKind::Task),
        Command::Quote,
        Command::Callout {
            callout_type: "warning".to_string(),
        },
        Command::CodeBlock { language: None },
        Command::HorizontalRule,
        Command::Footnote,
        Command::Math { block: false },
        Command::Link,
        Command::Wikilink,
        Command::Image,
        Command::ClearFormatting,
    ];
    for command in commands {
        let (out, _) = run("some text here", sel(0, 4), command.clone());
        assert!(
            !out.contains('<') && !out.contains("style="),
            "{command:?} produced {out:?}"
        );
    }
}

#[test]
fn req_cmd_3_table_commands_outside_a_table_are_not_applicable() {
    for command in [
        TableCommand::DeleteRow,
        TableCommand::InsertColumn { right: true },
        TableCommand::Format,
        TableCommand::NextCell,
    ] {
        match apply_to_str(&Command::Table(command), "plain text", sel(2, 2)) {
            Err(TransformError::NotApplicable) => {}
            other => panic!("{command:?} outside a table: {other:?}"),
        }
    }
}

// ---- REQ-TBL-2: moving between cells --------------------------------------------------------------

#[test]
fn req_tbl_2_tab_and_shift_tab_move_between_cells() {
    let (text, s) = table_cmd(T, caret_in_cell(T, 1, 0), TableCommand::NextCell);
    assert_eq!(text, T, "moving does not edit");
    assert_eq!(cell_at(&text, s.head), (1, 1));
    let (text, s) = table_cmd(T, caret_in_cell(T, 1, 1), TableCommand::NextCell);
    assert_eq!(text, T);
    assert_eq!(
        cell_at(&text, s.head),
        (2, 0),
        "Tab at the end of a row goes to the start of the next"
    );
    let (text, s) = table_cmd(T, caret_in_cell(T, 1, 0), TableCommand::PreviousCell);
    assert_eq!(
        cell_at(&text, s.head),
        (0, 1),
        "Shift-Tab goes back, skipping the delimiter row"
    );
    let (text, s) = table_cmd(T, caret_in_cell(T, 0, 0), TableCommand::PreviousCell);
    assert_eq!(
        (text.as_str(), cell_at(&text, s.head)),
        (T, (0, 0)),
        "[A] Shift-Tab in the first cell stays put"
    );
}

#[test]
fn req_tbl_2_tab_in_the_last_cell_appends_a_row() {
    let (text, s) = table_cmd(T, caret_in_cell(T, 2, 1), TableCommand::NextCell);
    assert_eq!(
        grid(&text),
        g(&[&["A", "B"], &["1", "2"], &["3", "4"], &["", ""]])
    );
    assert_eq!(
        cell_at(&text, s.head),
        (3, 0),
        "the caret moves into the new row"
    );
}

// ---- REQ-TBL-4: table commands -------------------------------------------------------------------

#[test]
fn req_tbl_4_row_commands() {
    let at = caret_in_cell(T, 1, 0);
    assert_eq!(
        grid(&table_cmd(T, at, TableCommand::InsertRow { below: true }).0),
        g(&[&["A", "B"], &["1", "2"], &["", ""], &["3", "4"]])
    );
    assert_eq!(
        grid(&table_cmd(T, at, TableCommand::InsertRow { below: false }).0),
        g(&[&["A", "B"], &["", ""], &["1", "2"], &["3", "4"]])
    );
    assert_eq!(
        grid(&table_cmd(T, at, TableCommand::DeleteRow).0),
        g(&[&["A", "B"], &["3", "4"]])
    );
    assert_eq!(
        grid(&table_cmd(T, at, TableCommand::MoveRow(Move::Forward)).0),
        g(&[&["A", "B"], &["3", "4"], &["1", "2"]])
    );
}

#[test]
fn req_tbl_4_column_commands() {
    let at = caret_in_cell(T, 1, 0);
    let (inserted, _) = table_cmd(T, at, TableCommand::InsertColumn { right: true });
    assert_eq!(
        grid(&inserted),
        g(&[&["A", "", "B"], &["1", "", "2"], &["3", "", "4"]])
    );
    assert_eq!(
        parse_table(&inserted).delimiter.expect("delimiter").len(),
        3,
        "the delimiter row grows with the table"
    );
    let (left, _) = table_cmd(T, at, TableCommand::InsertColumn { right: false });
    assert_eq!(
        grid(&left),
        g(&[&["", "A", "B"], &["", "1", "2"], &["", "3", "4"]])
    );
    let b = caret_in_cell(T, 1, 1);
    assert_eq!(
        grid(&table_cmd(T, b, TableCommand::DeleteColumn).0),
        g(&[&["A"], &["1"], &["3"]])
    );
    assert_eq!(
        grid(&table_cmd(T, at, TableCommand::MoveColumn(Move::Forward)).0),
        g(&[&["B", "A"], &["2", "1"], &["4", "3"]])
    );
}

#[test]
fn req_tbl_4_alignment_is_written_to_the_delimiter_row() {
    let b = caret_in_cell(T, 1, 1);
    let cases = [
        (Alignment::Left, true, false),
        (Alignment::Center, true, true),
        (Alignment::Right, false, true),
    ];
    for (alignment, starts, ends) in cases {
        let (out, _) = table_cmd(T, b, TableCommand::Align(alignment));
        let delimiter = parse_table(&out).delimiter.expect("delimiter");
        assert_eq!(
            (delimiter[1].starts_with(':'), delimiter[1].ends_with(':')),
            (starts, ends),
            "{alignment:?}"
        );
        assert!(!delimiter[0].contains(':'), "the other column is untouched");
        assert_eq!(grid(&out), grid(T), "alignment never changes cell content");
    }
}

#[test]
fn req_tbl_4_sort_by_column() {
    let text = "| Name | N |\n|---|---|\n| b | 10 |\n| a | 9 |\n| c | 100 |\n";
    let name = caret_in_cell(text, 1, 0);
    let number = caret_in_cell(text, 1, 1);
    let ascending = table_cmd(text, name, TableCommand::SortByColumn { descending: false }).0;
    assert_eq!(
        grid(&ascending),
        g(&[&["Name", "N"], &["a", "9"], &["b", "10"], &["c", "100"]])
    );
    let descending = table_cmd(text, name, TableCommand::SortByColumn { descending: true }).0;
    assert_eq!(
        grid(&descending),
        g(&[&["Name", "N"], &["c", "100"], &["b", "10"], &["a", "9"]])
    );
    let numeric = table_cmd(
        text,
        number,
        TableCommand::SortByColumn { descending: false },
    )
    .0;
    assert_eq!(
        grid(&numeric),
        g(&[&["Name", "N"], &["a", "9"], &["b", "10"], &["c", "100"]]),
        "[A] a column of numbers sorts as numbers"
    );
}

#[test]
fn req_tbl_4_a_column_with_nan_and_empty_cells_sorts_the_same_way_every_time() {
    // "NaN" reads as a number that compares with nothing; the order must still be one order.
    let mut text = String::from("| N |\n|---|\n");
    for i in 0..60 {
        let cell = match i % 4 {
            0 => "NaN".to_string(),
            1 => String::new(),
            _ => ((i * 37) % 60).to_string(),
        };
        text.push_str(&format!("| {cell} |\n"));
    }
    let at = caret_in_cell(&text, 1, 0);
    let sorted = table_cmd(&text, at, TableCommand::SortByColumn { descending: false }).0;
    let numbers: Vec<f64> = grid(&sorted)
        .iter()
        .filter_map(|row| row[0].trim().parse::<f64>().ok())
        .collect();
    assert_eq!(numbers.len(), 45);
    assert!(
        numbers[..30].windows(2).all(|pair| pair[0] <= pair[1]),
        "{numbers:?}"
    );
    assert!(numbers[30..].iter().all(|n| n.is_nan()), "{numbers:?}");
}

#[test]
fn req_tbl_4_inverse_commands_restore_the_grid() {
    let at = caret_in_cell(T, 1, 0);
    let (with_row, row_sel) = table_cmd(T, at, TableCommand::InsertRow { below: true });
    let (back, _) = table_cmd(&with_row, row_sel, TableCommand::DeleteRow);
    assert_eq!(
        grid(&back),
        grid(T),
        "[A] after Insert row the caret is in the new row"
    );
    let (with_col, col_sel) = table_cmd(T, at, TableCommand::InsertColumn { right: true });
    let (back, _) = table_cmd(&with_col, col_sel, TableCommand::DeleteColumn);
    assert_eq!(
        grid(&back),
        grid(T),
        "[A] after Insert column the caret is in the new column"
    );
    let (moved, moved_sel) = table_cmd(T, at, TableCommand::MoveRow(Move::Forward));
    let (back, _) = table_cmd(&moved, moved_sel, TableCommand::MoveRow(Move::Backward));
    assert_eq!(grid(&back), grid(T), "[A] the caret follows a moved row");
}

// ---- REQ-TBL-5 and REQ-TBL-6: formatting only what is being edited -----------------------------

#[test]
fn req_tbl_5_format_pads_columns_and_is_idempotent() {
    let text = "|A|B|\n|-|-|\n|1|22|\n|333|4|\n";
    let at = caret_in_cell(text, 1, 0);
    let (once, s) = table_cmd(text, at, TableCommand::Format);
    assert_eq!(
        grid(&once),
        grid(text),
        "formatting never changes cell content"
    );
    let widths: Vec<usize> = once.lines().map(|l| l.len()).collect();
    assert!(
        widths.iter().all(|w| *w == widths[0]),
        "every row has the same width after formatting: {once:?}"
    );
    let (twice, _) = table_cmd(&once, s, TableCommand::Format);
    assert_eq!(twice, once, "format is idempotent");
}

#[test]
fn req_tbl_5_format_touches_only_the_table_being_edited() {
    let first = "|A|B|\n|-|-|\n|1|22|\n";
    let second = "|C|D|\n|-|-|\n|x|yy|\n";
    let text = format!("Before\n\n{first}\nBetween\n\n{second}\nAfter\n");
    let at = caret_in_cell(&text, 1, 0); // a caret in the first table
    let (out, _) = table_cmd(&text, at, TableCommand::Format);
    assert!(
        out.starts_with("Before\n\n"),
        "text before the table is untouched"
    );
    assert!(
        out.contains("\nBetween\n\n"),
        "text between the tables is untouched"
    );
    assert!(
        out.contains(second),
        "another table is never formatted (REQ-TBL-5)"
    );
    assert!(out.ends_with("\nAfter\n"));
    assert!(!out.contains(first), "the edited table was formatted");
}

#[test]
fn req_tbl_6_ragged_rows_are_padded_when_the_table_is_edited() {
    let text = "| One | Two |\n|---|---|\n| only |\n";
    let (out, _) = table_cmd(text, caret_in_cell(text, 0, 0), TableCommand::Format);
    assert_eq!(
        grid(&out),
        g(&[&["One", "Two"], &["only", ""]]),
        "the short row gains an empty cell"
    );
}

// ---- REQ-TBL-7: copy as TSV, markdown or HTML; convert delimited text ---------------------------

#[test]
fn req_tbl_7_copy_as_tsv_markdown_and_html() {
    let offset = caret_in_cell(T, 1, 0).head;
    assert_eq!(
        copy_table(T, offset, TableCopyFormat::Tsv).as_deref(),
        Some("A\tB\n1\t2\n3\t4"),
        "[A] rows joined by newlines, no trailing newline"
    );
    let markdown = copy_table(T, offset, TableCopyFormat::Markdown).expect("markdown");
    assert_eq!(grid(&markdown), grid(T));
    let html = copy_table(T, offset, TableCopyFormat::Html).expect("html");
    for needle in [
        "<table>",
        "<th>A</th>",
        "<td>1</td>",
        "<td>4</td>",
        "</table>",
    ] {
        assert!(html.contains(needle), "{needle} missing in {html:?}");
    }
    assert_eq!(copy_table("not a table", 3, TableCopyFormat::Tsv), None);
}

#[test]
fn req_tbl_7_a_selected_tsv_or_csv_block_becomes_a_table() {
    let (tsv, _) = run("a\tb\n1\t2", sel(0, 7), Command::ConvertToTable);
    assert_eq!(grid(&tsv), g(&[&["a", "b"], &["1", "2"]]));
    assert!(parse_table(&tsv).delimiter.is_some());
    let (csv, _) = run("a,b\n1,2", sel(0, 7), Command::ConvertToTable);
    assert_eq!(grid(&csv), g(&[&["a", "b"], &["1", "2"]]));
    let (mixed, _) = run("a,b\tc\n1,2\t3", sel(0, 11), Command::ConvertToTable);
    assert_eq!(
        grid(&mixed),
        g(&[&["a,b", "c"], &["1,2", "3"]]),
        "tabs win when the block has any"
    );
}

// ---- REQ-XLS-1 and REQ-XLS-2: smart paste --------------------------------------------------------

fn paste_plain(text: &str, options: &PasteOptions) -> PasteOutcome {
    convert_paste(
        &ClipboardPayload {
            plain: Some(text.to_string()),
            html: None,
        },
        "",
        options,
    )
}

fn converted(outcome: PasteOutcome) -> String {
    match outcome {
        PasteOutcome::Converted(md) => md,
        other => panic!("expected a conversion, got {other:?}"),
    }
}

#[test]
fn req_xls_1_tab_separated_text_becomes_a_table() {
    let md = converted(paste_plain(
        "Name\tQty\nTea\t2\nCoffee\t10",
        &PasteOptions::default(),
    ));
    assert_eq!(
        grid(&md),
        g(&[&["Name", "Qty"], &["Tea", "2"], &["Coffee", "10"]])
    );
    assert_eq!(
        paste_plain("just some words", &PasteOptions::default()),
        PasteOutcome::Plain
    );
    assert_eq!(
        paste_plain("one line, no tabs", &PasteOptions::default()),
        PasteOutcome::Plain
    );
}

#[test]
fn req_xls_1_html_tables_are_used_only_when_tsv_is_absent() {
    let html = "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>";
    let only_html = convert_paste(
        &ClipboardPayload {
            plain: None,
            html: Some(html.to_string()),
        },
        "",
        &PasteOptions::default(),
    );
    assert_eq!(grid(&converted(only_html)), g(&[&["A", "B"], &["1", "2"]]));
    let both = convert_paste(
        &ClipboardPayload {
            plain: Some("x\ty\n7\t8".to_string()),
            html: Some(html.to_string()),
        },
        "",
        &PasteOptions::default(),
    );
    assert_eq!(
        grid(&converted(both)),
        g(&[&["x", "y"], &["7", "8"]]),
        "TSV is preferred"
    );
}

#[test]
fn req_xls_2_quotes_newlines_pipes_and_trailing_empties() {
    let options = PasteOptions::default();
    let quoted = converted(paste_plain("\"line one\nline two\"\tx\n1\t2", &options));
    assert_eq!(
        grid(&quoted)[0],
        vec!["line one<br>line two".to_string(), "x".to_string()],
        "an embedded newline becomes <br>"
    );
    let pipe = converted(paste_plain("a|b\tc\n1\t2", &options));
    assert_eq!(
        grid(&pipe)[0],
        vec!["a\\|b".to_string(), "c".to_string()],
        "a pipe in a cell is escaped"
    );
    let trailing = converted(paste_plain("a\tb\t\n1\t2\t", &options));
    assert_eq!(
        grid(&trailing),
        g(&[&["a", "b", ""], &["1", "2", ""]]),
        "[A] trailing empty cells are kept"
    );
    let doubled = converted(paste_plain("\"say \"\"hi\"\"\"\tx\n1\t2", &options));
    assert_eq!(
        grid(&doubled)[0][0],
        "say \"hi\"",
        "doubled quotes inside a quoted cell are one quote"
    );
}

#[test]
fn req_xls_2_header_detection_and_numeric_alignment_follow_the_settings() {
    let data = "Name\tQty\nTea\t2\nCoffee\t10";
    let md = converted(paste_plain(data, &PasteOptions::default()));
    let delimiter = parse_table(&md).delimiter.expect("delimiter");
    assert!(
        !delimiter[0].ends_with(':')
            && delimiter[1].ends_with(':')
            && !delimiter[1].starts_with(':'),
        "numeric column is right-aligned: {delimiter:?}"
    );
    let plain = converted(paste_plain(
        data,
        &PasteOptions {
            right_align_numbers: false,
            ..PasteOptions::default()
        },
    ));
    assert!(!parse_table(&plain).delimiter.expect("delimiter")[1].ends_with(':'));
    let no_header = converted(paste_plain(
        data,
        &PasteOptions {
            first_row_is_header: false,
            ..PasteOptions::default()
        },
    ));
    assert_eq!(
        grid(&no_header),
        g(&[
            &["", ""],
            &["Name", "Qty"],
            &["Tea", "2"],
            &["Coffee", "10"]
        ]),
        "[A] without a header row an empty one is added, because a markdown table needs one"
    );
}

#[test]
fn req_xls_2_large_pastes_ask_for_confirmation() {
    let row = (0..10)
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("\t");
    let big = (0..60).map(|_| row.clone()).collect::<Vec<_>>().join("\n");
    assert_eq!(
        paste_plain(&big, &PasteOptions::default()),
        PasteOutcome::NeedsConfirmation { cells: 600 }
    );
    let small = (0..5).map(|_| row.clone()).collect::<Vec<_>>().join("\n");
    assert!(matches!(
        paste_plain(&small, &PasteOptions::default()),
        PasteOutcome::Converted(_)
    ));
}

#[test]
fn req_xls_1_a_url_over_a_selection_becomes_a_link() {
    // 5.9 smart paste.
    let payload = ClipboardPayload {
        plain: Some("https://example.com/page".to_string()),
        html: None,
    };
    assert_eq!(
        convert_paste(&payload, "my site", &PasteOptions::default()),
        PasteOutcome::Converted("[my site](https://example.com/page)".to_string())
    );
}

// ---- smart typing: REQ-TBL-2 (Enter, Shift-Enter), REQ-TBL-3, REQ-CMD-3 (lists) ------------------------

fn key(k: Key, text: &str, selection: Selection) -> (String, Selection) {
    match apply_key_to_str(k, text, selection) {
        Ok(result) => result,
        Err(e) => panic!("{k:?} on {text:?} failed: {e:?}"),
    }
}

fn not_applicable(k: Key, text: &str, selection: Selection) {
    match apply_key_to_str(k, text, selection) {
        Err(TransformError::NotApplicable) => {}
        other => panic!("{k:?} on {text:?} should have no smart meaning: {other:?}"),
    }
}

/// Type `s` at `at` the way the editor does: smart behaviour where the key has it, else the plain insertion.
fn type_text(text: &str, at: usize, s: &str) -> (String, Selection) {
    let mut text = text.to_string();
    let mut caret = Selection::caret(at);
    for c in s.chars() {
        match apply_key_to_str(Key::Char(c), &text, caret) {
            Ok((t, sel)) => {
                text = t;
                caret = sel;
            }
            Err(TransformError::NotApplicable) => {
                text.insert(caret.head, c);
                caret = Selection::caret(caret.head + c.len_utf8());
            }
            Err(e) => panic!("typing {c:?} failed: {e:?}"),
        }
    }
    (text, caret)
}

#[test]
fn req_tbl_2_enter_moves_down_a_row() {
    let (text, s) = key(Key::Enter, T, caret_in_cell(T, 1, 1));
    assert_eq!(text, T, "moving does not edit");
    assert_eq!(cell_at(&text, s.head), (2, 1), "same column, next row");
    let (text, s) = key(Key::Enter, T, caret_in_cell(T, 0, 0));
    assert_eq!(text, T);
    assert_eq!(
        cell_at(&text, s.head),
        (1, 0),
        "from the header into the first body row"
    );
}

#[test]
fn req_tbl_2_enter_on_the_last_row_appends_one() {
    let (text, s) = key(Key::Enter, T, caret_in_cell(T, 2, 1));
    assert_eq!(
        grid(&text),
        g(&[&["A", "B"], &["1", "2"], &["3", "4"], &["", ""]])
    );
    assert_eq!(cell_at(&text, s.head), (3, 1));
}

#[test]
fn req_tbl_2_shift_enter_scaffolds_the_delimiter_and_a_body_row() {
    let typed = "| Name | Age |\n";
    let (text, s) = key(Key::ShiftEnter, typed, Selection::caret(8));
    assert_eq!(grid(&text), g(&[&["Name", "Age"], &["", ""]]));
    assert_eq!(parse_table(&text).delimiter.map(|d| d.len()), Some(2));
    assert_eq!(
        cell_at(&text, s.head),
        (1, 0),
        "the caret lands in the first body cell"
    );
    // A header typed without outer pipes works too.
    let (text, _) = key(Key::ShiftEnter, "Name | Age", Selection::caret(2));
    assert_eq!(grid(&text), g(&[&["Name", "Age"], &["", ""]]));
    // A following paragraph is kept apart from the new table by a blank line.
    let (text, _) = key(Key::ShiftEnter, "| a | b |\nnext\n", Selection::caret(3));
    assert!(text.contains("|\n\nnext\n"), "got {text:?}");
}

#[test]
fn req_tbl_2_shift_enter_has_no_smart_meaning_elsewhere() {
    not_applicable(Key::ShiftEnter, T, caret_in_cell(T, 1, 0));
    not_applicable(Key::ShiftEnter, "plain text\n", Selection::caret(3));
    not_applicable(Key::ShiftEnter, "\n", Selection::caret(0));
    not_applicable(Key::Enter, "plain text\n", Selection::caret(3));
}

#[test]
fn req_tbl_3_typing_a_header_cell_grows_the_delimiter_and_body_rows() {
    let at = T.find('\n').expect("header line");
    // A space after the closing pipe adds no cell: the character is inserted as usual.
    not_applicable(Key::Char(' '), T, Selection::caret(at));
    let (text, s) = type_text(T, at, " C");
    assert_eq!(
        grid(&text),
        g(&[&["A", "B", "C"], &["1", "2", ""], &["3", "4", ""]])
    );
    assert_eq!(parse_table(&text).delimiter.map(|d| d.len()), Some(3));
    assert_eq!(s.head, at + 2, "the caret stays after the typed text");
    // Closing the cell with a pipe changes nothing more.
    let (closed, _) = type_text(&text, s.head, " |");
    assert_eq!(grid(&closed), grid(&text));
}

#[test]
fn req_tbl_3_a_pipe_typed_inside_the_header_makes_a_new_cell_everywhere() {
    let (text, _) = type_text(T, 4, "|");
    for row in grid(&text) {
        assert_eq!(row.len(), 3, "every row has three cells in {text:?}");
    }
    assert_eq!(parse_table(&text).delimiter.map(|d| d.len()), Some(3));
}

#[test]
fn req_tbl_3_growing_by_any_number_of_cells_keeps_the_grid_rectangular() {
    let mut text = T.to_string();
    let mut expected = 2;
    for _ in 0..5 {
        let at = text.find('\n').expect("header line");
        text = type_text(&text, at, " X |").0;
        expected += 1;
        let rows = grid(&text);
        assert!(rows.iter().all(|r| r.len() == expected), "{text:?}");
        assert_eq!(
            parse_table(&text).delimiter.map(|d| d.len()),
            Some(expected)
        );
        assert_eq!(
            rows[1][..2],
            ["1".to_string(), "2".to_string()],
            "body cells survive"
        );
    }
}

#[test]
fn req_tbl_3_typing_outside_a_header_has_no_smart_meaning() {
    not_applicable(Key::Char('x'), T, caret_in_cell(T, 1, 0));
    not_applicable(Key::Char('|'), "no table here", Selection::caret(3));
}

#[test]
fn req_tbl_3_backspace_on_a_fresh_empty_row_removes_it() {
    let with_empty = "| A | B |\n|---|---|\n| 1 | 2 |\n|   |   |\n";
    let (text, s) = key(Key::Backspace, with_empty, caret_in_cell(with_empty, 2, 1));
    assert_eq!(text, "| A | B |\n|---|---|\n| 1 | 2 |\n");
    assert_eq!(
        cell_at(&text, s.head),
        (1, 1),
        "the caret goes to the row above"
    );
    // Without a final line break the break before the row goes instead.
    let bare = "| A | B |\n|---|---|\n| 1 | 2 |\n|   |   |";
    let (text, _) = key(Key::Backspace, bare, caret_in_cell(bare, 2, 0));
    assert_eq!(text, "| A | B |\n|---|---|\n| 1 | 2 |");
    // A row with content, the header and a selection are left to the ordinary Backspace.
    not_applicable(Key::Backspace, T, caret_in_cell(T, 1, 0));
    not_applicable(Key::Backspace, T, caret_in_cell(T, 0, 0));
    not_applicable(Key::Backspace, with_empty, sel(10, 40));
}

#[test]
fn req_cmd_3_smart_enter_continues_and_ends_lists() {
    let (text, s) = key(Key::Enter, "- a", Selection::caret(3));
    assert_eq!((text.as_str(), s.head), ("- a\n- ", 6));
    let (text, s) = key(Key::Enter, "- [x] a", Selection::caret(7));
    assert_eq!((text.as_str(), s.head), ("- [x] a\n- [ ] ", 14));
    let (text, s) = key(Key::Enter, "- ab", Selection::caret(3));
    assert_eq!(
        (text.as_str(), s.head),
        ("- a\n- b", 6),
        "the text after the caret moves down"
    );
    let (text, s) = key(Key::Enter, "- a\n- ", Selection::caret(6));
    assert_eq!(
        (text.as_str(), s.head),
        ("- a\n", 4),
        "an empty top-level item drops its marker"
    );
    let (text, s) = key(Key::Enter, "- a\n  - ", Selection::caret(8));
    assert_eq!(
        (text.as_str(), s.head),
        ("- a\n- ", 6),
        "an empty nested item outdents"
    );
    let (text, s) = key(Key::Enter, "  * a", Selection::caret(5));
    assert_eq!(
        (text.as_str(), s.head),
        ("  * a\n  * ", 10),
        "indent and marker character are kept"
    );
}

#[test]
fn req_cmd_3_smart_enter_renumbers_the_items_after_the_new_one() {
    let (text, s) = key(Key::Enter, "1. a\n2. b\n3. c", Selection::caret(4));
    assert_eq!((text.as_str(), s.head), ("1. a\n2. \n3. b\n4. c", 8));
    // A list numbered 1. 1. 1. keeps its style.
    let (text, _) = key(Key::Enter, "1. a\n1. b", Selection::caret(4));
    assert_eq!(text, "1. a\n1. \n1. b");
    // Renumbering stops at the end of the list level.
    let (text, _) = key(Key::Enter, "1. a\n2. b\n\n5. z", Selection::caret(4));
    assert_eq!(text, "1. a\n2. \n3. b\n\n5. z");
    // Children are skipped over, not renumbered.
    let (text, _) = key(Key::Enter, "1. a\n2. b\n   1. x\n3. c", Selection::caret(4));
    assert_eq!(text, "1. a\n2. \n3. b\n   1. x\n4. c");
}

#[test]
fn req_cmd_3_smart_enter_leaves_code_and_markers_alone() {
    let fenced = "```\n- a\n```";
    not_applicable(Key::Enter, fenced, Selection::caret(7));
    not_applicable(Key::Enter, "- a", Selection::caret(1));
    not_applicable(Key::Enter, "- a", sel(0, 3));
}

#[test]
fn req_cmd_3_smart_typing_keeps_the_text_outside_its_edit() {
    let note = "intro\n\n- a\n- b\n\ntail\n";
    let at = note.find("- a").expect("item") + 3;
    let (text, _) = key(Key::Enter, note, Selection::caret(at));
    assert!(text.starts_with("intro\n\n- a\n- \n- b\n"));
    assert!(text.ends_with("\ntail\n"));
}

// ---- REQ-TBL-8: formulas are out (D10) -------------------------------------------------------------

#[test]
fn req_tbl_8_formula_text_is_never_evaluated_or_rewritten() {
    // D10: there is no formula engine. A cell that looks like a formula is ordinary text and every
    // table operation leaves it exactly as typed.
    let sheet = "| Item | Cost |\n|---|---|\n| a | 3 |\n| b | 4 |\n| Total | =SUM(B2:B3) |\n";
    let at = caret_in_cell(sheet, 3, 0);
    for command in [
        TableCommand::Format,
        TableCommand::InsertRow { below: true },
        TableCommand::InsertColumn { right: true },
        TableCommand::MoveRow(Move::Backward),
        TableCommand::Align(Alignment::Right),
    ] {
        let (text, _) = table_cmd(sheet, at, command);
        assert!(
            grid(&text)
                .iter()
                .any(|row| row.iter().any(|c| c == "=SUM(B2:B3)")),
            "{command:?} changed the formula cell: {text:?}"
        );
        assert!(
            !text.contains("<!--"),
            "no formula comment is ever written: {text:?}"
        );
    }
    let outcome = convert_paste(
        &ClipboardPayload {
            plain: Some("x\ty\n=1+1\t=A1*2".to_string()),
            html: None,
        },
        "",
        &PasteOptions::default(),
    );
    match outcome {
        PasteOutcome::Converted(table) => {
            assert!(
                table.contains("=1+1") && table.contains("=A1*2"),
                "{table:?}"
            );
        }
        other => panic!("expected a table: {other:?}"),
    }
}
