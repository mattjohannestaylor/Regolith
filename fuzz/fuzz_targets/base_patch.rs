#![no_main]
// The Bases patch generator must never panic and every accepted edit must leave all bytes outside
// its reported patch ranges byte-identical and produce a parsable document.
use libfuzzer_sys::fuzz_target;
use regolith_markdown_base::{
    Direction, EditAction, EditScalar, FilterTarget, SortInput, apply_edit, apply_patches,
    parse_base_doc,
};

fn assert_unrelated_unchanged(source: &str, edited: &str, patches: &[regolith_markdown_base::Patch]) {
    let mut sorted: Vec<&regolith_markdown_base::Patch> = patches.iter().collect();
    sorted.sort_by_key(|p| (p.range.start, p.range.end));
    let mut src_pos = 0usize;
    let mut dst_pos = 0usize;
    for patch in &sorted {
        assert!(patch.range.start >= src_pos && patch.range.end <= source.len());
        assert!(source.is_char_boundary(patch.range.start));
        assert!(source.is_char_boundary(patch.range.end));
        let untouched = patch.range.start - src_pos;
        assert_eq!(
            &source.as_bytes()[src_pos..patch.range.start],
            &edited.as_bytes()[dst_pos..dst_pos + untouched]
        );
        dst_pos += untouched + patch.replacement.len();
        src_pos = patch.range.end;
    }
    assert_eq!(&source.as_bytes()[src_pos..], &edited.as_bytes()[dst_pos..]);
}

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = parse_base_doc(text);
        let actions = [
            EditAction::SetViewLimit {
                view: 0,
                limit: Some(5),
            },
            EditAction::SetViewName {
                view: 0,
                name: "Fuzz \"name\"\nline".to_string(),
            },
            EditAction::SetFormula {
                name: "f".to_string(),
                expr: Some("1 + 2".to_string()),
            },
            EditAction::SetFilter {
                target: FilterTarget::Global,
                filter: Some("note.x > 1".to_string()),
            },
            EditAction::AddView {
                view_type: "table".to_string(),
                name: "Added".to_string(),
                order: Some(vec!["file.name".to_string()]),
                at: None,
            },
            EditAction::SetColumnSize {
                view: 0,
                property: "note.a".to_string(),
                width: Some(100.0),
            },
            EditAction::SetViewSort {
                view: 0,
                sort: vec![SortInput::new("note.a", Direction::Desc)],
            },
            EditAction::SetViewOption {
                view: 0,
                key: "rowHeight".to_string(),
                value: Some(EditScalar::String("tall".to_string())),
            },
            EditAction::SetViewOrder {
                view: 0,
                order: vec!["file.name".to_string()],
            },
        ];
        for action in &actions {
            if let Ok(result) = apply_edit(text, action) {
                assert_unrelated_unchanged(text, &result.source, &result.patches);
                assert_eq!(
                    apply_patches(text, &result.patches).expect("patches reapply"),
                    result.source
                );
                let parsed = parse_base_doc(&result.source);
                assert!(!parsed.fatal, "{action:?}: {:?}", parsed.diagnostics);
            }
        }
    }
});
