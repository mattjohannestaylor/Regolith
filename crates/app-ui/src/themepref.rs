//! The theme the user chose, kept in their settings file (REQ-SET-2, REQ-SET-1, D112).
//!
//! Pure functions over the text of `settings.toml`, and small file wrappers. The key is `appearance.theme`: `light`,
//! `dark` or `auto`. The window writes whichever mode is chosen; every other key in the file, known or not, is
//! kept as it was. A file that does not parse is never overwritten. `auto` follows the system's appearance, observed
//! by the window (REQ-SET-2); `--dark` still forces dark for one run.

use std::path::Path;

use regolith_markdown_app_model::{Rgba, ThemeMode, Value, parse_settings};

use crate::applog::user_settings_path;

/// The settings key that holds the choice.
pub const THEME_KEY: &str = "appearance.theme";
/// The settings key that holds an optional accent colour, as `#rrggbb` (D136).
pub const ACCENT_KEY: &str = "appearance.accent";
/// The settings key that asks for the high-contrast theme (REQ-VIS-5, D136).
pub const HIGH_CONTRAST_KEY: &str = "appearance.high_contrast";
/// The settings key that holds the autosave delay in milliseconds (item 28).
pub const AUTOSAVE_KEY: &str = "editor.autosave_ms";
/// The default autosave delay (D60).
pub const DEFAULT_AUTOSAVE_MS: u64 = 2000;
/// The settings key that switches Vim modal editing on (item 14). Off by default: normal editing keys must keep
/// working for users who never opt in.
pub const VIM_KEY: &str = "editor.vim";

/// Whether Vim modal editing is enabled. A missing or invalid key means off.
pub fn vim_enabled() -> bool {
    let Some(path) = user_settings_path() else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(doc) = parse_settings(&text) else {
        return false;
    };
    matches!(doc.get(VIM_KEY), Some(Value::Bool(true)))
}

/// Switch Vim mode on or off, preserving every other setting.
pub fn set_vim_enabled(enabled: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut doc = parse_settings(&existing).map_err(|e| format!("{e:?}"))?;
    doc.set(VIM_KEY, Value::Bool(enabled));
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_toml()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}
/// The settings key that holds the recycle-bin retention period in seconds (item 8).
pub const TRASH_TTL_KEY: &str = "vault.trash_retention_secs";
/// Default retention: 30 days.
pub const DEFAULT_TRASH_TTL_SECS: i64 = 30 * 24 * 3600;

/// Where the two `ocrs` model files live (item 19). A missing path falls back to the matching environment
/// variable, which the headless harness sets; no model is shipped with the application.
pub const OCR_DETECTION_KEY: &str = "ocr.detection_model";
pub const OCR_RECOGNITION_KEY: &str = "ocr.recognition_model";
pub const OCR_ENABLED_KEY: &str = "ocr.enabled";

/// The OCR configuration read from `settings.toml`, with environment fallbacks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcrSettings {
    /// OCR runs only when enabled and both models are present.
    pub enabled: bool,
    /// Path of `text-detection.rten`.
    pub detection: Option<std::path::PathBuf>,
    /// Path of `text-recognition.rten`.
    pub recognition: Option<std::path::PathBuf>,
}

/// Read the OCR settings; a missing or unparsable file is an empty configuration.
pub fn ocr_settings() -> OcrSettings {
    let mut out = OcrSettings {
        enabled: false,
        detection: std::env::var_os("REGOLITH_OCR_DET").map(std::path::PathBuf::from),
        recognition: std::env::var_os("REGOLITH_OCR_REC").map(std::path::PathBuf::from),
    };
    let Some(path) = user_settings_path() else {
        return out;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return out;
    };
    let Ok(doc) = parse_settings(&text) else {
        return out;
    };
    if let Some(Value::Bool(b)) = doc.get(OCR_ENABLED_KEY) {
        out.enabled = b;
    }
    if let Some(Value::Str(s)) = doc.get(OCR_DETECTION_KEY) {
        out.detection = Some(std::path::PathBuf::from(s));
    }
    if let Some(Value::Str(s)) = doc.get(OCR_RECOGNITION_KEY) {
        out.recognition = Some(std::path::PathBuf::from(s));
    }
    out
}

/// Write the OCR settings, preserving every other setting.
pub fn set_ocr_settings(enabled: bool, detection: &str, recognition: &str) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut doc = parse_settings(&existing).map_err(|e| format!("{e:?}"))?;
    doc.set(OCR_ENABLED_KEY, Value::Bool(enabled));
    doc.set(OCR_DETECTION_KEY, Value::Str(detection.to_string()));
    doc.set(OCR_RECOGNITION_KEY, Value::Str(recognition.to_string()));
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_toml()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The saved autosave delay, clamped to a useful range. A missing or invalid key uses the default.
pub fn autosave_ms() -> u64 {
    let Some(path) = user_settings_path() else {
        return DEFAULT_AUTOSAVE_MS;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return DEFAULT_AUTOSAVE_MS;
    };
    let Ok(doc) = parse_settings(&text) else {
        return DEFAULT_AUTOSAVE_MS;
    };
    match doc.get(AUTOSAVE_KEY) {
        Some(Value::Int(ms)) if (250..=60_000).contains(&ms) => ms as u64,
        _ => DEFAULT_AUTOSAVE_MS,
    }
}

/// Writes the autosave delay, preserving every other setting (item 28).
pub fn set_autosave_ms(ms: u64) -> Result<(), String> {
    let ms = ms.clamp(250, 60_000);
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut doc = parse_settings(&existing).map_err(|e| format!("{e:?}"))?;
    doc.set(AUTOSAVE_KEY, Value::Int(ms as i64));
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_toml()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The recycle-bin retention period, clamped to between one hour and one year (item 8).
pub fn trash_ttl_secs() -> i64 {
    let Some(path) = user_settings_path() else {
        return DEFAULT_TRASH_TTL_SECS;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return DEFAULT_TRASH_TTL_SECS;
    };
    let Ok(doc) = parse_settings(&text) else {
        return DEFAULT_TRASH_TTL_SECS;
    };
    match doc.get(TRASH_TTL_KEY) {
        Some(Value::Int(secs)) if (3600..=365 * 24 * 3600).contains(&secs) => secs,
        _ => DEFAULT_TRASH_TTL_SECS,
    }
}

/// Writes the recycle-bin retention period, preserving every other setting (item 8).
pub fn set_trash_ttl_secs(secs: i64) -> Result<(), String> {
    let secs = secs.clamp(3600, 365 * 24 * 3600);
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut doc = parse_settings(&existing).map_err(|e| format!("{e:?}"))?;
    doc.set(TRASH_TTL_KEY, Value::Int(secs));
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_toml()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether the window starts dark. `--dark` on the command line wins; otherwise a saved `dark` does.
pub fn starts_dark(flag_dark: bool, saved: Option<&str>) -> bool {
    flag_dark || saved == Some("dark")
}

/// The mode named in the settings file. `auto` and a missing key both follow the system (REQ-SET-2).
pub fn theme_mode(saved: Option<&str>) -> ThemeMode {
    match saved {
        Some("dark") => ThemeMode::Dark,
        Some("light") => ThemeMode::Light,
        _ => ThemeMode::Auto,
    }
}

/// The saved mode in the settings file at `path`.
pub fn saved_theme_mode_at(path: &Path) -> ThemeMode {
    theme_mode(saved_theme_at(path).as_deref())
}

/// The saved mode in the user's settings file.
pub fn saved_theme_mode() -> ThemeMode {
    theme_mode(saved_theme().as_deref())
}

/// Whether a mode shows dark pages: `auto` follows the system's light or dark setting.
pub fn dark_for(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::Auto => system_dark,
    }
}

/// The mode's text for the settings file: `light`, `dark` or `auto`.
pub fn mode_text(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
        ThemeMode::Auto => "auto",
    }
}

/// The settings text with `appearance.theme` set to `mode`. Everything else is kept. Fails, and changes
/// nothing, when the existing text does not parse.
pub fn settings_with_theme_mode(existing: &str, mode: ThemeMode) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| format!("{e:?}"))?;
    doc.set(THEME_KEY, Value::Str(mode_text(mode).to_string()));
    Ok(doc.to_toml())
}

/// Writes `mode` into the settings file at `path`, atomically (REQ-SET-2).
pub fn save_theme_mode_at(path: &Path, mode: ThemeMode) -> Result<(), String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = settings_with_theme_mode(&existing, mode)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Saves the mode in the user's settings file.
pub fn save_theme_mode(mode: ThemeMode) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    save_theme_mode_at(&path, mode)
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

/// Whether the settings text asks for high contrast. Missing or non-boolean values mean no.
pub fn high_contrast_setting(existing: &str) -> bool {
    parse_settings(existing)
        .ok()
        .and_then(|doc| match doc.get(HIGH_CONTRAST_KEY) {
            Some(Value::Bool(v)) => Some(v),
            _ => None,
        })
        == Some(true)
}

/// The saved high-contrast request in the user's settings file.
pub fn saved_high_contrast() -> bool {
    let Some(path) = user_settings_path() else {
        return false;
    };
    std::fs::read_to_string(path)
        .ok()
        .is_some_and(|text| high_contrast_setting(&text))
}

/// The settings text with `appearance.high_contrast` set. Other keys are kept.
pub fn settings_with_high_contrast(existing: &str, high: bool) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| format!("{e:?}"))?;
    doc.set(HIGH_CONTRAST_KEY, Value::Bool(high));
    Ok(doc.to_toml())
}

/// Saves the high-contrast request in the user's settings file, atomically.
pub fn save_high_contrast(high: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = settings_with_high_contrast(&existing, high)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads `#rrggbb` or `#rgb` as an opaque colour. `None` for anything else.
pub fn parse_hex_color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    let expand = |h: &str| -> Option<u8> { u8::from_str_radix(h, 16).ok() };
    let (r, g, b) = match hex.len() {
        3 => (
            expand(&hex[0..1])? * 17,
            expand(&hex[1..2])? * 17,
            expand(&hex[2..3])? * 17,
        ),
        6 => (
            expand(&hex[0..2])?,
            expand(&hex[2..4])?,
            expand(&hex[4..6])?,
        ),
        _ => return None,
    };
    Some(Rgba { r, g, b, a: 255 })
}

/// Writes a colour as `#rrggbb`, as kept in the settings file.
pub fn hex_color(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// The accent colour in the settings text, when it is a colour the window understands.
pub fn accent_setting(existing: &str) -> Option<Rgba> {
    let doc = parse_settings(existing).ok()?;
    match doc.get(ACCENT_KEY) {
        Some(Value::Str(s)) => parse_hex_color(&s),
        _ => None,
    }
}

/// The accent colour in the user's settings file, if one was chosen.
pub fn saved_accent() -> Option<Rgba> {
    let path = user_settings_path()?;
    accent_setting(&std::fs::read_to_string(path).ok()?)
}

/// The settings text with `appearance.accent` set, or with the key removed when `None`. Every other
/// key is kept. An existing file that does not parse is never overwritten.
pub fn settings_with_accent(existing: &str, accent: Option<Rgba>) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| format!("{e:?}"))?;
    match accent {
        Some(color) => doc.set(ACCENT_KEY, Value::Str(hex_color(color))),
        None => {
            doc.remove(ACCENT_KEY);
        }
    }
    Ok(doc.to_toml())
}

/// Writes the accent choice in the user's settings file, atomically.
pub fn save_accent(accent: Option<Rgba>) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = settings_with_accent(&existing, accent)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_auto_setting_follows_the_system() {
        assert_eq!(theme_mode(None), ThemeMode::Auto);
        assert_eq!(theme_mode(Some("auto")), ThemeMode::Auto);
        assert_eq!(theme_mode(Some("light")), ThemeMode::Light);
        assert_eq!(theme_mode(Some("dark")), ThemeMode::Dark);
        assert!(!dark_for(ThemeMode::Light, true));
        assert!(dark_for(ThemeMode::Dark, false));
        assert!(dark_for(ThemeMode::Auto, true));
        assert!(!dark_for(ThemeMode::Auto, false));
    }

    #[test]
    fn writing_a_mode_keeps_the_other_settings() {
        let original = "appearance.theme = \"light\"\n[editor]\nfont = \"Inter\"\n";
        let text = settings_with_theme_mode(original, ThemeMode::Auto).unwrap();
        assert_eq!(theme_setting(&text).as_deref(), Some("auto"));
        assert!(text.contains("font = \"Inter\""));
        assert_eq!(
            settings_with_theme_mode(original, ThemeMode::Dark)
                .ok()
                .and_then(|t| theme_setting(&t)),
            Some("dark".to_string())
        );
    }

    #[test]
    fn an_accent_can_be_chosen_and_cleared_without_touching_other_keys() {
        let original = "appearance.theme = \"auto\"\n[editor]\nfont = \"Inter\"\n";
        let text = settings_with_accent(original, parse_hex_color("#2a7fff")).unwrap();
        assert_eq!(accent_setting(&text), parse_hex_color("#2a7fff"));
        assert_eq!(hex_color(parse_hex_color("#abc").unwrap()), "#aabbcc");
        assert!(text.contains("font = \"Inter\""));
        let cleared = settings_with_accent(&text, None).unwrap();
        assert_eq!(accent_setting(&cleared), None);
        assert_eq!(theme_setting(&cleared).as_deref(), Some("auto"));
        assert_eq!(parse_hex_color("red"), None);
        assert_eq!(parse_hex_color("#12345"), None);
    }

    #[test]
    fn high_contrast_is_a_saved_request_that_keeps_other_keys() {
        let text = settings_with_high_contrast("appearance.theme = \"auto\"\n", true).unwrap();
        assert!(high_contrast_setting(&text));
        assert_eq!(theme_setting(&text).as_deref(), Some("auto"));
        assert!(!high_contrast_setting(
            &settings_with_high_contrast(&text, false).unwrap()
        ));
        assert!(!high_contrast_setting("appearance.high_contrast = \"yes\""));
    }

    #[test]
    fn a_damaged_settings_file_is_not_overwritten() {
        let path =
            std::env::temp_dir().join(format!("regolith-theme-bad-{}.toml", std::process::id()));
        std::fs::write(&path, "not toml = = =").unwrap();
        assert!(save_theme_mode_at(&path, ThemeMode::Dark).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not toml = = =");
        std::fs::remove_file(&path).unwrap();
    }
}
