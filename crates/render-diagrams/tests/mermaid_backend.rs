//! The real Mermaid backend, run with `cargo test -p regolith-markdown-render-diagrams --features mermaid`.
//! Gated, because the default build and test run use a fake backend and need no renderer.
#![cfg(feature = "mermaid")]

use regolith_markdown_render_diagrams::{ErrorKind, MermaidBackend, Renderer, Theme};

fn theme(dark: bool) -> Theme {
    Theme {
        id: if dark { "dark" } else { "light" }.to_string(),
        foreground: if dark { "#e6e6e6" } else { "#1a1a1a" }.to_string(),
        background: if dark { "#101010" } else { "#ffffff" }.to_string(),
    }
}

#[test]
fn req_dgm_8_a_flowchart_renders_to_a_vector_document_with_a_size() {
    let backend = MermaidBackend;
    for dark in [false, true] {
        let out = backend
            .render_mermaid(
                "flowchart LR\n  A[Start] --> B{Choice}\n  B --> C[End]",
                &theme(dark),
            )
            .expect("renders");
        assert!(
            out.svg.contains("<svg"),
            "SVG text, never a bitmap (REQ-DGM-1)"
        );
        assert!(out.width > 0.0 && out.height > 0.0);
        assert_eq!(out.baseline, None);
        assert!(!out.svg.contains("data:image/png"), "no embedded bitmap");
    }
}

#[test]
fn req_dgm_9_nonsense_is_an_error_to_show_not_a_crash() {
    let backend = MermaidBackend;
    let err = backend
        .render_mermaid("%%%% definitely not mermaid %%%%", &theme(false))
        .expect_err("not a diagram");
    assert!(matches!(
        err.kind,
        ErrorKind::Syntax | ErrorKind::Unsupported | ErrorKind::Internal
    ));
    assert!(!err.message.is_empty());
}

#[test]
fn req_dgm_10_the_backend_has_a_stable_name_for_the_cache_key() {
    assert!(MermaidBackend.name().starts_with("mermaid-rs-renderer"));
}

#[test]
fn req_dgm_12_an_oversized_source_is_refused_before_layout() {
    let backend = MermaidBackend;
    // Past the byte cap, on a single line, so only the size can refuse it.
    let by_bytes = "x".repeat(1_000_001);
    let err = backend
        .render_mermaid(&by_bytes, &theme(false))
        .expect_err("a source past the byte cap is refused, not laid out");
    assert_eq!(err.kind, ErrorKind::Unsupported);
    assert!(
        err.message.contains("too large") && err.message.contains("1000000"),
        "{err:?}"
    );

    // Past the line cap but under the byte cap, so only the line count can refuse it.
    let by_lines = "x\n".repeat(100_001);
    let err = backend
        .render_mermaid(&by_lines, &theme(false))
        .expect_err("a source past the line cap is refused, not laid out");
    assert_eq!(err.kind, ErrorKind::Unsupported);
    assert!(
        err.message.contains("too large") && err.message.contains("100000"),
        "{err:?}"
    );
}

#[test]
fn req_dgm_11_math_is_reported_unsupported_until_a_backend_exists() {
    let err = MermaidBackend
        .render_math("x^2", false, &theme(false))
        .expect_err("not yet");
    assert_eq!(err.kind, ErrorKind::Unsupported);
}
