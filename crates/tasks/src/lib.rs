//! `regolith-markdown-tasks`: Task parsing from list items, recurrence math, queries and saved views, targeted toggles.
//!
//! Requirements: REQ-TASK. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/tasks.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod dates;
mod parse;
mod views;

pub use contract::*;
pub use dates::weekday_named;
