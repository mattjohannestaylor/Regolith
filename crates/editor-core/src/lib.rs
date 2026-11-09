//! `regolith-markdown-editor-core`: Selection set, decoration model, reveal rules, display map, coordinate mapping, editor commands.
//!
//! Requirements: REQ-ED, 5.5, 5.6. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/editor-core.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod decor;
mod display;
mod editor;
mod regex;

pub use contract::*;
