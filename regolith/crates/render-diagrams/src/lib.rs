//! `regolith-markdown-render-diagrams`: Mermaid and math to SVG and bitmap, with cache.
//!
//! Requirements: REQ-DGM. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/render-diagrams.md`.

#![forbid(unsafe_code)]

pub mod contract;
#[cfg(feature = "mermaid")]
mod mermaid_backend;
mod service;

pub use contract::*;

#[cfg(feature = "mermaid")]
pub use mermaid_backend::MermaidBackend;
