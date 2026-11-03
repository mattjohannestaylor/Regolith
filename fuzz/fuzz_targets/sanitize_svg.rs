#![no_main]
// The rg-svg sanitizer (6.18.5): never panics, and its output passes the independent verifier.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Ok(out) = regolith_markdown_blocks::sanitize::sanitize_svg(text) {
            assert!(regolith_markdown_blocks::sanitize::verify_svg_output(&out.svg).is_ok());
        }
    }
});
