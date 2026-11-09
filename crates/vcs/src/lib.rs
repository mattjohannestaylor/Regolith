//! `regolith-markdown-vcs`: Git detection, hidden snapshot refs, thinning, checkpoints, per-file history, sync driver.
//!
//! Requirements: REQ-GIT, INV-GIT-1. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102). It will link libgit2 (GPL-2.0 with a linking exception, D6); that goes in the
//! third-party notices.
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/vcs.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod git;
mod repo;

pub use contract::*;
