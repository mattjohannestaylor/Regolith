//! `regolith-markdown-index`: Metadata store, full-text index, quick-switch matcher, unlinked-mention finder.
//!
//! Requirements: REQ-SRCH, REQ-LNK-2, REQ-LNK-3, REQ-LNK-7, REQ-VLT-10. Allowed dependencies are
//! defined in section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: implemented (written, not compiled). See [`contract`] and
//! `docs/contributor/interfaces/index.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod engine;
mod fuzzy;
mod persist;
mod query;
mod regex;
mod text;

pub use contract::*;
