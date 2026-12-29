//! Native draw.io document engine: ordered XML preservation, styles, codecs, shapes, routing,
//! safe HTML labels, rendering and edit operations.
//!
//! The crate is pure Rust with no GPUI, browser, webview or JavaScript runtime. It is the model
//! shared by the draw.io viewer integration and the editable GPUI tab.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

#![forbid(unsafe_code)]

pub mod codec;
pub mod error;
pub mod geometry;
pub mod html;
pub mod limits;
pub mod model;
pub mod ops;
pub mod render;
pub mod routing;
pub mod shape;
pub mod style;
pub mod xml;

pub use error::{DrawioError, Result};
pub use html::{Align, HtmlLabel, HtmlLine, HtmlRun, TextStyle, TextStyle as HtmlTextStyle};
pub use model::{
    Cell, DrawioDocument, DrawioPage, EmbeddedSvg, FileKind, Geometry, GraphModel, PageForm, Point,
    Rect, RootNode, format_number,
};
pub use ops::{
    EdgeEnd, Edit, EditResult, History, LayerInfo, Selection, ZDirection, apply_edit, hit_test,
    hit_test_vertices, layer_of, layers_of, select_in_rect, selection_bounds,
};
pub use render::{PageRender, render_page, render_page_svg};
pub use routing::{EdgeRoute, Router, edge_waypoints, route_edge};
pub use shape::{PALETTE, PaletteShape, ShapeKind, resolve_shape};
pub use style::{StyleString, StyleToken};

/// Alias kept for callers that refer to the document as a file.
pub type DrawioFile = DrawioDocument;

/// True when the bytes start with draw.io XML (`<mxfile>` or `<mxGraphModel>` after an optional
/// UTF-8 BOM and prolog).
pub fn is_drawio_xml(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Ok(doc) = xml::parse_xml(text) else {
        return false;
    };
    matches!(doc.root.name.as_str(), "mxfile" | "mxGraphModel")
}

/// True when the bytes are an SVG whose root `content` attribute holds a draw.io document.
pub fn is_drawio_svg(bytes: &[u8]) -> bool {
    DrawioDocument::is_drawio_svg(bytes)
}

/// Extract and decode the XML from an SVG root `content` attribute value (already XML-decoded).
pub fn extract_embedded_content(content: &str) -> Result<String> {
    codec::decode_embedded_content(content)
}

/// Parse bytes into a document, detecting the kind from the root element.
pub fn parse(bytes: &[u8]) -> Result<DrawioDocument> {
    DrawioDocument::parse(bytes)
}
