#![no_main]
// The rg-html sanitizer (INV-BLK-2): never panics, and its output passes the independent verifier.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Ok(out) = regolith_markdown_blocks::sanitize::sanitize_html(text) {
            assert!(regolith_markdown_blocks::sanitize::verify_html_output(&out.html).is_ok());
        }
    }
});
