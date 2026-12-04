//! `regolith-markdown-media`: Image pipeline, SVG and draw.io detection, thumbnails.
//!
//! Requirements: REQ-IMG, REQ-DRAW. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/media.md`.

#![forbid(unsafe_code)]

mod batch;
pub mod contract;
mod edit;
pub mod jxl;
mod ops;
mod photo;
mod png;
mod svg;
mod text;
mod thumbnail;

pub use batch::*;
pub use contract::*;
pub use edit::*;
pub use jxl::{LOSSLESS_QUALITY, decode_jpegxl, encode_jpegxl, is_jxl};
pub use photo::*;
pub use svg::*;
pub use text::text_box;
pub use thumbnail::*;
