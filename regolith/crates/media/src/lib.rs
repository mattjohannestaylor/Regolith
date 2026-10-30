//! `regolith-markdown-media`: Image pipeline, SVG and draw.io detection, thumbnails.
//!
//! Requirements: REQ-IMG, REQ-DRAW. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/media.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod ops;
mod png;
mod thumbnail;

pub use contract::*;
pub use thumbnail::*;
