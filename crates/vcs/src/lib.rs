//! `regolith-markdown-vcs`: Git detection, hidden snapshot refs, thinning, checkpoints, per-file history, sync driver.
//!
//! Requirements: REQ-GIT, REQ-OFF-1, INV-GIT-1. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369). D185 keeps local work on the hardened Git CLI; only explicit
//! `fetch` and `push` may contact a remote.
//!
//! See [`contract`] and `docs/code_documentation/interfaces/vcs.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod git;
mod repo;

pub use contract::*;
