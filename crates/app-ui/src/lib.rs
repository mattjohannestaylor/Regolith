//! `regolith-markdown-app-ui`: Shell and viewers.
//!
//! Requirements: REQ-VIS, REQ-PDF-1, REQ-GRPH-5, REQ-WIN, REQ-OFF-1 (D184). Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/app-ui.md`.

#![forbid(unsafe_code)]
// Most models here have the window as their only caller. The build with the window still finds dead code.
#![cfg_attr(not(feature = "window"), allow(dead_code))]

mod applog;
pub mod basetab;
pub mod blockviews;
mod catalog;
pub mod clock;
#[cfg(any(feature = "window", test))]
mod codecolor;
mod completion;
pub mod contract;
pub mod crossvault;
pub mod diagramtab;
pub mod drawiotab;
pub mod durable;
mod filetree;
pub mod fixture;
mod folders;
pub mod foldstore;
mod fonts;
pub mod formatstate;
pub mod graphfilter;
pub mod humandate;
mod i18nscan;
mod icons;
pub mod inline_diagram;
pub mod leftovers;
#[cfg(feature = "window")]
mod mathtext;
mod motion;
pub mod noteprint;
mod outline;
pub mod panes;
mod pdfannotations;
pub mod pdfview;
pub mod perf;
mod print;
pub mod printing;
mod propvalue;
mod rasterpolicy;
pub mod recents;
mod shell;
pub mod shortcuts;
mod spelling;
pub mod statusbar;
pub mod surfaces;
pub mod sync;
pub mod tabs;
mod thumbnail;
mod trail;
pub mod trash;
// Only the window build draws the graph; the headless build still compiles it and runs its unit tests.
mod graphnav;
mod graphview;
mod templates;
#[cfg(feature = "window")]
pub mod window;

#[cfg(feature = "window")]
mod bundled;
mod oneline;
pub mod oneoff;
pub mod overlays;
#[cfg(feature = "window")]
mod textbox;
mod themepref;

pub use applog::{
    AppLog, KEEP_RUNS, cache_dir, data_dir, default_log_dir, describe_key, device_name,
    ensure_data_layout, install_panic_hook, logs_dir, models_dir, state_dir, user_settings_path,
};
pub use catalog::english_catalog;
pub use contract::*;
pub use filetree::*;
pub use fonts::*;
pub use graphnav::*;
pub use i18nscan::audit_hardcoded_ui_strings;
pub use icons::*;
pub use motion::*;
pub use oneline::one_line;
pub use outline::*;
pub use pdfannotations::{
    add_highlight as add_pdf_highlight, annotation_rects, load as load_pdf_annotations,
    save as save_pdf_annotations, sidecar_in,
};
pub use print::*;
pub use rasterpolicy::*;
pub use templates::*;
#[cfg(feature = "window")]
pub use textbox::{TextBox, TextBoxEvent};
pub use themepref::{
    AUTOSAVE_KEY, AUTOSAVE_ON_KEY, DEFAULT_AUTOSAVE_MS, DEFAULT_SCALE,
    DEFAULT_THUMBNAIL_CACHE_MAX_BYTES, DEFAULT_TRASH_TTL_SECS, INSTANT_SAVE_KEY, INSTANT_SAVE_MS,
    MAX_SCALE, MIN_SCALE, OCR_ENABLED_KEY, OcrSettings, SaveMode, ScaleSettings, TEXT_SCALE_KEY,
    THEME_FILE_KEY, THUMBNAIL_CACHE_MAX_MB_KEY, TRASH_TTL_KEY, UI_SCALE_KEY, accent_setting,
    autosave_ms, clear_custom_theme, custom_theme_path, custom_theme_path_at, dark_for, hex_color,
    high_contrast_setting, load_custom_theme, load_custom_theme_at, mode_text, ocr_settings,
    parse_hex_color, save_accent, save_custom_theme, save_custom_theme_at, save_high_contrast,
    save_mode, save_mode_in, save_theme_choice, save_theme_choice_at, save_theme_file,
    save_theme_file_at, save_theme_mode, save_theme_mode_at, saved_accent, saved_high_contrast,
    saved_theme, saved_theme_at, saved_theme_file, saved_theme_mode, saved_theme_mode_at, scale_in,
    set_autosave_ms, set_ocr_enabled, set_save_mode, set_scale, set_trash_ttl_secs,
    settings_with_accent, settings_with_save_mode, settings_with_scale, settings_with_theme,
    settings_with_theme_file, settings_with_theme_mode, starts_dark, theme_file_setting,
    theme_mode, theme_setting, thumbnails_cache_max_bytes, thumbnails_cache_max_bytes_in,
    trash_ttl_secs,
};
pub use thumbnail::*;

#[cfg(feature = "screenshots")]
pub use window::{
    FocusAudit, PageShot, capture_focus_audit, capture_surfaces_at, capture_surfaces_at_scale,
    capture_vault_pages, capture_vault_pages_at, capture_vault_pages_at_scale,
    capture_vault_pages_with,
};
#[cfg(feature = "window")]
pub use window::{LaunchOptions, run_window};
