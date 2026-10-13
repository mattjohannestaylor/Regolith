//! `regolith-markdown-vault-core`: Vault model, file watching, atomic I/O, conflicts, recovery, link graph, properties, rename.
//!
//! Requirements: REQ-VLT, REQ-LNK, REQ-FOLD, REQ-DAILY, REQ-TPL. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: MIT OR Apache-2.0 (D9).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/vault-core.md`.

#![forbid(unsafe_code)]

pub mod contract;

pub use contract::*;
