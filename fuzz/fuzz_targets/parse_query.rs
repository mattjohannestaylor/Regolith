#![no_main]
// The query front end (REQ-QRY-3, AC-QRY-3): never panics; every error has a position.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Err(e) = regolith_markdown_blocks::query::parse_query(text) {
            assert!(e.line <= 1_000_000 && e.col <= 1_000_000);
        }
    }
});
