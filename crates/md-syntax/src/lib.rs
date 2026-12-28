//! `regolith-markdown-syntax`: Block and inline parsing with the marker contract (5.4), Obsidian extension scanner, incremental update.
//!
//! Requirements: 5.4 (marker contract), REQ-LNK, Appendix A. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/md-syntax.md`.

#![forbid(unsafe_code)]

mod blocks;
pub mod contract;
mod inline;
mod registry;
mod scanner;
mod tree;
mod util;
mod yaml;

pub use contract::*;
pub use registry::*;
pub use yaml::*;
