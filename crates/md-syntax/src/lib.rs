//! `regolith-markdown-syntax`: Block and inline parsing with the marker contract (5.4), Obsidian extension scanner, incremental update.
//!
//! Requirements: 5.4 (marker contract), REQ-LNK, Appendix A. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/md-syntax.md`.

#![forbid(unsafe_code)]

pub mod contract;

pub use contract::*;
