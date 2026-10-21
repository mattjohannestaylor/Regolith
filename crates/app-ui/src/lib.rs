//! `regolith-markdown-app-ui`: Shell and viewers.
//!
//! Requirements: REQ-VIS, REQ-PDF-1, REQ-GRPH-5, REQ-WIN. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/app-ui.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod shell;

pub use contract::*;
