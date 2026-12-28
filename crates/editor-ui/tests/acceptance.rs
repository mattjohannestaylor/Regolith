//! Acceptance tests for `editor-ui` (task G0-6), written from the specification: REQ-ED-4, REQ-ED-7,
//! REQ-ED-8 and REQ-ED-10, the parts that do not need a window.
//!
//! The tests drive a real `editor-core` editor (so they also fail on its `todo!()`s until Gate 1
//! tracks A and B13) and use a fake spelling service. Each calls an `editor-ui` entry point first.
//! Painting, real IME and screen-reader plumbing, bidirectional shaping, emoji and CJK rendering,
//! and the performance budgets (REQ-ED-9) need the toolkit and stay pending
//! (`acceptance_pending.rs`). `[A]` marks expectations where the specification is silent; they are
//! listed in `docs/code_documentation/interfaces/editor-ui.md`.

use std::ops::Range;

use regolith_markdown_editor_core::{EditorMode, MarkStyle, Selection, new_editor};
use regolith_markdown_editor_ui::{
    AccessPosition, AccessRole, FontRole, SpellChecker, access_tree, editor_font_role,
    new_ime_session, spell_issues,
};

// ---- REQ-ED-8: the accessibility tree --------------------------------------------------------------------

const DOC: &str = "# Title\n\nPlain *em* text";

fn pos(line: usize, character: usize) -> AccessPosition {
    AccessPosition { line, character }
}

#[test]
fn req_ed_8_the_screen_reader_reads_what_is_shown_with_roles() {
    let mut editor = new_editor(DOC);
    editor.set_mode(EditorMode::LivePreview);
    editor.set_selections(vec![Selection::caret(8)]); // the empty line: no markers are revealed
    let tree = access_tree(&*editor);
    assert_eq!(
        tree.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        vec!["Title", "", "Plain em text"],
        "markers are not read out"
    );
    assert_eq!(
        tree.lines.iter().map(|l| l.role).collect::<Vec<_>>(),
        vec![
            AccessRole::Heading(1),
            AccessRole::Paragraph,
            AccessRole::Paragraph
        ]
    );
    assert_eq!(
        tree.lines[0].src_range,
        0..7,
        "each line knows its source bytes"
    );
    assert_eq!(tree.caret, Some(pos(1, 0)));
    assert_eq!(
        tree.selection, None,
        "no selection while the caret is a point"
    );
    assert!(!tree.read_only);
}

#[test]
fn req_ed_8_source_mode_reads_the_markers_and_reading_mode_is_read_only() {
    let mut editor = new_editor(DOC);
    editor.set_mode(EditorMode::Source);
    let tree = access_tree(&*editor);
    assert_eq!(
        tree.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        vec!["# Title", "", "Plain *em* text"]
    );
    editor.set_mode(EditorMode::Reading);
    assert!(
        access_tree(&*editor).read_only,
        "the screen reader is told it cannot edit"
    );
}

#[test]
fn req_ed_8_caret_and_selection_are_reported_in_characters_of_the_shown_text() {
    let mut editor = new_editor("h\u{e9}llo w\u{f6}rld\nsecond");
    editor.set_mode(EditorMode::Source);
    editor.set_selections(vec![Selection::caret(3)]); // after h and the two-byte e-acute
    assert_eq!(
        access_tree(&*editor).caret,
        Some(pos(0, 2)),
        "characters, not bytes"
    );
    editor.set_selections(vec![Selection { anchor: 1, head: 8 }]); // from the e-acute to just before the o-umlaut
    let tree = access_tree(&*editor);
    assert_eq!(tree.selection, Some((pos(0, 1), pos(0, 7))));
    assert_eq!(
        tree.caret,
        Some(pos(0, 7)),
        "the caret is the head of the selection"
    );
    let second = "h\u{e9}llo w\u{f6}rld\n".len();
    editor.set_selections(vec![Selection::caret(second + 3)]);
    assert_eq!(access_tree(&*editor).caret, Some(pos(1, 3)));
}

// ---- REQ-ED-7: IME composition -----------------------------------------------------------------------------

#[test]
fn req_ed_7_a_preedit_is_not_in_the_buffer_and_a_commit_is_one_undo_step() {
    let mut editor = new_editor("ab");
    editor.set_selections(vec![Selection::caret(1)]);
    let version = editor.version();
    let mut ime = new_ime_session();
    assert!(!ime.is_composing());
    ime.set_preedit(&mut *editor, "\u{306b}\u{307b}");
    assert!(ime.is_composing());
    assert_eq!(ime.preedit(), Some("\u{306b}\u{307b}"));
    assert_eq!(
        (editor.text(), editor.version(), editor.is_dirty()),
        ("ab".to_string(), version, false),
        "composing is not editing"
    );
    ime.set_preedit(&mut *editor, "\u{306b}\u{307b}\u{3093}");
    assert_eq!(editor.text(), "ab");
    ime.commit(&mut *editor, "\u{65e5}\u{672c}")
        .expect("commit");
    assert!(!ime.is_composing() && ime.preedit().is_none());
    assert_eq!(editor.text(), "a\u{65e5}\u{672c}b");
    assert!(editor.is_dirty());
    assert_eq!(
        editor.selections(),
        &[Selection::caret(1 + 6)],
        "the caret is after the committed text (two three-byte characters)"
    );
    assert!(editor.undo().is_some());
    assert_eq!(editor.text(), "ab", "one undo removes the whole commit");
    assert!(
        editor.undo().is_none(),
        "and the preedit left nothing behind in the history"
    );
}

#[test]
fn req_ed_7_a_commit_replaces_the_selection_and_needs_no_preedit() {
    let mut editor = new_editor("abcd");
    editor.set_selections(vec![Selection { anchor: 1, head: 3 }]);
    let mut ime = new_ime_session();
    ime.commit(&mut *editor, "X").expect("commit");
    assert_eq!(editor.text(), "aXd");
    assert_eq!(editor.selections(), &[Selection::caret(2)]);
}

#[test]
fn req_ed_7_cancelling_leaves_the_text_version_and_history_untouched() {
    let mut editor = new_editor("ab");
    editor.set_selections(vec![Selection::caret(2)]);
    editor
        .apply(regolith_markdown_editor_core::Transaction::single(
            2..2,
            "c",
            Selection::caret(2),
            regolith_markdown_editor_core::Origin::Command,
        ))
        .expect("an edit before");
    let (text, version) = (editor.text(), editor.version());
    let mut ime = new_ime_session();
    ime.set_preedit(&mut *editor, "\u{4e2d}");
    ime.cancel(&mut *editor);
    assert!(!ime.is_composing());
    assert_eq!((editor.text(), editor.version()), (text, version));
    assert!(
        editor.undo().is_some() && editor.text() == "ab",
        "the earlier edit is still the last undo step"
    );
    let mut ime = new_ime_session();
    ime.set_preedit(&mut *editor, "x");
    ime.set_preedit(&mut *editor, "");
    assert!(
        !ime.is_composing(),
        "an empty preedit ends the composition [A]"
    );
}

// ---- REQ-ED-10: spell-check --------------------------------------------------------------------------------------

/// Flags every whole-word "teh".
struct Teh;

impl SpellChecker for Teh {
    fn misspellings(&self, text: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    if &text[s..i] == "teh" {
                        out.push(s..i);
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    }
}

#[test]
fn req_ed_10_code_urls_and_link_destinations_are_not_checked_but_link_text_is() {
    let editor = new_editor("teh `teh` [teh](http://teh.example/) teh\n\n```\nteh\n```\n");
    let issues = spell_issues(&*editor, &Teh);
    assert_eq!(
        issues,
        vec![0..3, 11..14, 37..40],
        "prose and link text only, as ranges into the source"
    );
}

#[test]
fn req_ed_10_frontmatter_math_and_wikilink_targets_are_skipped() {
    let editor = new_editor("---\ntitle: teh\n---\nteh [[teh|teh]] $teh$\n");
    let issues = spell_issues(&*editor, &Teh);
    let body = "---\ntitle: teh\n---\n".len();
    assert_eq!(
        issues,
        vec![body..body + 3, body + 10..body + 13],
        "[A] the body word and the wikilink alias; not the property, the target or the math"
    );
}

#[test]
fn req_ed_10_a_clean_document_has_no_issues() {
    let editor = new_editor("All the words here are right.\n");
    assert!(spell_issues(&*editor, &Teh).is_empty());
}

// ---- REQ-ED-4: fonts ----------------------------------------------------------------------------------------------

#[test]
fn req_ed_4_code_is_monospace_and_prose_is_proportional() {
    assert_eq!(editor_font_role(&MarkStyle::default()), FontRole::Prose);
    assert_eq!(
        editor_font_role(&MarkStyle {
            code: true,
            ..MarkStyle::default()
        }),
        FontRole::Code
    );
    assert_eq!(
        editor_font_role(&MarkStyle {
            bold: true,
            italic: true,
            ..MarkStyle::default()
        }),
        FontRole::Prose,
        "emphasis does not change the family"
    );
}

// ---- D123: what the editor hands to the screen reader --------------------------------------------------

#[cfg(feature = "window")]
#[test]
fn req_ed_8_the_engine_is_handed_the_shown_lines_and_the_selection_as_plain_positions() {
    use regolith_markdown_editor_ui::access_text;
    let mut editor = new_editor(DOC);
    editor.set_mode(EditorMode::LivePreview);
    editor.set_selections(vec![Selection::caret(8)]);
    let text = access_text(&*editor);
    assert_eq!(
        text.lines,
        vec![
            "Title".to_string(),
            String::new(),
            "Plain em text".to_string()
        ]
    );
    assert_eq!(
        (text.anchor, text.focus),
        (Some((1, 0)), Some((1, 0))),
        "a caret is both ends"
    );
    assert!(!text.read_only);
    editor.set_mode(EditorMode::Source);
    editor.set_selections(vec![Selection { anchor: 2, head: 5 }]);
    let text = access_text(&*editor);
    assert_eq!(
        (text.anchor, text.focus),
        (Some((0, 2)), Some((0, 5))),
        "a selection runs from its start to its end"
    );
    editor.set_mode(EditorMode::Reading);
    assert!(
        access_text(&*editor).read_only,
        "Reading mode says the note cannot be changed"
    );
}

// ---- REQ-ED-9: measurement only, no budget (D152, D176) ----------------------------------------------------------

#[test]
fn req_ed_9_access_tree_and_spell_throughput_is_measured_without_a_budget() {
    use std::time::Instant;

    let text = (0..200)
        .map(|i| format!("# Heading {i}\n\nPlain *em* text with teh and words.\n"))
        .collect::<String>();
    let mut editor = new_editor(&text);
    editor.set_mode(EditorMode::LivePreview);

    const ROUNDS: u32 = 50;
    let mut first_len: Option<usize> = None;
    let mut lines = 0usize;
    let mut issues = 0usize;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        let tree = access_tree(&*editor);
        match first_len {
            None => first_len = Some(tree.lines.len()),
            Some(n) => assert_eq!(tree.lines.len(), n, "the same note gives the same tree"),
        }
        lines += tree.lines.len();
        issues += spell_issues(&*editor, &Teh).len();
    }
    let elapsed = start.elapsed();
    let rounds_per_s = f64::from(ROUNDS) / elapsed.as_secs_f64();
    println!(
        "REQ-ED-9 measured: {ROUNDS} access_tree+spell rounds over {} bytes, {lines} tree lines, {issues} spell issues in {:.3}s ({rounds_per_s:.0} rounds/s); no threshold is asserted",
        text.len(),
        elapsed.as_secs_f64()
    );
    assert!(first_len.unwrap_or(0) > 0 && lines == ROUNDS as usize * first_len.unwrap());
    assert!(elapsed.as_nanos() > 0 && issues > 0);
    assert!(rounds_per_s.is_finite() && rounds_per_s > 0.0);
}
