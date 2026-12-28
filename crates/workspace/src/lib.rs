//! `regolith-markdown-workspace`: Vault sessions, shared document models, window and pane layout model, single-instance handoff, recent vaults.
//!
//! Requirements: REQ-WIN, and the session-level parts of REQ-DAILY, REQ-TPL, REQ-VLT-5 and REQ-VLT-7.
//! Allowed dependencies are defined in section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by
//! `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/workspace.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod extract_wire;
mod instance;
mod layout;
mod merge;
pub use merge::{CompareRow, compare_lines};
mod session;
mod workspace_impl;

pub use contract::*;
pub use extract_wire::build_extractor;
pub use regolith_markdown_extract::{Extractor, JobOutcome, Priority, SourceKind};
pub use session::{ExtractFinished, FsSource, extract_cache_dir, vault_cache_dir};
