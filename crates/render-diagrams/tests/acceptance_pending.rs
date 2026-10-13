//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;

#[test]
fn req_dgm_1_pending() {
    pending(
        "REQ-DGM-1",
        r##"Mermaid fences render natively to SVG and are displayed as vector content (HC-9, D31: the toolkit may rasterize at the final GPU stage). Pre-rendered bitmap caches of diagrams are not allowed. `[V]` Several pure-Rust renderers now exist: mermaid-rs-renderer (claims 23 diagram types), ariel-rs (28), rusty-mermaid (25), mmdflux. writ uses mermaid-rs-renderer. Fidelity is unmeasured (D11)."##,
    );
}

#[test]
fn req_dgm_2_pending() {
    pending(
        "REQ-DGM-2",
        r##"Render off the UI thread, cache by content hash and theme, re-render on theme change, enforce a timeout, and on error show the message with line and column plus the raw source."##,
    );
}

#[test]
fn req_dgm_3_pending() {
    pending(
        "REQ-DGM-3",
        r##"A snippet palette inserts a starter for each major Mermaid diagram type. Source gets syntax highlighting."##,
    );
}

#[test]
fn req_dgm_4_pending() {
    pending(
        "REQ-DGM-4",
        r##"Math uses a KaTeX-compatible renderer. `[V]` RaTeX is used by writ, Zorite and Markion. Inline math is a baseline-aligned inline box. Glyph color follows the theme."##,
    );
}

#[test]
fn req_dgm_5_pending() {
    pending(
        "REQ-DGM-5",
        r##"A fidelity corpus: the owner's real diagrams plus the official examples. Each is tagged "acceptable" or "differs from the reference renderer", and regressions are tracked."##,
    );
}
