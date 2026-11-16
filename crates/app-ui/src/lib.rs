//! `regolith-markdown-app-ui`: Shell and viewers.
//!
//! Requirements: REQ-VIS, REQ-PDF-1, REQ-GRPH-5, REQ-WIN. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D102).
//!
//! Status: implemented (written, not compiled). See [`contract`] and
//! `docs/contributor/interfaces/app-ui.md`.

#![forbid(unsafe_code)]

mod applog;
pub mod blockviews;
mod catalog;
pub mod clock;
pub mod contract;
mod filetree;
pub mod foldstore;
mod fonts;
pub mod graphfilter;
mod i18nscan;
mod icons;
mod motion;
mod outline;
pub mod panes;
pub mod pdfview;
mod print;
pub mod printing;
mod rasterpolicy;
mod shell;
pub mod sync;
pub mod tabs;
// Only the window build draws the graph; the headless build still compiles it and runs its unit tests.
mod graphnav;
#[cfg_attr(not(feature = "window"), allow(dead_code))]
mod graphview;
mod templates;
#[cfg(feature = "window")]
mod window;

mod themepref;

pub use applog::{
    AppLog, KEEP_RUNS, default_log_dir, describe_key, device_name, install_panic_hook,
    user_settings_path,
};
pub use catalog::english_catalog;
pub use contract::*;
pub use filetree::*;
pub use fonts::*;
pub use graphnav::*;
pub use i18nscan::audit_hardcoded_ui_strings;
pub use icons::*;
pub use motion::*;
pub use outline::*;
pub use print::*;
pub use rasterpolicy::*;
pub use templates::*;
pub use themepref::{
    save_theme_choice, save_theme_choice_at, saved_theme, saved_theme_at, settings_with_theme,
    starts_dark, theme_setting,
};

#[cfg(feature = "window")]
pub use window::{LaunchOptions, run_window};
#[cfg(feature = "screenshots")]
pub use window::{PageShot, capture_vault_pages, capture_vault_pages_with};
