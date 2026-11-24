//! SVG rendering for the editor preview (D164, `REQ-DGM-6`).
//!
//! PNG rasterisation belongs to the existing media pipeline; this module only produces vector
//! output, with typed errors so a malformed diagram shows a diagnostic in the editor instead of
//! crashing it.

use mermaid_rs_renderer::{LayoutConfig, RenderOptions, Theme, render_svg as render_document};

use crate::error::EditorError;
use crate::prepare;

/// The three built-in renderer themes; the GPUI view picks one from the application theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Modern,
    MermaidDefault,
    Dark,
}

impl ThemeKind {
    fn theme(self) -> Theme {
        match self {
            ThemeKind::Modern => Theme::modern(),
            ThemeKind::MermaidDefault => Theme::mermaid_default(),
            ThemeKind::Dark => Theme::dark(),
        }
    }
}

/// Render a Mermaid source string to an SVG document.
pub fn render_svg(source: &str, theme_kind: ThemeKind) -> Result<String, EditorError> {
    let (_graph, layout) = prepare(source)?;
    let options = RenderOptions {
        theme: theme_kind.theme(),
        layout: LayoutConfig::default(),
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        render_document(&layout, &options.theme, &options.layout)
    }))
    .map_err(|_| EditorError::internal("the Mermaid SVG renderer panicked"))
}
