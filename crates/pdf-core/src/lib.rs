//! `regolith-markdown-pdf-core`: PDF document abstraction, rendering backend trait, annotation store.
//!
//! Requirements: REQ-PDF. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/pdf-core.md`.

#![forbid(unsafe_code)]

pub mod contract;
#[cfg(feature = "hayro")]
mod hayro_backend;
mod json;
#[cfg(feature = "krilla")]
mod krilla_writer;
mod logic;
#[cfg(feature = "pdfium")]
mod pdfium_backend;
pub mod writer;

pub use contract::*;
pub use writer::{
    MinimalPdfWriter, PathSeg, PdfFont, PdfOp, PdfPage, PdfRgb, PdfWriteError, PdfWriter,
    pdf_string, winansi,
};

#[cfg(feature = "hayro")]
pub use hayro_backend::HayroBackend;
#[cfg(feature = "krilla")]
pub use krilla_writer::{FontFile, KrillaFonts, KrillaWriter};
#[cfg(feature = "pdfium")]
pub use pdfium_backend::PdfiumBackend;
