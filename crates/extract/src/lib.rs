//! `regolith-markdown-extract`: PDF text extraction, OCR engine trait, job queue.
//!
//! Requirements: REQ-OCR. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/extract.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod ocrs_engine;
mod queue;

pub use contract::*;
pub use ocrs_engine::OcrsEngine;
