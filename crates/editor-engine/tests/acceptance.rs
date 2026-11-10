//! REQ-BUF-2: the editor engine changes only the bytes it is asked to change, checked on the committed corpus file
//! that holds the `$$` forms zorite-editor used to rewrite (ZG1, `fixtures/f6-roundtrip/92-math-zg1.md`).
//!
//! The app turns the `$$` rewrite off before any edit (`crates/app-ui/src/window.rs`), so this test uses that
//! configuration. Written, not compiled, not run (D54); the owner's `cargo test` run is its first check.

use gpui::{AppContext, TestAppContext};
use regolith_markdown_editor_engine::EditorState;

/// The corpus file. Read here directly, so the test adds no dependency edge.
const ZG1_FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/f6-roundtrip/92-math-zg1.md"
);

fn zg1_text() -> String {
    let bytes = std::fs::read(ZG1_FILE).expect("read fixtures/f6-roundtrip/92-math-zg1.md");
    String::from_utf8(bytes).expect("92-math-zg1.md is UTF-8")
}

/// `text` with `typed` inserted at byte `at`: the only change an insert is allowed to make.
fn with_insert(text: &str, at: usize, typed: &str) -> String {
    format!("{}{}{}", &text[..at], typed, &text[at..])
}

#[gpui::test]
fn req_buf_2b_an_insert_at_every_offset_changes_only_the_typed_bytes_in_the_zg1_file(
    cx: &mut TestAppContext,
) {
    let original = zg1_text();
    let loaded = original.clone();
    let editor = cx.update(|cx| {
        cx.open_window(Default::default(), |window, cx| {
            cx.new(|cx| EditorState::new(window, cx).with_text(loaded))
        })
        .unwrap()
    });
    editor
        .update(cx, |e, _window, cx| {
            e.set_normalize_math_on_edit(false);
            assert_eq!(
                e.text(),
                original.as_str(),
                "loading must keep the file's bytes"
            );
            for at in 0..=original.len() {
                if !original.is_char_boundary(at) {
                    continue;
                }
                let line = original[..at].matches('\n').count() + 1;
                e.set_text(original.clone(), cx);
                e.replace_range(at..at, "Q", cx);
                let expected = with_insert(&original, at, "Q");
                assert_eq!(
                    e.text(),
                    expected.as_str(),
                    "an insert at byte {at} (line {line}) must change only that place"
                );
            }
        })
        .unwrap();
}
