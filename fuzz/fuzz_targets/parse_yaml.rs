#![no_main]
// The YAML subset of REQ-BLK-11 must never panic and must report a position for every error.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Err(e) = regolith_markdown_syntax::parse_yaml(text) {
            assert!(e.line >= 1 && e.col >= 1, "error without a position: {e:?}");
        }
    }
});
