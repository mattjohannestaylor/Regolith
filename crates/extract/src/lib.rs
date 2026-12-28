//! `regolith-markdown-extract`: PDF text extraction, OCR engine trait, job queue.
//!
//! Requirements: REQ-OCR. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/extract.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod ocrs_engine;
mod queue;

pub use contract::*;
pub use ocrs_engine::OcrsEngine;
