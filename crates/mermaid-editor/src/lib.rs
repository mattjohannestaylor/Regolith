//! `regolith-markdown-mermaid-editor`: the model behind a native visual Mermaid editor (D164,
//! `REQ-DGM-6`). No browser, webview or JavaScript: the pure-Rust `mermaid-rs-renderer` parser and
//! layout produce the graph and the boxes, and this crate turns edits into Mermaid source text.
//!
//! Licence: GPL-3.0-or-later (D102). The renderer is MIT.

pub fn placeholder() -> &'static str {
    "mermaid-editor"
}
