#![no_main]
// The Bases YAML parser and schema must never panic on arbitrary UTF-8 and every diagnostic must
// carry a 1-based line and column inside the source.
use libfuzzer_sys::fuzz_target;
use regolith_markdown_base::{parse_base_doc, parse_yaml};

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = parse_yaml(text);
        let doc = parse_base_doc(text);
        for diagnostic in &doc.diagnostics {
            assert!(diagnostic.line >= 1 && diagnostic.col >= 1);
            assert!(diagnostic.span.end <= text.len());
        }
    }
});
