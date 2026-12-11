//! Acceptance tests for `text-buffer` (task G0-6), written from the specification: REQ-BUF-1 to
//! REQ-BUF-7 (section 5.3) and the buffer-level parts of INV-RT-1, INV-RT-2 and AC-ED-1.
//!
//! Every test starts by calling `open`, which is `todo!()` until Gate 1 task B1. They fail now and
//! must pass, unedited, when the buffer exists. Do not weaken them: if one is wrong, ask the owner.

use regolith_markdown_testkit::notes::f2;
use regolith_markdown_testkit::rng::DEFAULT_SEED;
use regolith_markdown_testkit::roundtrip::{
    EditOp, ModelDoc, OpKind, generate_script, load_corpus,
};
use regolith_markdown_testkit::scripts::GRAPHEME_CASES;
use regolith_markdown_text_buffer::{
    ApplyError, Change, EditDelta, Newline, OpenError, Origin, Selection, TextBuffer, TextSource,
    Transaction, Version, open,
};

fn buffer(text: &str) -> Box<dyn TextBuffer> {
    match open(text.as_bytes()) {
        Ok(b) => b,
        Err(e) => panic!("valid UTF-8 must open: {e:?}"),
    }
}

fn buffer_from_bytes(bytes: &[u8]) -> Box<dyn TextBuffer> {
    match open(bytes) {
        Ok(b) => b,
        Err(e) => panic!("valid UTF-8 must open: {e:?}"),
    }
}

fn whole_text<T: TextSource + ?Sized>(source: &T) -> String {
    source.slice(0..source.len_bytes()).into_owned()
}

fn replace(
    range: std::ops::Range<usize>,
    insert: &str,
    caret_before: usize,
    origin: Origin,
) -> Transaction {
    Transaction::single(range, insert, Selection::caret(caret_before), origin)
}

// ---- REQ-BUF-1: rope-backed buffer with a line index ------------------------------------------

#[test]
fn req_buf_1_line_index_matches_the_text() {
    let b = buffer("one\ntwo\r\nthree\n\nfive");
    assert_eq!(b.len_lines(), 5);
    assert_eq!(b.line_range(0), 0..3);
    assert_eq!(b.line_range_with_break(0), 0..4);
    assert_eq!(b.line_range(1), 4..7);
    assert_eq!(
        b.line_range_with_break(1),
        4..9,
        "CRLF is one break of two bytes"
    );
    assert_eq!(b.line_range(3), 15..15, "an empty line");
    assert_eq!(b.line_range(4), 16..20);
    assert_eq!(
        b.line_of_offset(3),
        0,
        "the offset before a break belongs to its line"
    );
    assert_eq!(
        b.line_of_offset(8),
        1,
        "between CR and LF still belongs to the line it ends"
    );
    assert_eq!(b.line_of_offset(9), 2);
    assert_eq!(b.line_of_offset(20), 4);
}

#[test]
fn req_buf_1_line_counts_at_the_edges() {
    assert_eq!(buffer("").len_lines(), 1, "the empty text has one line");
    assert_eq!(buffer("a").len_lines(), 1);
    assert_eq!(
        buffer("a\n").len_lines(),
        2,
        "a trailing break starts a final empty line"
    );
    assert_eq!(buffer("a\r\n").len_lines(), 2);
    assert_eq!(
        buffer("a\rb").len_lines(),
        1,
        "a lone CR is not a line break"
    );
}

#[test]
fn req_buf_1_large_text_is_stored_in_pieces_and_chunks_tile_it() {
    let text = f2(DEFAULT_SEED).text;
    let b = buffer(&text);
    assert_eq!(b.len_bytes(), text.len());
    let first = b.chunk_at(0);
    assert!(
        first.text.len() < text.len() / 2,
        "a 1 MB text must not be one contiguous chunk (rope-backed)"
    );
    let mut rebuilt = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let chunk = b.chunk_at(at);
        assert!(
            chunk.start <= at && chunk.start + chunk.text.len() > at,
            "chunk must contain the offset"
        );
        rebuilt.push_str(&chunk.text[at - chunk.start..]);
        at = chunk.start + chunk.text.len();
    }
    assert_eq!(rebuilt, text);
    assert_eq!(whole_text(&*b), text);
}

// ---- REQ-BUF-2: byte-exact format preservation -------------------------------------------------

#[test]
fn req_buf_2_open_then_to_bytes_is_identical_for_every_corpus_file_that_is_utf8() {
    let files = load_corpus().expect("read the F6 corpus");
    let mut checked = 0;
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
    {
        let b = buffer_from_bytes(&f.bytes);
        assert_eq!(
            b.to_bytes(),
            f.bytes,
            "{} must round-trip byte for byte (INV-RT-1)",
            f.name
        );
        checked += 1;
    }
    assert!(checked >= 30);
}

#[test]
fn req_buf_2_line_ending_style_is_reported_and_kept() {
    let crlf = buffer("a\r\nb\r\nc\r\n");
    let f = crlf.format();
    assert_eq!(
        (
            f.bom,
            f.dominant_newline,
            f.mixed_newlines,
            f.trailing_newline
        ),
        (false, Newline::CrLf, false, true)
    );

    let mixed = buffer("a\nb\r\nc\n");
    let f = mixed.format();
    assert_eq!((f.dominant_newline, f.mixed_newlines), (Newline::Lf, true));
    assert_eq!(
        mixed.to_bytes(),
        b"a\nb\r\nc\n",
        "mixed endings are never normalized"
    );

    let none = buffer("no newline at all");
    let f = none.format();
    assert_eq!(
        (f.dominant_newline, f.mixed_newlines, f.trailing_newline),
        (Newline::Lf, false, false)
    );
}

#[test]
fn req_buf_2_bom_is_kept_but_is_not_part_of_the_text() {
    let bytes = b"\xEF\xBB\xBF# Title\n";
    let b = buffer_from_bytes(bytes);
    assert!(b.format().bom);
    assert_eq!(
        b.len_bytes(),
        bytes.len() - 3,
        "offsets start after the BOM"
    );
    assert_eq!(whole_text(&*b), "# Title\n");
    assert_eq!(b.to_bytes(), bytes.to_vec());
}

#[test]
fn req_buf_2_edits_do_not_touch_other_bytes_and_new_text_uses_the_dominant_ending() {
    let mut b = buffer("a\r\nb\r\nc\n");
    assert_eq!(b.format().dominant_newline, Newline::CrLf);
    let tx = replace(1..1, Newline::CrLf.as_str(), 1, Origin::Typing);
    b.apply(tx).expect("apply");
    assert_eq!(
        b.to_bytes(),
        b"a\r\n\r\nb\r\nc\n".to_vec(),
        "only the inserted bytes are new"
    );
}

// ---- REQ-BUF-3: non-UTF-8 files are refused, never transcoded ----------------------------------

#[test]
fn req_buf_3_invalid_utf8_is_refused_with_the_valid_prefix_length() {
    match open(b"valid \xFF\xFE rest") {
        Err(e) => assert_eq!(e, OpenError::NotUtf8 { valid_up_to: 6 }),
        Ok(_) => panic!("invalid UTF-8 must not open as a buffer"),
    }
    match open(b"\xEF\xBB\xBF\xC3") {
        Err(e) => assert_eq!(
            e,
            OpenError::NotUtf8 { valid_up_to: 3 },
            "a BOM followed by a truncated character"
        ),
        Ok(_) => panic!("a truncated character must not open"),
    }
}

#[test]
fn req_buf_3_every_valid_edge_case_still_opens() {
    assert_eq!(buffer_from_bytes(b"").len_bytes(), 0);
    assert_eq!(buffer("\u{1F469}\u{200D}\u{1F4BB}").len_bytes(), 11);
    assert_eq!(
        buffer_from_bytes(b"\xEF\xBB\xBF").len_bytes(),
        0,
        "a file that is only a BOM"
    );
}

// ---- REQ-BUF-4: transactions, undo and redo ----------------------------------------------------

#[test]
fn req_buf_4_apply_undo_redo_restore_text_and_selection() {
    let mut b = buffer("hello world");
    let tx = Transaction {
        changes: vec![Change {
            range: 6..11,
            insert: "there".to_string(),
        }],
        selection_before: vec![Selection {
            anchor: 6,
            head: 11,
        }],
        selection_after: vec![Selection::caret(11)],
        origin: Origin::Command,
    };
    let applied = b.apply(tx).expect("apply");
    assert_eq!(whole_text(&*b), "hello there");
    assert_eq!(applied.selection, vec![Selection::caret(11)]);

    let undone = b.undo().expect("undo");
    assert_eq!(whole_text(&*b), "hello world");
    assert_eq!(
        undone.selection,
        vec![Selection {
            anchor: 6,
            head: 11
        }],
        "undo restores the selection from before"
    );

    let redone = b.redo().expect("redo");
    assert_eq!(whole_text(&*b), "hello there");
    assert_eq!(redone.selection, vec![Selection::caret(11)]);
    assert!(!b.can_redo() && b.can_undo());
}

#[test]
fn req_buf_4_several_changes_in_one_transaction_are_one_undo_step() {
    let mut b = buffer("hello world");
    let tx = Transaction {
        changes: vec![
            Change {
                range: 0..5,
                insert: "HELLO".to_string(),
            },
            Change {
                range: 6..11,
                insert: "WORLD!".to_string(),
            },
        ],
        selection_before: vec![Selection::caret(0)],
        selection_after: vec![Selection::caret(12)],
        origin: Origin::Command,
    };
    let applied = b.apply(tx).expect("apply");
    assert_eq!(whole_text(&*b), "HELLO WORLD!");
    assert_eq!(
        applied.deltas,
        vec![
            EditDelta {
                range: 0..5,
                new_len: 5
            },
            EditDelta {
                range: 6..11,
                new_len: 6
            }
        ]
    );
    b.undo().expect("one undo");
    assert_eq!(whole_text(&*b), "hello world");
    assert!(!b.can_undo());
}

#[test]
fn req_buf_4_a_refused_transaction_changes_nothing() {
    let mut b = buffer("a\u{e9}b"); // 'é' occupies bytes 1..3
    let before = b.version();
    let bad = [
        (
            replace(0..99, "x", 0, Origin::Command),
            ApplyError::OutOfRange,
        ),
        (
            replace(2..2, "x", 0, Origin::Command),
            ApplyError::NotOnCharBoundary,
        ),
        (
            Transaction {
                changes: vec![
                    Change {
                        range: 3..4,
                        insert: "x".to_string(),
                    },
                    Change {
                        range: 0..1,
                        insert: "y".to_string(),
                    },
                ],
                selection_before: vec![Selection::caret(0)],
                selection_after: vec![Selection::caret(0)],
                origin: Origin::Command,
            },
            ApplyError::UnorderedChanges,
        ),
    ];
    for (tx, expected) in bad {
        assert_eq!(b.apply(tx).err(), Some(expected));
        assert_eq!(
            b.version(),
            before,
            "a refused transaction must not advance the version"
        );
        assert_eq!(whole_text(&*b), "a\u{e9}b");
        assert!(!b.can_undo());
    }
}

#[test]
fn req_buf_4_typing_coalesces_by_word_and_commands_do_not() {
    // REQ-ED-11 as implemented by the buffer's history: one undo step per typed word, with the
    // whitespace that follows it.
    let mut b = buffer("");
    for (i, ch) in "ab cd".chars().enumerate() {
        b.apply(replace(i..i, &ch.to_string(), i, Origin::Typing))
            .expect("type");
    }
    assert_eq!(whole_text(&*b), "ab cd");
    b.undo().expect("undo word 2");
    assert_eq!(whole_text(&*b), "ab ");
    b.undo().expect("undo word 1");
    assert_eq!(whole_text(&*b), "");
    assert!(!b.can_undo());

    // A command between two typed characters ends the run and is its own step.
    let mut c = buffer("");
    c.apply(replace(0..0, "a", 0, Origin::Typing))
        .expect("type");
    c.apply(replace(1..1, "!", 1, Origin::Command))
        .expect("command");
    c.apply(replace(2..2, "b", 2, Origin::Typing))
        .expect("type");
    c.undo().expect("undo");
    assert_eq!(whole_text(&*c), "a!");
    c.undo().expect("undo");
    assert_eq!(whole_text(&*c), "a");
    c.undo().expect("undo");
    assert_eq!(whole_text(&*c), "");
}

#[test]
fn req_buf_4_a_group_is_one_undo_step() {
    // REQ-ED-12: replace-all is one undo step.
    let mut b = buffer("a a a");
    b.begin_group();
    for start in [0, 2, 4] {
        b.apply(replace(start..start + 1, "b", start, Origin::Command))
            .expect("replace");
    }
    b.end_group();
    assert_eq!(whole_text(&*b), "b b b");
    b.undo().expect("undo");
    assert_eq!(whole_text(&*b), "a a a");
    assert!(!b.can_undo());
}

#[test]
fn req_buf_4_dirty_state_follows_the_saved_text() {
    let mut b = buffer("saved");
    assert!(!b.is_dirty());
    b.apply(replace(5..5, "!", 5, Origin::Command))
        .expect("apply");
    assert!(b.is_dirty());
    b.undo().expect("undo");
    assert!(!b.is_dirty(), "undoing back to the saved text is clean");
    b.redo().expect("redo");
    b.mark_saved();
    assert!(!b.is_dirty());
    b.undo().expect("undo");
    assert!(
        b.is_dirty(),
        "the saved text is now the one with the exclamation mark"
    );
}

#[test]
fn req_buf_4_history_is_capped_and_the_saved_state_stays_tracked() {
    // D4: undo history is capped at 256 steps (the editor engine's snapshot-cap precedent), so a
    // long session's memory stays flat. Each edit here is a command, hence its own step.
    let mut b = buffer("");
    for _ in 0..300 {
        let at = b.len_bytes();
        b.apply(replace(at..at, "x", at, Origin::Command))
            .expect("apply");
    }
    assert_eq!(whole_text(&*b), "x".repeat(300));
    let mut undos = 0;
    while b.undo().is_some() {
        undos += 1;
    }
    assert_eq!(undos, 256, "only the newest 256 steps are kept");
    assert_eq!(
        whole_text(&*b),
        "x".repeat(44),
        "the oldest steps were dropped, so undo stops at the oldest kept step"
    );
    assert!(
        b.is_dirty(),
        "the saved (empty) text fell off the retained history, so the buffer stays dirty"
    );

    // Dropping past a saved state that is still retained shifts its index instead of losing it:
    // undoing back to it is clean again.
    let mut b = buffer("");
    for _ in 0..10 {
        let at = b.len_bytes();
        b.apply(replace(at..at, "x", at, Origin::Command))
            .expect("apply");
    }
    b.mark_saved();
    assert!(!b.is_dirty());
    for _ in 0..250 {
        let at = b.len_bytes();
        b.apply(replace(at..at, "x", at, Origin::Command))
            .expect("apply");
    }
    assert_eq!(whole_text(&*b), "x".repeat(260));
    assert!(
        b.is_dirty(),
        "260 steps in, the saved text is 250 undos away"
    );
    for _ in 0..250 {
        b.undo().expect("undo");
    }
    assert_eq!(
        whole_text(&*b),
        "x".repeat(10),
        "the saved text survived the drop-oldest shift"
    );
    assert!(
        !b.is_dirty(),
        "the saved-state index moved with the dropped steps, so the saved text reads clean"
    );
}

// ---- REQ-BUF-5: one transaction API, deltas for downstream layers ------------------------------

#[test]
fn req_buf_5_applied_describes_the_change_in_old_coordinates() {
    let mut b = buffer("abcdef");
    let before = b.version();
    let applied = b
        .apply(replace(2..4, "XYZ", 2, Origin::Paste))
        .expect("apply");
    assert_eq!(applied.old_version, before);
    assert_eq!(applied.new_version, b.version());
    assert_eq!(
        applied.deltas,
        vec![EditDelta {
            range: 2..4,
            new_len: 3
        }]
    );
    assert_eq!(whole_text(&*b), "abXYZef");
    assert_eq!(
        applied.map_offset(1, regolith_markdown_text_buffer::Assoc::Before),
        1
    );
    assert_eq!(
        applied.map_offset(5, regolith_markdown_text_buffer::Assoc::Before),
        6
    );
}

#[test]
fn req_buf_5_every_origin_uses_the_same_api() {
    let mut b = buffer("x");
    for (i, origin) in [
        Origin::Typing,
        Origin::Command,
        Origin::Paste,
        Origin::Widget,
        Origin::ExternalMerge,
    ]
    .into_iter()
    .enumerate()
    {
        let at = b.len_bytes();
        let applied = b.apply(replace(at..at, "y", at, origin)).expect("apply");
        assert_eq!(
            applied.deltas,
            vec![EditDelta {
                range: at..at,
                new_len: 1
            }],
            "origin #{i}"
        );
    }
    assert_eq!(whole_text(&*b), "xyyyyy");
}

#[test]
fn req_buf_5_buffer_and_oracle_agree_over_random_edits() {
    // AC-ED-1 in miniature: the same script drives the buffer and the model oracle from the
    // testkit (F6). Typing is replayed as commands so that coalescing does not change the number
    // of undo steps the oracle expects.
    let files = load_corpus().expect("read the F6 corpus");
    for f in files
        .iter()
        .filter(|f| std::str::from_utf8(&f.bytes).is_ok())
        .take(12)
    {
        let text = std::str::from_utf8(&f.bytes).expect("utf-8");
        let script = generate_script(DEFAULT_SEED, text, 300);
        let mut b = buffer(text);
        let mut model = ModelDoc::new(text);
        for (i, op) in script.ops.iter().enumerate() {
            match op {
                EditOp::Edit {
                    kind,
                    start,
                    end,
                    text,
                } => {
                    let origin = match kind {
                        OpKind::Typing | OpKind::Command => Origin::Command,
                        OpKind::Paste => Origin::Paste,
                        OpKind::WidgetEdit => Origin::Widget,
                    };
                    b.apply(replace(*start..*end, text, *start, origin))
                        .expect("valid operation");
                }
                EditOp::Undo => {
                    b.undo();
                }
                EditOp::Redo => {
                    b.redo();
                }
                EditOp::Reload { text } => {
                    b.reload(text.as_bytes()).expect("reload");
                }
            }
            model.apply(op).expect("model");
            assert_eq!(
                whole_text(&*b),
                model.text(),
                "{} diverged at operation {i}",
                f.name
            );
            // D228: the line index is spliced in place for each edit, so after every operation it
            // must be identical to the index of a buffer that parsed the same text from scratch.
            let fresh = buffer(&whole_text(&*b));
            assert_eq!(
                b.len_lines(),
                fresh.len_lines(),
                "{} line count at operation {i}",
                f.name
            );
            for line in 0..b.len_lines() {
                assert_eq!(
                    b.line_range(line),
                    fresh.line_range(line),
                    "{} line {line} at operation {i}",
                    f.name
                );
                assert_eq!(
                    b.line_range_with_break(line),
                    fresh.line_range_with_break(line),
                    "{} line {line} with break at operation {i}",
                    f.name
                );
            }
        }
        while b.can_undo() {
            b.undo();
        }
        assert_eq!(
            whole_text(&*b),
            model.baseline(),
            "{}: undoing everything must restore the baseline (INV-RT-2)",
            f.name
        );
    }
}

// ---- REQ-BUF-6: Unicode boundaries --------------------------------------------------------------

#[test]
fn req_buf_6_grapheme_clusters_are_counted_correctly() {
    for (text, count) in GRAPHEME_CASES {
        let b = buffer(text);
        let mut forward = 0;
        let mut at = 0;
        while at < b.len_bytes() {
            let next = b.next_grapheme_boundary(at);
            assert!(
                next > at,
                "next_grapheme_boundary must advance (in {text:?})"
            );
            assert!(b.is_grapheme_boundary(next), "{text:?}");
            at = next;
            forward += 1;
        }
        assert_eq!(forward, *count, "forward count for {text:?}");
        let mut backward = 0;
        let mut at = b.len_bytes();
        while at > 0 {
            let prev = b.prev_grapheme_boundary(at);
            assert!(
                prev < at,
                "prev_grapheme_boundary must retreat (in {text:?})"
            );
            at = prev;
            backward += 1;
        }
        assert_eq!(backward, *count, "backward count for {text:?}");
    }
}

#[test]
fn req_buf_6_offsets_inside_a_cluster_are_not_boundaries() {
    for (text, count) in GRAPHEME_CASES {
        if *count != 1 {
            continue;
        }
        let b = buffer(text);
        for (i, _) in text.char_indices().skip(1) {
            assert!(
                !b.is_grapheme_boundary(i),
                "offset {i} inside the single cluster {text:?}"
            );
        }
        assert!(b.is_grapheme_boundary(0) && b.is_grapheme_boundary(text.len()));
    }
}

#[test]
fn req_buf_6_deletion_takes_a_whole_cluster() {
    let text = "ae\u{301}"; // 'a', then 'e' with a combining acute accent
    let b = buffer(text);
    let end = b.len_bytes();
    assert_eq!(
        b.prev_grapheme_boundary(end),
        1,
        "backspace removes the accented letter as one unit"
    );
    let family = "x\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    let b = buffer(family);
    assert_eq!(
        b.prev_grapheme_boundary(b.len_bytes()),
        1,
        "a ZWJ family is one unit"
    );
    let crlf = buffer("a\r\nb");
    assert_eq!(crlf.next_grapheme_boundary(1), 3, "CRLF is one unit");
}

#[test]
fn req_buf_6_word_boundaries_follow_unicode_segmentation() {
    let b = buffer("hello world");
    assert_eq!(b.next_word_boundary(0), 5);
    assert_eq!(b.prev_word_boundary(11), 6);
    assert_eq!(b.word_range_at(2), 0..5);
    let contraction = buffer("don't stop");
    assert_eq!(
        contraction.next_word_boundary(0),
        5,
        "an apostrophe inside a word does not split it"
    );
    let cjk = buffer("\u{65E5}\u{672C}\u{8A9E}");
    assert_eq!(
        cjk.next_word_boundary(0),
        3,
        "ideographs segment one by one without a dictionary"
    );
}

// ---- REQ-BUF-7: versions ------------------------------------------------------------------------

#[test]
fn req_buf_7_versions_only_move_forward_even_on_undo() {
    let mut b = buffer("a");
    let v0 = b.version();
    b.apply(replace(1..1, "b", 1, Origin::Command))
        .expect("apply");
    let v1 = b.version();
    b.undo().expect("undo");
    let v2 = b.version();
    b.redo().expect("redo");
    let v3 = b.version();
    assert!(v0 < v1 && v1 < v2 && v2 < v3, "{v0:?} {v1:?} {v2:?} {v3:?}");
    assert_ne!(
        v2, v0,
        "undo gives a new version, never an old one: a version names one text for the buffer's life"
    );
}

#[test]
fn req_buf_7_snapshots_keep_their_version_and_text() {
    let mut b = buffer("first");
    let snap = b.snapshot();
    assert_eq!(snap.version(), b.version());
    b.apply(replace(5..5, " second", 5, Origin::Command))
        .expect("apply");
    assert_eq!(
        whole_text(&*snap),
        "first",
        "a snapshot does not see later edits"
    );
    assert!(snap.version() < b.version());
    let later = b.snapshot();
    assert_eq!(whole_text(&*later), "first second");
}

#[test]
fn req_buf_7_reload_advances_the_version_and_resets_history() {
    let mut b = buffer("old");
    b.apply(replace(3..3, "!", 3, Origin::Command))
        .expect("apply");
    let before = b.version();
    b.reload(b"new text").expect("reload");
    assert!(b.version() > before);
    assert_eq!(whole_text(&*b), "new text");
    assert!(
        !b.can_undo() && !b.can_redo(),
        "a clean reload starts a new history"
    );
    assert!(!b.is_dirty());
    assert_eq!(b.version().next(), Version(b.version().0 + 1));
}
