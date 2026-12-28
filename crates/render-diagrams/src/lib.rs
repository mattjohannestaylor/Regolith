//! `regolith-markdown-render-diagrams`: Mermaid and math to SVG and bitmap, with cache.
//!
//! Requirements: REQ-DGM. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/render-diagrams.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod display;
pub mod html;
mod inter_widths;
#[cfg(feature = "math")]
mod math_backend;
#[cfg(feature = "mermaid")]
mod mermaid_backend;
mod service;

pub use contract::*;
pub use display::{display_size, rasterize_for_display};
pub use html::{
    DrawOp, Face, HtmlDocument, HtmlElement, HtmlLayout, HtmlNode, HtmlRenderer, OwnLayout,
    glyph_em,
};

#[cfg(feature = "math")]
pub use math_backend::{MATH_EM, MATH_PAD_EM, MathBackend};
#[cfg(feature = "mermaid")]
pub use mermaid_backend::MermaidBackend;
