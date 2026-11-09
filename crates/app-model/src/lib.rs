//! `regolith-markdown-app-model`: Command registry, keymaps, settings, theme tokens, i18n catalogs, event bus.
//!
//! Requirements: REQ-CMD-1, REQ-CMD-5, REQ-SET. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: interface contract only (task G0-5). See [`contract`] and
//! `docs/contributor/interfaces/app-model.md`.

#![forbid(unsafe_code)]

pub mod budgets;
pub mod contract;
mod keymap;
mod locale;
mod messages;
mod registry;
mod settings;
mod theme;
mod tomlite;

pub use budgets::{BUDGETS, Bound, Budget, Unit, budget, within_budget};
pub use contract::*;
pub use locale::{EN_CA, EN_GB, EN_US, Locale, PluralCategory, locale};
