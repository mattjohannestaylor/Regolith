//! `regolith-markdown-mermaid-editor`: the model behind a native visual Mermaid editor (D164,
//! `REQ-DGM-6`). No browser, webview or JavaScript: the pure-Rust `mermaid-rs-renderer` parser and
//! layout produce the graph, the boxes and the routed edges, and this crate turns visual actions
//! into minimal, byte-preserving edits of the Mermaid source.
//!
//! The GPUI view consumes three things: [`parse`] for hit-tested geometry, [`apply_edit`] for
//! source mutations (its [`SourceEdit`] values map straight onto text-buffer edits) and
//! [`render_svg`] for the preview. Chart-shaped kinds expose [`ChartView`] instead of node editing.
//!
//! Licence: AGPL-3.0-or-later (D102, D369). The renderer is MIT.

#![forbid(unsafe_code)]

mod edit;
mod error;
mod model;
mod render;
mod source;

use std::panic::{AssertUnwindSafe, catch_unwind};

use mermaid_rs_renderer::{Graph, Layout, LayoutConfig, Theme, compute_layout};

pub use edit::{ApplyResult, Edit, SourceEdit, apply_edit, apply_edits, apply_source_edits};
pub use error::{EditorError, ErrorKind};
pub use mermaid_rs_renderer::{DiagramKind, Direction, NodeShape};
pub use model::{
    ALL_KINDS, ChartEntry, ChartProperty, ChartView, Diagram, Edge, Hit, Node, Point, Rect,
    supports_source_node_edits, supports_visual_nodes,
};
pub use render::{ThemeKind, render_svg};

/// Parse and lay out a Mermaid source string into an inspectable diagram.
///
/// The renderer's `parse_mermaid_strict` front-end runs its typed validator before delegating to
/// `parse_mermaid`, so syntax errors carry a 1-based line and (where available) column. A panic in
/// either the parser or the layout engine is converted into an `Internal` error: hostile input
/// must produce a diagnostic, never crash the application.
pub fn parse(source: &str) -> Result<Diagram, EditorError> {
    let (graph, layout) = prepare(source)?;
    Ok(Diagram::from_parts(source, &graph, &layout))
}

pub(crate) fn prepare(source: &str) -> Result<(Graph, Layout), EditorError> {
    let parsed = catch_unwind(AssertUnwindSafe(|| {
        mermaid_rs_renderer::parse_mermaid_strict(source)
    }))
    .map_err(|_| EditorError::internal("the Mermaid parser panicked"))?
    .map_err(EditorError::from_parse_error)?;
    let layout = catch_unwind(AssertUnwindSafe(|| {
        compute_layout(&parsed.graph, &Theme::modern(), &LayoutConfig::default())
    }))
    .map_err(|_| EditorError::internal("the Mermaid layout engine panicked"))?;
    Ok((parsed.graph, layout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_surface_reports_the_expected_kinds() {
        assert_eq!(ALL_KINDS.len(), 23);
        assert_eq!(ALL_KINDS[0], DiagramKind::Flowchart);
        assert_eq!(ALL_KINDS[22], DiagramKind::XYChart);
    }
}
