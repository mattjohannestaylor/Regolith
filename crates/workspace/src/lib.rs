//! `regolith-markdown-workspace`: Vault sessions, shared document models, window and pane layout model, single-instance handoff, recent vaults.
//!
//! Requirements: REQ-WIN, and the session-level parts of REQ-DAILY, REQ-TPL, REQ-VLT-5 and REQ-VLT-7.
//! Allowed dependencies are defined in section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by
//! `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/workspace.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod instance;
mod layout;
mod merge;
mod session;
mod workspace_impl;

pub use contract::*;
pub use session::FsSource;
