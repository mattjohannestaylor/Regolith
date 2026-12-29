//! Resource limits enforced on every parse, edit and render of a draw.io document.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

/// Largest input file we accept, in bytes.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Largest raw/decompressed XML for one page.
pub const MAX_PAGE_BYTES: usize = 16 * 1024 * 1024;
/// Largest total decompressed XML across all pages.
pub const MAX_TOTAL_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
/// Largest compressed Base64 payload of one page.
pub const MAX_COMPRESSED_BYTES: usize = 24 * 1024 * 1024;
/// Most pages in one file.
pub const MAX_PAGES: usize = 256;
/// Most cells in one page (kept equal to the viewer limit).
pub const MAX_CELLS_PER_PAGE: usize = 20_000;
/// Most cells across all pages.
pub const MAX_TOTAL_CELLS: usize = 100_000;
/// Deepest parent/group chain followed.
pub const MAX_DEPTH: usize = 64;
/// Deepest XML element nesting accepted.
pub const MAX_XML_DEPTH: usize = 128;
/// Most attributes on one XML element.
pub const MAX_ATTRS_PER_ELEMENT: usize = 256;
/// Largest attribute value, in bytes.
pub const MAX_ATTR_VALUE_BYTES: usize = 1024 * 1024;
/// Largest label string, in bytes.
pub const MAX_LABEL_BYTES: usize = 256 * 1024;
/// Largest style string, in bytes.
pub const MAX_STYLE_BYTES: usize = 64 * 1024;
/// Most waypoints on one edge.
pub const MAX_WAYPOINTS: usize = 1000;
/// Largest rendered SVG for one page.
pub const MAX_SVG_BYTES: usize = 64 * 1024 * 1024;
/// Largest safe inline image payload drawn by the renderer.
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
/// Most commands retained in one tab's undo history.
pub const MAX_HISTORY_COMMANDS: usize = 100;
/// Largest estimated history record retained, in bytes.
pub const MAX_HISTORY_BYTES: usize = 32 * 1024 * 1024;
/// Largest number of nodes an HTML label parser will visit.
pub const MAX_HTML_NODES: usize = 4096;
/// Deepest HTML label nesting accepted.
pub const MAX_HTML_DEPTH: usize = 32;
