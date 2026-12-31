//! Acceptance tests for `editor-core` (task G0-6), written from the specification: REQ-ED-1, 2, 3,
//! 5, 6, 11, 12 and 13, the reveal rules R1 to R5 of 5.5 (AC-ED-3) and the display-map invariants
//! INV-ED-1 to INV-ED-5 (AC-ED-2).
//!
//! Everything starts from `new_editor`, which is `todo!()` until Gate 1 track A. These tests fail
//! until then and must pass unedited afterwards. They use no window and no GPU (INV-ARCH-1).
//!
//! Where the specification is silent, the expectation is an assumption marked `[A]` and recorded
//! in `docs/code_documentation/interfaces/editor-core.md`.

use regolith_markdown_editor_core::{
    Affinity, ClipboardPayload, DecorationKind, Editor, EditorError, EditorMode, FindQuery, Key,
    PasteMode, PasteOptions, PasteResult, Segment, WidgetKind, concealed_ranges, new_editor,
};
use regolith_markdown_testkit::rng::{DEFAULT_SEED, Rng};
use regolith_markdown_testkit::roundtrip::load_corpus;
use regolith_markdown_text_buffer::{EditDelta, Origin, Selection, Transaction};
use regolith_markdown_transforms::{Command, InlineFormat};

fn sel(anchor: usize, head: usize) -> Selection {
    Selection { anchor, head }
}

fn caret(at: usize) -> Selection {
    Selection::caret(at)
}

fn concealed(editor: &dyn Editor, len: usize) -> Vec<std::ops::Range<usize>> {
    let mut v = concealed_ranges(&editor.decorations(0..len));
    v.sort_by_key(|r| r.start);
    v
}

fn editor_with(text: &str, selection: Selection) -> Box<dyn Editor> {
    let mut e = new_editor(text);
    e.set_selections(vec![selection]);
    e
}

fn type_at(e: &mut dyn Editor, at: usize, text: &str) {
    e.apply(Transaction::single(at..at, text, caret(at), Origin::Typing))
        .expect("typing");
}

const BOLD: &str = "a **bold** b"; // the element is 2..10, its markers 2..4 and 8..10

// ---- REQ-ED-1, REQ-ED-2, REQ-ED-3: modes and the buffer as the source of truth ------------------

#[test]
fn req_ed_1_live_preview_is_the_default_mode() {
    assert_eq!(new_editor("text").mode(), EditorMode::LivePreview);
}

#[test]
fn req_ed_1_switching_modes_keeps_selection_and_undo_history() {
    let mut e = editor_with("hello world", sel(6, 11));
    e.execute(&Command::Format(InlineFormat::Bold))
        .expect("bold");
    let selection = e.selections().to_vec();
    let text = e.text();
    for mode in [
        EditorMode::Source,
        EditorMode::Reading,
        EditorMode::LivePreview,
    ] {
        e.set_mode(mode);
        assert_eq!(e.mode(), mode);
        assert_eq!(
            e.selections(),
            selection.as_slice(),
            "{mode:?}: selection kept"
        );
        assert_eq!(
            e.text(),
            text,
            "{mode:?}: switching never edits the text (REQ-ED-3)"
        );
    }
    e.undo().expect("history survives mode switches");
    assert_eq!(e.text(), "hello world");
}

#[test]
fn req_ed_1_source_mode_conceals_nothing_and_reading_mode_is_read_only() {
    let mut e = editor_with(BOLD, caret(0));
    assert!(
        !concealed(e.as_ref(), BOLD.len()).is_empty(),
        "live preview conceals the markers"
    );
    e.set_mode(EditorMode::Source);
    assert!(
        concealed(e.as_ref(), BOLD.len()).is_empty(),
        "source mode shows every byte"
    );
    e.set_mode(EditorMode::Reading);
    match e.apply(Transaction::single(0..0, "x", caret(0), Origin::Typing)) {
        Err(EditorError::ReadOnly) => {}
        other => panic!("reading mode must refuse edits, got {other:?}"),
    }
    assert_eq!(e.text(), BOLD);
}

#[test]
fn req_ed_2_the_text_is_exactly_what_was_opened() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let e = new_editor(text);
        assert_eq!(
            e.text(),
            text,
            "{}: opening and rendering never reserialize (INV-RT-1)",
            f.name
        );
    }
}

#[test]
fn req_ed_3_viewing_never_changes_the_text_or_the_version() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        .take(12)
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let mut e = new_editor(text);
        let version = e.version();
        for at in (0..=text.len())
            .step_by(7)
            .filter(|i| text.is_char_boundary(*i))
        {
            e.set_selections(vec![caret(at)]);
            let _ = e.decorations(0..text.len());
            let _ = e.display_map().line_count();
        }
        e.set_composition(true);
        e.set_composition(false);
        e.set_mode(EditorMode::Reading);
        e.set_mode(EditorMode::LivePreview);
        assert_eq!(
            e.version(),
            version,
            "{}: no reveal change advances the version (R5)",
            f.name
        );
        assert_eq!(e.text(), text, "{}", f.name);
    }
}

// ---- REQ-ED-5, AC-ED-3: reveal rules R1 to R5 ----------------------------------------------------

#[test]
fn req_ed_5_r1_markers_are_revealed_when_the_caret_is_inside_or_touching() {
    let markers = vec![2..4, 8..10];
    // (caret, markers are concealed)
    let cases = [
        (0, true),
        (1, true),
        (2, false),
        (3, false),
        (6, false),
        (9, false),
        (10, false),
        (11, true),
        (12, true),
    ];
    for (at, hidden) in cases {
        let e = editor_with(BOLD, caret(at));
        let expected: Vec<std::ops::Range<usize>> =
            if hidden { markers.clone() } else { Vec::new() };
        assert_eq!(concealed(e.as_ref(), BOLD.len()), expected, "caret at {at}");
    }
}

#[test]
fn req_ed_5_r1_a_ranged_selection_reveals_an_element_when_an_endpoint_is_in_it() {
    let e = editor_with(BOLD, sel(0, 6));
    assert!(
        concealed(e.as_ref(), BOLD.len()).is_empty(),
        "the head is inside the element"
    );
    let e = editor_with(BOLD, sel(4, 7));
    assert!(
        concealed(e.as_ref(), BOLD.len()).is_empty(),
        "both endpoints are inside"
    );
}

#[test]
fn req_ed_5_r1_select_all_reveals_only_the_elements_at_its_endpoints() {
    let text = "**a** and **b** and **c**"; // elements 0..5, 10..15, 20..25
    let e = editor_with(text, sel(0, text.len()));
    assert_eq!(
        concealed(e.as_ref(), text.len()),
        vec![10..12, 13..15],
        "only the middle element stays concealed"
    );
    let e = editor_with("a **bold** b", sel(0, 12));
    assert_eq!(
        concealed(e.as_ref(), 12),
        vec![2..4, 8..10],
        "an element not at an endpoint stays concealed"
    );
}

#[test]
fn req_ed_5_r2_block_markers_are_revealed_when_the_caret_is_on_their_line() {
    let text = "# Title\nbody";
    let on = editor_with(text, caret(3));
    assert!(
        concealed(on.as_ref(), text.len()).is_empty(),
        "the heading marker is visible on its own line"
    );
    let off = editor_with(text, caret(10));
    assert_eq!(
        concealed(off.as_ref(), text.len()),
        vec![0..2],
        "and hidden elsewhere"
    );
    let quote = "> quoted\nbody";
    assert!(concealed(editor_with(quote, caret(3)).as_ref(), quote.len()).is_empty());
    assert!(!concealed(editor_with(quote, caret(11)).as_ref(), quote.len()).is_empty());
}

#[test]
fn req_ed_5_r2_a_callout_section_reveals_its_marker_from_any_line() {
    let text = "> [!NOTE]\n> body\n\nafter";
    let after = text.find("after").unwrap();
    let outside = editor_with(text, caret(after));
    assert!(
        concealed(outside.as_ref(), text.len())
            .iter()
            .any(|r| r.start == 0),
        "outside the callout the `> ` marker is concealed"
    );
    let body = text.find("body").unwrap();
    let inside = editor_with(text, caret(body));
    assert!(
        !concealed(inside.as_ref(), text.len())
            .iter()
            .any(|r| r.start == 0),
        "a caret on any line of the callout section reveals its marker"
    );
}

#[test]
fn req_ed_5_r2_unrevealed_list_markers_show_a_glyph_and_task_boxes_become_widgets() {
    let text = "- item\n\nother";
    let off = editor_with(text, caret(10));
    let decorations = off.decorations(0..text.len());
    let glyph = decorations.iter().find(|d| {
        matches!(
            &d.kind,
            DecorationKind::Conceal {
                substitution: Some(_)
            }
        ) && d.range.start == 0
    });
    assert!(
        glyph.is_some(),
        "the bullet is replaced by a glyph: {decorations:?}"
    );
    let on = editor_with(text, caret(3));
    assert!(
        !on.decorations(0..text.len())
            .iter()
            .any(|d| matches!(d.kind, DecorationKind::Conceal { .. }) && d.range.start == 0),
        "the marker is visible on its own line"
    );

    let task = "- [x] done\n\nother";
    let off = editor_with(task, caret(14));
    assert!(
        off.decorations(0..task.len())
            .iter()
            .any(|d| d.range == (2..5)
                && d.kind == DecorationKind::InlineWidget(WidgetKind::Checkbox { checked: true })),
        "the box is a checked checkbox widget when the caret is elsewhere"
    );
    let on = editor_with(task, caret(7));
    assert!(
        !on.decorations(0..task.len()).iter().any(|d| matches!(
            d.kind,
            DecorationKind::InlineWidget(WidgetKind::Checkbox { .. })
        )),
        "and source when the caret is on the line"
    );
}

#[test]
fn req_ed_5_r3_block_widgets_show_output_outside_and_source_inside() {
    let cases: [(&str, &str, WidgetKind); 4] = [
        (
            "text\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nafter",
            "| a",
            WidgetKind::Table,
        ),
        ("text\n\n$$\nx^2\n$$\n\nafter", "$$\nx^2", WidgetKind::Math),
        (
            "text\n\n```mermaid\ngraph TD\n  A-->B\n```\n\nafter",
            "```mermaid",
            WidgetKind::Mermaid,
        ),
        ("text\n\n![[pic.png]]\n\nafter", "![[pic", WidgetKind::Image),
    ];
    for (text, anchor, kind) in cases {
        let at = text.find(anchor).expect("the widget's source starts here");
        let outside = editor_with(text, caret(0));
        let has_widget = |e: &dyn Editor| {
            e.decorations(0..text.len())
                .iter()
                .any(|d| d.kind == DecorationKind::BlockWidget(kind.clone()))
        };
        assert!(
            has_widget(outside.as_ref()),
            "{kind:?}: rendered while the caret is outside"
        );
        let inside = editor_with(text, caret(at + 1));
        assert!(
            !has_widget(inside.as_ref()),
            "{kind:?}: swapped to source when the caret enters"
        );
        let back = editor_with(text, caret(text.len()));
        assert!(
            has_widget(back.as_ref()),
            "{kind:?}: snaps back when the caret leaves"
        );
    }
}

#[test]
fn req_ed_5_r4_reveal_state_is_frozen_while_composing() {
    let mut e = editor_with(BOLD, caret(0));
    e.set_composition(true);
    e.set_selections(vec![caret(6)]);
    assert_eq!(
        concealed(e.as_ref(), BOLD.len()),
        vec![2..4, 8..10],
        "moving into the element during composition does not reveal it"
    );
    e.set_composition(false);
    assert!(
        concealed(e.as_ref(), BOLD.len()).is_empty(),
        "when composition ends the state follows the caret"
    );

    let mut e = editor_with(BOLD, caret(6));
    e.set_composition(true);
    e.set_selections(vec![caret(0)]);
    assert!(
        concealed(e.as_ref(), BOLD.len()).is_empty(),
        "leaving during composition does not conceal it"
    );
    e.set_composition(false);
    assert_eq!(concealed(e.as_ref(), BOLD.len()), vec![2..4, 8..10]);
}

#[test]
fn req_ed_5_r5_reveal_never_changes_the_buffer() {
    let mut e = new_editor(BOLD);
    let version = e.version();
    for at in 0..=BOLD.len() {
        e.set_selections(vec![caret(at)]);
    }
    assert_eq!((e.version(), e.text()), (version, BOLD.to_string()));
    assert!(e.undo().is_none(), "revealing is not an undoable edit");
}

// ---- REQ-ED-6: a widget edit changes exactly the intended bytes ----------------------------------

#[test]
fn req_ed_6_toggling_a_task_replaces_exactly_the_status_character() {
    let mut e = editor_with("- [ ] a\n", caret(0));
    let applied = e.toggle_task(2).expect("toggle");
    assert_eq!(e.text(), "- [x] a\n");
    assert_eq!(
        applied.deltas,
        vec![EditDelta {
            range: 3..4,
            new_len: 1
        }],
        "one byte replaced, nothing else touched"
    );
    e.toggle_task(2).expect("toggle back");
    assert_eq!(e.text(), "- [ ] a\n");
    match e.toggle_task(0) {
        Err(EditorError::NotAWidget) => {}
        other => panic!("offset 0 is not a task box: {other:?}"),
    }
    assert_eq!(e.text(), "- [ ] a\n");
}

#[test]
fn req_ed_6_a_toggle_is_one_undo_step() {
    let mut e = editor_with("- [ ] a\n", caret(0));
    e.toggle_task(2).expect("toggle");
    e.undo().expect("undo");
    assert_eq!(e.text(), "- [ ] a\n");
    assert!(e.undo().is_none(), "the toggle was a single step");
}

// ---- REQ-ED-11: undo and redo ----------------------------------------------------------------------

#[test]
fn req_ed_11_typing_coalesces_by_word() {
    let mut e = new_editor("");
    for (i, ch) in "ab cd".chars().enumerate() {
        type_at(e.as_mut(), i, &ch.to_string());
    }
    e.undo().expect("undo");
    assert_eq!(e.text(), "ab ");
    e.undo().expect("undo");
    assert_eq!(e.text(), "");
}

#[test]
fn req_ed_11_a_formatting_command_is_one_step_and_undo_restores_the_selection() {
    let mut e = editor_with("hello world", sel(0, 5));
    e.execute(&Command::Format(InlineFormat::Bold))
        .expect("bold");
    assert_eq!(e.text(), "**hello** world");
    e.undo().expect("undo");
    assert_eq!(e.text(), "hello world");
    assert_eq!(
        e.selections(),
        [sel(0, 5)],
        "the selection from before the command comes back"
    );
    e.redo().expect("redo");
    assert_eq!(e.text(), "**hello** world");
    assert_eq!(e.selections(), [sel(2, 7)]);
}

// ---- REQ-ED-12: find and replace -------------------------------------------------------------------

fn query(pattern: &str, regex: bool, case_sensitive: bool, whole_word: bool) -> FindQuery {
    FindQuery {
        pattern: pattern.to_string(),
        regex,
        case_sensitive,
        whole_word,
    }
}

#[test]
fn req_ed_12_find_honours_case_whole_word_and_regex() {
    let e = new_editor("Foo foo FOO food");
    assert_eq!(
        e.find(&query("foo", false, false, false)).expect("find"),
        vec![0..3, 4..7, 8..11, 12..15]
    );
    assert_eq!(
        e.find(&query("foo", false, true, false)).expect("find"),
        vec![4..7, 12..15]
    );
    assert_eq!(
        e.find(&query("foo", false, false, true)).expect("find"),
        vec![0..3, 4..7, 8..11]
    );
    assert_eq!(
        e.find(&query("fo+", true, true, false)).expect("find"),
        vec![4..7, 12..15]
    );
    match e.find(&query("(", true, false, false)) {
        Err(EditorError::BadQuery(_)) => {}
        other => panic!("an invalid regular expression is a BadQuery: {other:?}"),
    }
}

#[test]
fn req_ed_12_find_accepts_inline_flag_and_folds_unicode_without_losing_offsets() {
    // D358: a pattern that already starts with (?i) must not get a second prefix.
    let e = new_editor("Foo foo");
    assert_eq!(
        e.find(&query("(?i)foo", true, false, false)).expect("find"),
        vec![0..3, 4..7]
    );
    // A character whose lowercase expands (İ) must not force ASCII folding for the rest
    // of the document, and matches map back to the original byte offsets.
    let e = new_editor("İstanbul and CAFÉ");
    assert_eq!(
        e.find(&query("café", false, false, false)).expect("find"),
        vec![14..19]
    );
    assert_eq!(
        e.find(&query("i\u{307}stanbul", false, false, false))
            .expect("find"),
        vec![0..9]
    );
}

#[test]
fn req_ed_12_replace_all_is_one_undo_step() {
    let mut e = new_editor("foo foo foo");
    e.replace_all(&query("foo", false, true, false), "bar")
        .expect("replace");
    assert_eq!(e.text(), "bar bar bar");
    e.undo().expect("undo");
    assert_eq!(e.text(), "foo foo foo");
    assert!(e.undo().is_none(), "all replacements were one step");
}

// ---- REQ-ED-13: folds are state, never text --------------------------------------------------------

/// Replaces the byte-range fold test deleted in D7. Fold state is now keyed by heading/callout
/// line and kept beside the note in `state.toml` (workspace `req_ed_13_…` covers that storage and
/// the legacy `folds =` key); editor-core carries no fold input at all, so no stale byte range can
/// conceal text. What stays pinned here is the editor-core half of the requirement: no `Fold`
/// decoration is ever produced, and folding's absence never touches the text, the version or undo.
#[test]
fn req_ed_13_no_byte_range_fold_conceals_text_and_folds_are_not_in_the_note() {
    let text = "# One\nbody\n\n# Two\nmore\n";
    let mut e = new_editor(text);
    let version = e.version();
    assert!(
        e.decorations(0..text.len())
            .iter()
            .all(|d| d.kind != DecorationKind::Fold),
        "no byte-range fold conceals anything"
    );
    assert_eq!(e.text(), text, "fold state is not written into the note");
    assert_eq!(e.version(), version, "decorating is not an edit");
    assert!(e.undo().is_none(), "nothing fold-like is an undoable edit");
    // An edit above where a fold would have sat cannot resurrect concealment either.
    type_at(&mut *e, 0, "x");
    assert!(
        e.decorations(0..e.text().len())
            .iter()
            .all(|d| d.kind != DecorationKind::Fold),
        "an edit cannot bring a stale fold back"
    );
}

// ---- INV-ED-1 to INV-ED-5 on the corpus ----------------------------------------------------------

#[test]
fn req_ed_15_caret_valid_offsets_round_trip_through_the_display() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        for caret_at in [0, text.len() / 2, text.len()] {
            let mut e = new_editor(text);
            let at = (0..=caret_at)
                .rev()
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(0);
            e.set_selections(vec![caret(at)]);
            let map = e.display_map();
            for x in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
                if map.is_caret_valid(x) {
                    for affinity in [Affinity::Upstream, Affinity::Downstream] {
                        assert_eq!(
                            map.display_to_src(map.src_to_display(x, affinity)),
                            x,
                            "{}: offset {x} with {affinity:?}",
                            f.name
                        );
                    }
                } else {
                    for affinity in [Affinity::Upstream, Affinity::Downstream] {
                        let snapped = map.snap_to_caret_valid(x, affinity);
                        assert!(
                            map.is_caret_valid(snapped),
                            "{}: {x} snaps to a caret-valid offset",
                            f.name
                        );
                    }
                }
            }
        }
    }
}

// INV-ED-2: a caret may not rest strictly inside a concealed range (`is_caret_valid`); INV-ED-1: such an offset snaps
// to an edge by affinity.
#[test]
fn req_ed_16_offsets_inside_a_concealed_range_snap_to_its_edges_by_affinity() {
    let e = editor_with(BOLD, caret(0)); // the markers 2..4 and 8..10 are concealed
    let map = e.display_map();
    assert!(!map.is_caret_valid(3), "inside a concealed marker");
    assert_eq!(map.snap_to_caret_valid(3, Affinity::Upstream), 2);
    assert_eq!(map.snap_to_caret_valid(3, Affinity::Downstream), 4);
    assert!(
        map.is_caret_valid(2) && map.is_caret_valid(4),
        "the edges of a concealed range are valid"
    );
}

// INV-ED-3: copying a selection yields exactly the buffer bytes between its endpoints.
#[test]
fn req_ed_17_copy_yields_exactly_the_buffer_bytes() {
    let files = load_corpus().expect("read the F6 corpus");
    let mut rng = Rng::derive(DEFAULT_SEED, "inv-ed-3");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok() && !f.bytes.is_empty())
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let e = new_editor(text);
        for _ in 0..40 {
            let a = (0..=rng.index(text.len() + 1))
                .rev()
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(0);
            let b = (0..=rng.index(text.len() + 1))
                .rev()
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(0);
            assert_eq!(
                e.copy(sel(a, b)),
                text[a.min(b)..a.max(b)],
                "{}: copy {a}..{b}",
                f.name
            );
        }
    }
}

#[test]
fn req_ed_18_decorations_and_display_map_depend_only_on_their_inputs() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        .take(15)
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let at = (0..=text.len() / 2)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        let fresh = editor_with(text, caret(at));
        // Reach the same state by a different route: move around, switch mode, come back.
        let mut wandered = new_editor(text);
        wandered.set_selections(vec![caret(text.len())]);
        wandered.set_mode(EditorMode::Source);
        wandered.set_selections(vec![caret(0)]);
        wandered.set_mode(EditorMode::LivePreview);
        wandered.set_selections(vec![caret(at)]);
        assert_eq!(
            fresh.decorations(0..text.len()),
            wandered.decorations(0..text.len()),
            "{}: decorations",
            f.name
        );
        assert_eq!(
            fresh.decorations(0..text.len()),
            fresh.decorations(0..text.len()),
            "{}: repeated calls",
            f.name
        );
        let (a, b) = (fresh.display_map(), wandered.display_map());
        assert_eq!(a.line_count(), b.line_count(), "{}", f.name);
        for i in 0..a.line_count() {
            assert_eq!(a.line(i), b.line(i), "{}: display line {i}", f.name);
        }
    }
}

// INV-ED-4: the display lines tile the source without gaps.
#[test]
fn req_ed_19_display_lines_tile_the_source_without_gaps() {
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        .take(15)
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let e = editor_with(text, caret(0));
        let map = e.display_map();
        for i in 0..map.line_count() {
            let line = map.line(i);
            let mut at = line.src_range.start;
            for segment in &line.segments {
                let range = match segment {
                    Segment::Text { src_range, .. }
                    | Segment::Substitution { src_range, .. }
                    | Segment::InlineBox { src_range, .. }
                    | Segment::Concealed { src_range }
                    | Segment::BlockSlot { src_range, .. } => src_range,
                };
                assert_eq!(
                    range.start, at,
                    "{}: display line {i} has a gap or overlap",
                    f.name
                );
                at = range.end;
            }
            assert_eq!(
                at, line.src_range.end,
                "{}: display line {i} segments cover its source",
                f.name
            );
        }
    }
}

// ---- 5.9: smart typing and paste (REQ-XLS-3) -----------------------------------------------------

/// A header row, a delimiter row (`---`, `:--`, `--:` or `:-:` cells) and body rows, all in pipes.
fn is_pipe_table(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    lines.len() >= 3
        && lines.iter().all(|l| l.starts_with('|') && l.ends_with('|'))
        && lines[1].chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn plain_payload(text: &str) -> ClipboardPayload {
    ClipboardPayload {
        plain: Some(text.to_string()),
        html: None,
    }
}

#[test]
fn req_xls_3_the_plain_paste_shortcut_always_bypasses_conversion() {
    let tsv = "a\tb\n1\t2";
    let options = PasteOptions::default();
    let mut smart = editor_with("", caret(0));
    let done = smart
        .paste(&plain_payload(tsv), PasteMode::Smart, &options)
        .expect("smart paste");
    assert!(matches!(done, PasteResult::Done(_)));
    assert!(
        is_pipe_table(&smart.text()),
        "spreadsheet text becomes a table: {:?}",
        smart.text()
    );
    let mut plain = editor_with("", caret(0));
    plain
        .paste(&plain_payload(tsv), PasteMode::Plain, &options)
        .expect("plain paste");
    assert_eq!(
        plain.text(),
        tsv,
        "the plain-paste shortcut inserts the text untouched"
    );
    // A URL over a selection: smart makes a link, plain replaces the selection.
    let url = plain_payload("https://example.com");
    let mut e = editor_with("see text here", sel(4, 8));
    e.paste(&url, PasteMode::Smart, &options)
        .expect("smart paste");
    assert!(
        e.text().contains("](https://example.com)"),
        "got {:?}",
        e.text()
    );
    let mut e = editor_with("see text here", sel(4, 8));
    e.paste(&url, PasteMode::Plain, &options)
        .expect("plain paste");
    assert_eq!(e.text(), "see https://example.com here");
}

#[test]
fn req_xls_3_a_paste_is_one_undo_step_and_large_ones_ask_first() {
    let options = PasteOptions {
        confirm_above_cells: 2,
        ..PasteOptions::default()
    };
    let tsv = plain_payload("a\tb\n1\t2");
    let mut e = editor_with("start ", caret(6));
    let asked = e.paste(&tsv, PasteMode::Smart, &options).expect("paste");
    assert_eq!(asked, PasteResult::NeedsConfirmation { cells: 4 });
    assert_eq!(e.text(), "start ", "asking changes nothing");
    let done = e
        .paste(&tsv, PasteMode::SmartConfirmed, &options)
        .expect("confirmed");
    assert!(matches!(done, PasteResult::Done(_)));
    // The table goes in where the caret was, after the text already on the line.
    let pasted = e.text();
    let table = pasted.strip_prefix("start ").unwrap_or(&pasted);
    assert!(is_pipe_table(table), "got {pasted:?}");
    e.undo().expect("one step");
    assert_eq!(e.text(), "start ", "the whole conversion is one undo step");
    let nothing = e
        .paste(&ClipboardPayload::default(), PasteMode::Plain, &options)
        .expect("paste");
    assert_eq!(nothing, PasteResult::NothingToPaste);
    e.set_mode(EditorMode::Reading);
    assert_eq!(
        e.paste(&tsv, PasteMode::Plain, &options),
        Err(EditorError::ReadOnly)
    );
}

#[test]
fn req_cmd_3_smart_keys_are_one_undo_step_and_off_while_composing() {
    let mut e = editor_with("- a", caret(3));
    let applied = e.type_key(Key::Enter).expect("enter");
    assert!(applied.is_some());
    assert_eq!(e.text(), "- a\n- ");
    assert_eq!(e.selections()[0], caret(6));
    assert!(
        e.type_key(Key::Char('x')).expect("char").is_none(),
        "no smart meaning: caller inserts"
    );
    assert_eq!(e.text(), "- a\n- ");
    e.undo().expect("undo");
    assert_eq!(e.text(), "- a", "continuing a list is one undo step");
    e.set_selections(vec![caret(3)]);
    e.set_composition(true);
    assert!(e.type_key(Key::Enter).expect("enter").is_none());
    assert_eq!(
        e.text(),
        "- a",
        "R4: smart typing is off during composition"
    );
    e.set_composition(false);
    e.set_mode(EditorMode::Reading);
    assert_eq!(e.type_key(Key::Enter), Err(EditorError::ReadOnly));
}

// ---- REQ-TOC-2: `[TOC]` is a live table of contents, never generated text ----------------------------

#[test]
fn req_toc_2_a_toc_line_is_a_widget_outside_and_source_inside_and_the_text_never_changes() {
    let text = "# A\n\n[TOC]\n\n## B\n\nbody\n";
    let at = text.find("[TOC]").expect("the line");
    let toc = |e: &dyn Editor| {
        e.decorations(0..text.len())
            .iter()
            .filter(|d| d.kind == DecorationKind::BlockWidget(WidgetKind::Toc))
            .map(|d| d.range.clone())
            .collect::<Vec<_>>()
    };
    let outside = editor_with(text, caret(0));
    assert_eq!(
        toc(outside.as_ref()),
        vec![at..at + 5],
        "drawn while the caret is elsewhere"
    );
    assert_eq!(outside.text(), text, "drawing it generates no text");
    let inside = editor_with(text, caret(at + 2));
    assert!(
        toc(inside.as_ref()).is_empty(),
        "the source shows while the caret is in the line"
    );
    // Not inside code, and not when other text shares the paragraph.
    let fenced = "```\n[TOC]\n```\n";
    assert!(toc(editor_with(fenced, caret(fenced.len())).as_ref()).is_empty());
    let mixed = "see [TOC] here\n";
    assert!(toc(editor_with(mixed, caret(mixed.len())).as_ref()).is_empty());
}

// ---- REQ-ED-14: the benchmark (run by the owner; thresholds are the budgets of 7.5) --------------------

#[test]
fn req_ed_14_a_5_mb_note_opens_and_edits_within_budget() {
    use std::time::Instant;
    // A benchmark, not a unit test: it measures only when asked, because debug builds are many times
    // slower than the budgets assume. Run it with
    //   REGOLITH_BENCH=1 cargo test --release -p regolith-markdown-editor-core req_ed_14 -- --nocapture
    if std::env::var_os("REGOLITH_BENCH").is_none() {
        println!("REQ-ED-14 benchmark skipped: set REGOLITH_BENCH=1 and run in release mode");
        return;
    }
    let note = regolith_markdown_testkit::notes::f3(DEFAULT_SEED);
    let lines = note.text.lines().count();
    let bytes = note.text.len();

    let t = Instant::now();
    let mut e = new_editor(&note.text);
    let open_ms = t.elapsed().as_secs_f64() * 1000.0;

    // Edit in the middle, 300 single-character edits, timing each one together with the decorations of
    // a screenful around the caret: what a keystroke costs before the toolkit paints.
    let mid = note.text[..bytes / 2].rfind('\n').map_or(0, |i| i + 1);
    let mut samples: Vec<f64> = Vec::with_capacity(300);
    for at in mid..mid + 300 {
        let t = Instant::now();
        e.apply(Transaction::single(
            at..at,
            "x",
            caret(at + 1),
            Origin::Typing,
        ))
        .expect("typing");
        let view_end = (at + 4000).min(e.text().len());
        let _ = e.decorations(at.saturating_sub(2000)..view_end);
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
    let p99 = samples[(samples.len() * 99) / 100];
    println!(
        "REQ-ED-14: {bytes} bytes, {lines} lines; open {open_ms:.1} ms; edit p50 {:.2} ms, p99 {p99:.2} ms",
        samples[samples.len() / 2]
    );
    // The budgets of 7.5 come from the table in app-model (REQ-ED-9). The table gives them for a 1 MB note. This
    // benchmark runs on the 5 MB note, so the opening budget scales with size: 300 ms per MB. That scaling is an
    // assumption [A], not a number the specification gives, and it is named here so that it can be changed.
    let open_limit = regolith_markdown_app_model::budget("open_note_1mb")
        .expect("the 1 MB budget is in the table")
        .limit
        * (bytes as f64 / 1_000_000.0).max(1.0);
    let edit_limit = regolith_markdown_app_model::budget("key_latency_p99_1mb")
        .expect("the keystroke budget is in the table")
        .limit;
    assert!(
        open_ms <= open_limit,
        "opening {bytes} bytes took {open_ms:.1} ms; the budget at this size is {open_limit:.0} ms"
    );
    assert!(
        p99 <= edit_limit,
        "edit p99 {p99:.2} ms; the budget is {edit_limit:.0} ms"
    );
}

// ---- REQ-BLK-2: a registered block is drawn in place of its fence, and its source shows when the selection is in it

#[test]
fn req_blk_2_a_block_is_a_widget_outside_and_source_inside_and_the_text_never_changes() {
    let text = "# T\n\n```rg-chart\ntype: bar\nseries:\n  - values: [1]\n```\n\n> ```rg-query\n> from: notes\n> ```\n\n```html\n<b>x</b>\n```\n\n```rg-widget\nx\n```\n\n```mermaid\ngraph TD\n```\n";
    let blocks = |e: &dyn Editor| {
        e.decorations(0..text.len())
            .iter()
            .filter_map(|d| match &d.kind {
                DecorationKind::BlockWidget(WidgetKind::Block(k)) => Some((*k, d.range.clone())),
                DecorationKind::BlockWidget(WidgetKind::Mermaid) => {
                    Some(("mermaid", d.range.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let outside = editor_with(text, caret(0));
    let kinds: Vec<&str> = blocks(outside.as_ref()).iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        vec!["rg-chart", "rg-query", "mermaid"],
        "html, rg-widget and plain code stay code"
    );
    assert_eq!(outside.text(), text, "drawing a block changes no text");
    // A caret inside the first fence shows its source and only its source.
    let at = text.find("type: bar").expect("inside the fence");
    let inside = editor_with(text, caret(at + 2));
    let kinds: Vec<&str> = blocks(inside.as_ref()).iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, vec!["rg-query", "mermaid"]);
    assert_eq!(inside.text(), text);
    // A selection whose end is in the block also reveals it; one that only passes by does not.
    let range = editor_with(
        text,
        Selection {
            anchor: 0,
            head: at + 1,
        },
    );
    assert!(!blocks(range.as_ref()).iter().any(|(k, _)| *k == "rg-chart"));
    let before = editor_with(text, Selection { anchor: 0, head: 2 });
    assert!(
        blocks(before.as_ref())
            .iter()
            .any(|(k, _)| *k == "rg-chart")
    );
}

#[test]
fn req_ed_14_virtualized_decorations_match_the_full_set() {
    // For any view, the decorations computed for it are exactly the full set's decorations that overlap it.
    // That is what lets a keystroke decorate only what is on screen.
    let text = "# Title\n\nSome **bold** and *em* text with [a link](https://e.x).\n\n- item one\n- item two\n\n\
```rust\nfn x() {}\n```\n\n[[Other note]] end\n\n> quoted line\n";
    let e = new_editor(text);
    let full = e.decorations(0..text.len());
    assert!(!full.is_empty(), "the sample has decorations to compare");
    for start in (0..text.len()).step_by(7) {
        for len in [1usize, 5, 20, 60] {
            let r = start..(start + len).min(text.len());
            let expected: Vec<_> = full
                .iter()
                .filter(|d| d.range.start < r.end && d.range.end > r.start)
                .cloned()
                .collect();
            assert_eq!(e.decorations(r.clone()), expected, "view {r:?}");
        }
    }
}
