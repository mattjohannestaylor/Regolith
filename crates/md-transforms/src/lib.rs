//! `regolith-markdown-transforms`: Pure editing commands: format toggles, list operations, table operations, smart-paste conversions.
//!
//! Requirements: REQ-CMD, REQ-TBL, REQ-XLS. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: implemented (written, not compiled). See [`contract`] and
//! `docs/contributor/interfaces/md-transforms.md`.

#![forbid(unsafe_code)]

mod blocks;
pub mod contract;
mod edit;
mod inline;
mod paste;
mod run;
mod table;
mod typing;

pub use contract::*;
