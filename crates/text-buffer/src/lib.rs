//! `regolith-markdown-text-buffer`: Rope, line index, grapheme and word boundaries, transactions, undo/redo.
//!
//! Requirements: REQ-BUF. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/text-buffer.md`.

#![forbid(unsafe_code)]

mod buffer;
pub mod contract;
mod rope;

pub use contract::*;
