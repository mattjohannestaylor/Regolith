//! `regolith-markdown-text-buffer`: Rope, line index, grapheme and word boundaries, transactions, undo/redo.
//!
//! Requirements: REQ-BUF. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/text-buffer.md`. There is no implementation until Gate 1 task B1.

#![forbid(unsafe_code)]

pub mod contract;

pub use contract::*;
