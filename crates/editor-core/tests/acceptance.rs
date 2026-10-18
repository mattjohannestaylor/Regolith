//! Acceptance tests for `editor-core` (task G0-6), written from the specification: REQ-ED-1, 2, 3,
//! 5, 6, 11, 12 and 13, the reveal rules R1 to R5 of 5.5 (AC-ED-3) and the display-map invariants
//! INV-ED-1 to INV-ED-5 (AC-ED-2).
//!
//! Everything starts from `new_editor`, which is `todo!()` until Gate 1 track A. These tests fail
//! until then and must pass unedited afterwards. They use no window and no GPU (INV-ARCH-1).
//!
//! Where the specification is silent, the expectation is an assumption marked `[A]` and recorded
//! in `docs/contributor/interfaces/editor-core.md`.

use regolith_markdown_editor_core::{
    Affinity, DecorationKind, Editor, EditorError, EditorMode, FindQuery, Segment, WidgetKind,
    concealed_ranges, new_editor,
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

#[test]
fn req_ed_13_folds_are_kept_beside_the_note_and_never_change_it() {
    let text = "# One\nbody\n\n# Two\nmore\n";
    let mut e = new_editor(text);
    let version = e.version();
    // A fold is the range that is hidden: the body under the first heading.
    e.set_folds(vec![6..11]);
    assert_eq!(e.folds(), vec![6..11]);
    assert_eq!(e.text(), text, "a fold is not written into the note");
    assert_eq!(e.version(), version);
    assert!(
        e.decorations(0..text.len())
            .iter()
            .any(|d| d.kind == DecorationKind::Fold && d.range == (6..11))
    );
    assert!(e.undo().is_none(), "folding is not an undoable edit");
}

// ---- INV-ED-1 to INV-ED-5 on the corpus ----------------------------------------------------------

#[test]
fn inv_ed_1_caret_valid_offsets_round_trip_through_the_display() {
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

#[test]
fn inv_ed_1_offsets_inside_a_concealed_range_snap_to_its_edges_by_affinity() {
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

#[test]
fn inv_ed_3_copy_yields_exactly_the_buffer_bytes() {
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
fn inv_ed_5_decorations_and_display_map_depend_only_on_their_inputs() {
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

#[test]
fn inv_ed_4_display_lines_tile_the_source_without_gaps() {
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
