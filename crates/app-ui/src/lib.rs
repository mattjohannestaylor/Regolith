//! `regolith-markdown-app-ui`: Shell and viewers.
//!
//! Requirements: REQ-VIS, REQ-PDF-1, REQ-GRPH-5, REQ-WIN. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: GPL-3.0-or-later (D9).
//!
//! Status: implemented (written, not compiled). See [`contract`] and
//! `docs/contributor/interfaces/app-ui.md`.

#![forbid(unsafe_code)]

pub mod contract;
mod applog;
mod catalog;
mod filetree;
mod fonts;
mod i18nscan;
mod icons;
mod motion;
mod outline;
mod print;
pub mod blockviews;
pub mod foldstore;
pub mod graphfilter;
pub mod panes;
pub mod pdfview;
pub mod clock;
pub mod sync;
pub mod tabs;
pub mod printing;
mod rasterpolicy;
mod shell;
// Only the window build draws the graph; the headless build still compiles it and runs its unit tests.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
mod graphview;
mod graphnav;
mod templates;
#[cfg(feature = "window")]
mod window;

pub use applog::{AppLog, KEEP_RUNS, default_log_dir, describe_key, install_panic_hook, user_settings_path};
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

#[cfg(feature = "window")]
pub use window::{LaunchOptions, run_window};
