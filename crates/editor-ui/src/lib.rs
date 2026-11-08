//! `regolith-markdown-editor-ui`: Editor view layer: paint model, accessibility tree, IME bridge.
//!
//! Requirements: REQ-ED-4, REQ-ED-7, REQ-ED-8, REQ-ED-9, REQ-ED-10 (the UI-independent parts). Allowed
//! dependencies are defined in section 4.2 of `ARCHITECTURE_AND_DESIGN.md` and enforced by
//! `scripts/check_arch.py`. Licence: GPL-3.0-or-later (D9, because of the toolkit).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/editor-ui.md`.

#![forbid(unsafe_code)]

mod a11y;
pub mod contract;
#[cfg(feature = "window")]
mod zorite;

pub use contract::*;

#[cfg(feature = "window")]
pub use zorite::syntax_style;
