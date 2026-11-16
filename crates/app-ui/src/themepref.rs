//! The theme the user chose, kept in their settings file (REQ-SET-2, REQ-SET-1, D112).
//!
//! Pure functions over the text of `settings.toml`, and two small file wrappers. The key is `appearance.theme`: `light`,
//! `dark` or `auto`. Switching the theme in the window writes `light` or `dark`; every other key in the file, known or
//! not, is kept as it was. A file that does not parse is never overwritten. Following the system's appearance (`auto`)
//! is not built, so `auto` and a missing key both start light unless `--dark` is given.

use std::path::Path;

use regolith_markdown_app_model::{Value, parse_settings};

use crate::applog::user_settings_path;

/// The settings key that holds the choice.
pub const THEME_KEY: &str = "appearance.theme";

/// Whether the window starts dark. `--dark` on the command line wins; otherwise a saved `dark` does.
pub fn starts_dark(flag_dark: bool, saved: Option<&str>) -> bool {
    flag_dark || saved == Some("dark")
}

/// The value of `appearance.theme` in the settings text, when it is set to text. `None` for text that does not parse.
pub fn theme_setting(existing: &str) -> Option<String> {
    let doc = parse_settings(existing).ok()?;
    match doc.get(THEME_KEY) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// The settings text with `appearance.theme` set to `dark` or `light`. Everything else is kept. Fails, and changes
/// nothing, when the existing text does not parse.
pub fn settings_with_theme(existing: &str, dark: bool) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| format!("{e:?}"))?;
    let value = if dark { "dark" } else { "light" };
    doc.set(THEME_KEY, Value::Str(value.to_string()));
    Ok(doc.to_toml())
}

/// The saved theme in the settings file at `path`. `None` when the file is absent, unreadable or has no choice.
pub fn saved_theme_at(path: &Path) -> Option<String> {
    theme_setting(&std::fs::read_to_string(path).ok()?)
}

/// Writes the choice into the settings file at `path`, creating the folder and the file when they are missing. The
/// file is written to a temporary name and renamed, so a crash cannot leave half a file. An existing file that cannot
/// be read, or does not parse, is left alone and the reason is returned.
pub fn save_theme_choice_at(path: &Path, dark: bool) -> Result<(), String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = settings_with_theme(&existing, dark)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The saved theme in the user's settings file.
pub fn saved_theme() -> Option<String> {
    saved_theme_at(&user_settings_path()?)
}

/// Saves the choice in the user's settings file. Fails when there is no state folder.
pub fn save_theme_choice(dark: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    save_theme_choice_at(&path, dark)
}
