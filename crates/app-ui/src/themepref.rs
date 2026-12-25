//! The theme choice kept in the settings file (REQ-SET-2, REQ-SET-1, D112, D213).
//!
//! Pure functions over the text of `settings.toml`, and small file wrappers. D213 makes the app
//! dark only: `appearance.theme` is still read so an old `light` or `auto` file keeps working, but
//! every value resolves to dark and the writers store `dark`. There is no mode switch and no system
//! appearance request. A loaded theme file is recorded separately and replaces the built-in dark
//! theme until it is cleared. Every other key in the file, known or not, is kept as it was; a file
//! that does not parse is never overwritten.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use regolith_markdown_app_model::{
    Rgba, SettingsDoc, Theme, ThemeMode, Value, parse_settings, theme_from_toml, validate_theme,
};
use regolith_markdown_tasks::Weekday;

use crate::applog::user_settings_path;
use crate::filetree::TreeSort;

/// The settings key that holds the choice.
pub const THEME_KEY: &str = "appearance.theme";
/// The settings key that holds an optional accent colour, as `#rrggbb` (D136).
pub const ACCENT_KEY: &str = "appearance.accent";
/// The settings key that asks for the high-contrast theme (REQ-VIS-5, D136).
pub const HIGH_CONTRAST_KEY: &str = "appearance.high_contrast";
/// The settings key that holds the autosave delay in milliseconds (item 28).
pub const AUTOSAVE_KEY: &str = "editor.autosave_ms";
/// The default autosave delay: five minutes (owner, 2026-12-25; it was two seconds, D60).
pub const DEFAULT_AUTOSAVE_MS: u64 = 300_000;
/// The shortest and longest autosave delay that is accepted.
pub const MIN_AUTOSAVE_MS: u64 = 250;
pub const MAX_AUTOSAVE_MS: u64 = 3_600_000;
/// The two save-mode keys in the top row (2026-12-10). Instant save is on by default, as in Obsidian
/// (owner, 2026-12-25), and pins the wait at [`INSTANT_SAVE_MS`]; autosave waits the delay above.
pub const AUTOSAVE_ON_KEY: &str = "editor.autosave";
/// The order of the file tree (D360, U6): `name`, `name-down` or `newest`.
pub const TREE_SORT_KEY: &str = "files.sort";
pub const INSTANT_SAVE_KEY: &str = "editor.instant_save";
/// Instant save's fixed rest interval: one second after the last change.
pub const INSTANT_SAVE_MS: u64 = 1000;
/// The settings key for the note-text font (D253). `""` (the default) is CommitMono.
pub const PROSE_FONT_KEY: &str = "fonts.prose";
/// SET-5: the two interface scale factors, stored as fractions and shown as percent. The contract
/// already declares `appearance.ui_scale`; `appearance.text_scale` is its type-only sibling.
pub const TEXT_SCALE_KEY: &str = "appearance.text_scale";
pub const UI_SCALE_KEY: &str = "appearance.ui_scale";
/// The neutral factor and the range the contract allows for both keys.
pub const DEFAULT_SCALE: f32 = 1.0;
pub const MIN_SCALE: f32 = 0.5;
pub const MAX_SCALE: f32 = 3.0;
/// How thick ordinary text is (owner, 2026-12-25): the three weights CommitMono ships in, and 500 when
/// nothing is chosen. Titles and bold text are 700 whatever this says.
pub const TEXT_WEIGHT_KEY: &str = "appearance.text_weight";
pub const TEXT_WEIGHTS: [u16; 3] = [400, 500, 700];
pub const DEFAULT_TEXT_WEIGHT: u16 = 500;

/// The interface scales a window draws with (SET-5). Fractions in the file, percent on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleSettings {
    /// Multiplies chrome and note text.
    pub text: f32,
    /// Multiplies text, spacing, control heights and radius.
    pub ui: f32,
    /// How thick ordinary text is drawn: one of [`TEXT_WEIGHTS`].
    pub weight: u16,
}

impl Default for ScaleSettings {
    fn default() -> Self {
        ScaleSettings {
            text: DEFAULT_SCALE,
            ui: DEFAULT_SCALE,
            weight: DEFAULT_TEXT_WEIGHT,
        }
    }
}

/// The existing settings text at `path`: empty when the file is missing, an error when it is there
/// but unreadable (including invalid UTF-8). A writer must never treat an unreadable file as empty:
/// doing so would replace the whole file with one key (the safe writers below always refused).
fn read_existing_settings(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `text` to `path` through a unique temporary file in the same folder, flushed to disk
/// before the rename and (where the platform allows it) the folder synced after it, so a crash
/// cannot leave a half-written file at `path`. The temporary name carries the process id and a
/// counter: two writers (or two threads of one writer) never share a temporary file.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("toml.tmp-{}-{n}", std::process::id()));
    let written = (|| -> Result<(), String> {
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return written;
    }
    // Best effort: make the rename itself survive a crash. Some filesystems cannot sync a folder.
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(dir_file) = std::fs::File::open(dir)
    {
        let _ = dir_file.sync_all();
    }
    written
}

fn scale_value(doc: &dyn SettingsDoc, key: &str) -> Option<f32> {
    match doc.get(key) {
        Some(Value::Float(v)) if v.is_finite() => Some((v as f32).clamp(MIN_SCALE, MAX_SCALE)),
        Some(Value::Int(v)) => Some((v as f32).clamp(MIN_SCALE, MAX_SCALE)),
        _ => None,
    }
}

/// The two scales in a settings file's text. A missing, mistyped or out-of-range value uses 1.0 for
/// that key, exactly like every other setting.
pub fn scale_in(text: &str) -> ScaleSettings {
    let Ok(doc) = parse_settings(text) else {
        return ScaleSettings::default();
    };
    ScaleSettings {
        text: scale_value(doc.as_ref(), TEXT_SCALE_KEY).unwrap_or(DEFAULT_SCALE),
        ui: scale_value(doc.as_ref(), UI_SCALE_KEY).unwrap_or(DEFAULT_SCALE),
        weight: match doc.get(TEXT_WEIGHT_KEY) {
            Some(Value::Int(v)) => TEXT_WEIGHTS
                .into_iter()
                .find(|w| i64::from(*w) == v)
                .unwrap_or(DEFAULT_TEXT_WEIGHT),
            _ => DEFAULT_TEXT_WEIGHT,
        },
    }
}

/// The two scales from the user's settings file.
pub fn scales() -> ScaleSettings {
    let Some(path) = user_settings_path() else {
        return ScaleSettings::default();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => scale_in(&text),
        Err(_) => ScaleSettings::default(),
    }
}

/// Writes one scale factor, clamped to the contract's range, preserving every other setting.
pub fn set_scale(key: &str, value: f32) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let text = settings_with_scale(&existing, key, value)?;
    write_atomic(&path, &text)
}

/// Writes the text weight, keeping every other setting. Only the three weights that ship are accepted.
pub fn set_text_weight(weight: u16) -> Result<(), String> {
    if !TEXT_WEIGHTS.contains(&weight) {
        return Err(format!("{weight} is not one of the text weights"));
    }
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    doc.set(TEXT_WEIGHT_KEY, Value::Int(i64::from(weight)));
    write_atomic(&path, &doc.to_toml())
}

/// `key` set to a clamped `value` in `existing`, with comments and unknown keys kept (SET-5).
pub fn settings_with_scale(existing: &str, key: &str, value: f32) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    let value = if value.is_finite() {
        value.clamp(MIN_SCALE, MAX_SCALE)
    } else {
        DEFAULT_SCALE
    };
    doc.set(key, Value::Float(value as f64));
    Ok(doc.to_toml())
}
/// The settings key that holds the recycle-bin retention period in seconds (item 8).
pub const TRASH_TTL_KEY: &str = "vault.trash_retention_secs";
/// Keep everything in the trash until the user empties it. Stored as `0`.
pub const TRASH_KEEP_ALWAYS: i64 = i64::MAX;
/// Nothing leaves the trash by itself until the user picks a period in Settings (D367): deleting a
/// file for good is never the app's own idea. It was 30 days.
pub const DEFAULT_TRASH_TTL_SECS: i64 = TRASH_KEEP_ALWAYS;

/// Version history settings (D268). Stored as `history.*`; the per-vault turn-on answer is not a
/// setting and lives in the vault's `.regolith/history.toml`.
pub const HISTORY_ENABLED_KEY: &str = "history.enabled";
/// D268 §7: create a repository at the vault root (`true`, the default) or do not use git (`false`).
pub const HISTORY_REPOSITORY_KEY: &str = "history.repository";
pub const HISTORY_VERSIONS_KEY: &str = "history.versions";
pub const HISTORY_SAVES_KEY: &str = "history.saves";
/// Whether a save also takes a version, so git follows the save system (owner, 2026-12-10).
pub const HISTORY_SYNC_SAVES_KEY: &str = "history.sync_saves";
pub const HISTORY_VERSION_IDLE_KEY: &str = "history.version_idle_minutes";
pub const HISTORY_SAVE_COALESCE_KEY: &str = "history.save_coalesce_seconds";
/// The approved defaults (2026-12-09): a version after ten minutes without an edit, and at most one
/// automatic save per thirty seconds.
pub const DEFAULT_HISTORY_VERSION_IDLE_MINUTES: u64 = 10;
pub const DEFAULT_HISTORY_SAVE_COALESCE_SECONDS: u64 = 30;

/// The Version history section of Settings, read from `settings.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistorySettings {
    /// Version history is on.
    pub enabled: bool,
    /// Create a repository at the vault root (`true`) or do not use git (`false`), D268 §7.
    pub repository: bool,
    /// Make versions.
    pub versions: bool,
    /// Take automatic saves.
    pub saves: bool,
    /// A save also takes a version (default `true`): git follows the save system. Off means saving
    /// touches the file only and git keeps its own schedule.
    pub sync_saves: bool,
    /// Minutes without an edit before a version, 1–120.
    pub version_idle_minutes: u64,
    /// Seconds between automatic saves, 10–300.
    pub save_coalesce_seconds: u64,
}

impl Default for HistorySettings {
    fn default() -> Self {
        HistorySettings {
            enabled: true,
            repository: true,
            versions: true,
            saves: true,
            sync_saves: true,
            version_idle_minutes: DEFAULT_HISTORY_VERSION_IDLE_MINUTES,
            save_coalesce_seconds: DEFAULT_HISTORY_SAVE_COALESCE_SECONDS,
        }
    }
}

/// The Version history settings in a settings file's text. A missing or out-of-range value uses the
/// default for that key, like every other setting.
pub fn history_settings_in(text: &str) -> HistorySettings {
    let mut out = HistorySettings::default();
    let Ok(doc) = parse_settings(text) else {
        return out;
    };
    if let Some(Value::Bool(b)) = doc.get(HISTORY_ENABLED_KEY) {
        out.enabled = b;
    }
    if let Some(Value::Bool(b)) = doc.get(HISTORY_REPOSITORY_KEY) {
        out.repository = b;
    }
    if let Some(Value::Bool(b)) = doc.get(HISTORY_VERSIONS_KEY) {
        out.versions = b;
    }
    if let Some(Value::Bool(b)) = doc.get(HISTORY_SAVES_KEY) {
        out.saves = b;
    }
    if let Some(Value::Bool(b)) = doc.get(HISTORY_SYNC_SAVES_KEY) {
        out.sync_saves = b;
    }
    if let Some(Value::Int(m)) = doc.get(HISTORY_VERSION_IDLE_KEY)
        && (1..=120).contains(&m)
    {
        out.version_idle_minutes = m as u64;
    }
    if let Some(Value::Int(s)) = doc.get(HISTORY_SAVE_COALESCE_KEY)
        && (10..=300).contains(&s)
    {
        out.save_coalesce_seconds = s as u64;
    }
    out
}

/// The settings file's text with one history key set, every other setting kept.
fn settings_with_history_value(text: &str, key: &str, value: Value) -> Result<String, String> {
    let mut doc = parse_settings(text).map_err(|e| e.to_string())?;
    doc.set(key, value);
    Ok(doc.to_toml())
}

/// Write one history key into the user's settings file, preserving every other setting.
pub fn set_history_value(key: &str, value: Value) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let text = settings_with_history_value(&existing, key, value)?;
    write_atomic(&path, &text)
}

/// The Version history settings from the user's settings file.
pub fn history_settings() -> HistorySettings {
    let Some(path) = user_settings_path() else {
        return HistorySettings::default();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => history_settings_in(&text),
        Err(_) => HistorySettings::default(),
    }
}

pub fn set_history_enabled(on: bool) -> Result<(), String> {
    set_history_value(HISTORY_ENABLED_KEY, Value::Bool(on))
}

/// Write the repository choice: `true` creates one at the vault root, `false` does not use git.
pub fn set_history_repository(create: bool) -> Result<(), String> {
    set_history_value(HISTORY_REPOSITORY_KEY, Value::Bool(create))
}

pub fn set_history_versions(on: bool) -> Result<(), String> {
    set_history_value(HISTORY_VERSIONS_KEY, Value::Bool(on))
}

pub fn set_history_saves(on: bool) -> Result<(), String> {
    set_history_value(HISTORY_SAVES_KEY, Value::Bool(on))
}

/// Tie the version history to saving (owner, 2026-12-10): a save then takes a version with it.
pub fn set_history_sync_saves(on: bool) -> Result<(), String> {
    set_history_value(HISTORY_SYNC_SAVES_KEY, Value::Bool(on))
}

/// Write the version interval in minutes, clamped to the approved 1–120 range.
pub fn set_history_version_idle_minutes(minutes: u64) -> Result<(), String> {
    let minutes = minutes.clamp(1, 120);
    set_history_value(HISTORY_VERSION_IDLE_KEY, Value::Int(minutes as i64))
}

/// Write the save throttle in seconds, clamped to the approved 10–300 range.
pub fn set_history_save_coalesce_seconds(seconds: u64) -> Result<(), String> {
    let seconds = seconds.clamp(10, 300);
    set_history_value(HISTORY_SAVE_COALESCE_KEY, Value::Int(seconds as i64))
}

/// The setting that turns OCR on for newly opened vaults (owner, 2026-12-24). The models are never
/// selectable: they always live in the fixed `<Data>/Models` folder (with `REGOLITH_OCR_DET` and
/// `REGOLITH_OCR_REC` kept as developer overrides). Legacy `ocr.detection_model` and
/// `ocr.recognition_model` keys are ignored.
pub const OCR_ENABLED_KEY: &str = "ocr.enabled";

/// The OCR configuration read from `settings.toml`, with the fixed model folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcrSettings {
    /// OCR runs only when enabled and both models are present.
    pub enabled: bool,
    /// Path of `text-detection.onnx`.
    pub detection: Option<std::path::PathBuf>,
    /// Path of `text-recognition.onnx`.
    pub recognition: Option<std::path::PathBuf>,
}

/// A model in the fixed `<Data>/Models` folder, when that file exists.
fn installed_model(name: &str) -> Option<std::path::PathBuf> {
    let path = crate::applog::models_dir()?.join(name);
    path.is_file().then_some(path)
}

/// Read the OCR settings; a missing or unparsable file is an empty configuration. The model folder is
/// fixed at `<Data>/Models`; `REGOLITH_OCR_DET` and `REGOLITH_OCR_REC` override it for the headless
/// harnesses. The old settings paths are deliberately not read.
pub fn ocr_settings() -> OcrSettings {
    let mut enabled = false;
    if let Some(path) = user_settings_path()
        && let Ok(text) = std::fs::read_to_string(path)
        && let Ok(doc) = parse_settings(&text)
        && let Some(Value::Bool(b)) = doc.get(OCR_ENABLED_KEY)
    {
        enabled = b;
    }
    let env_model = |name: &str, file: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| installed_model(file))
    };
    OcrSettings {
        enabled,
        detection: env_model("REGOLITH_OCR_DET", "text-detection.onnx"),
        recognition: env_model("REGOLITH_OCR_REC", "text-recognition.onnx"),
    }
}

/// Write the OCR enabled flag, preserving every other setting. The models stay in `<Data>/Models`.
pub fn set_ocr_enabled(enabled: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    doc.set(OCR_ENABLED_KEY, Value::Bool(enabled));
    write_atomic(&path, &doc.to_toml())
}

/// The extract cache size cap (Media 2, owner decision 2026-12-11: a user setting, 200 MB to
/// start). `0` means unbounded; a missing, invalid or negative value uses the default cap.
pub const EXTRACT_CACHE_MAX_MB_KEY: &str = "extract.cache_max_mb";

/// The cap from settings text, in bytes (the pure half of `extract_cache_max_bytes`, for tests).
pub fn extract_cache_max_bytes_in(text: &str) -> u64 {
    let Ok(doc) = parse_settings(text) else {
        return regolith_markdown_extract::DEFAULT_CACHE_MAX_BYTES;
    };
    match doc.get(EXTRACT_CACHE_MAX_MB_KEY) {
        Some(Value::Int(mb)) if (0..=1_000_000).contains(&mb) => (mb as u64) * 1024 * 1024,
        _ => regolith_markdown_extract::DEFAULT_CACHE_MAX_BYTES,
    }
}

/// The saved extract cache cap, in bytes. A missing or unparsable file uses the default.
pub fn extract_cache_max_bytes() -> u64 {
    let Some(path) = user_settings_path() else {
        return regolith_markdown_extract::DEFAULT_CACHE_MAX_BYTES;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return regolith_markdown_extract::DEFAULT_CACHE_MAX_BYTES;
    };
    extract_cache_max_bytes_in(&text)
}

/// The thumbnail cache size cap (same cap policy as the extract cap above, D321: a user setting,
/// 200 MB to start). `0` means unbounded; a missing, invalid or negative value uses the default cap.
pub const THUMBNAIL_CACHE_MAX_MB_KEY: &str = "thumbnails.cache_max_mb";

/// The default thumbnail cache cap in bytes: 200 MB, matching the extract default.
pub const DEFAULT_THUMBNAIL_CACHE_MAX_BYTES: u64 = 200 * 1024 * 1024;

/// The thumbnail cap from settings text, in bytes (the pure half of
/// `thumbnails_cache_max_bytes`, for tests).
pub fn thumbnails_cache_max_bytes_in(text: &str) -> u64 {
    let Ok(doc) = parse_settings(text) else {
        return DEFAULT_THUMBNAIL_CACHE_MAX_BYTES;
    };
    match doc.get(THUMBNAIL_CACHE_MAX_MB_KEY) {
        Some(Value::Int(mb)) if (0..=1_000_000).contains(&mb) => (mb as u64) * 1024 * 1024,
        _ => DEFAULT_THUMBNAIL_CACHE_MAX_BYTES,
    }
}

/// The saved thumbnail cache cap, in bytes. A missing or unparsable file uses the default.
pub fn thumbnails_cache_max_bytes() -> u64 {
    let Some(path) = user_settings_path() else {
        return DEFAULT_THUMBNAIL_CACHE_MAX_BYTES;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return DEFAULT_THUMBNAIL_CACHE_MAX_BYTES;
    };
    thumbnails_cache_max_bytes_in(&text)
}

/// The week start for date queries (Md 9a, owner decision 2026-12-11: a user setting,
/// Monday to start). `week_start = "sunday"` — full names and three-letter forms, any
/// case; a missing, invalid or non-text value uses Monday.
pub const WEEK_START_KEY: &str = "week_start";

/// The week start from settings text (the pure half of `week_start`, for tests).
pub fn week_start_in(text: &str) -> Weekday {
    let Ok(doc) = parse_settings(text) else {
        return Weekday::Monday;
    };
    match doc.get(WEEK_START_KEY) {
        Some(Value::Str(s)) => regolith_markdown_tasks::weekday_named(&s.trim().to_lowercase())
            .unwrap_or(Weekday::Monday),
        _ => Weekday::Monday,
    }
}

/// The saved week start for date queries. A missing or unparsable file uses Monday.
pub fn week_start() -> Weekday {
    let Some(path) = user_settings_path() else {
        return Weekday::Monday;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Weekday::Monday;
    };
    week_start_in(&text)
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
        Some(Value::Int(ms)) if (MIN_AUTOSAVE_MS as i64..=MAX_AUTOSAVE_MS as i64).contains(&ms) => {
            ms as u64
        }
        _ => DEFAULT_AUTOSAVE_MS,
    }
}

/// The saved spelling setting: `auto`, `off` or a language (`crate::spelling`).
pub fn spelling() -> String {
    user_settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or_else(
            || "auto".to_string(),
            |text| crate::spelling::setting_in(&text),
        )
}

/// Writes the spelling setting, keeping every other one.
pub fn set_spelling(setting: &str) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    doc.set(crate::spelling::KEY, Value::Str(setting.to_string()));
    write_atomic(&path, &doc.to_toml())
}

/// The autosave interval as the top-row toggle shows it, in the largest whole unit (D357):
/// `500 ms` below a second, `2 s`/`15 s` in whole seconds, `1 min` at a whole minute. A value
/// that is not whole in any larger unit keeps milliseconds rather than rounding.
pub fn autosave_interval_label(ms: u64) -> String {
    if ms != 0 && ms.is_multiple_of(60_000) {
        format!("{} min", ms / 60_000)
    } else if ms >= 1000 && ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

/// Writes the autosave delay, preserving every other setting (item 28).
pub fn set_autosave_ms(ms: u64) -> Result<(), String> {
    let ms = ms.clamp(MIN_AUTOSAVE_MS, MAX_AUTOSAVE_MS);
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    doc.set(AUTOSAVE_KEY, Value::Int(ms as i64));
    write_atomic(&path, &doc.to_toml())
}

/// The save-mode toggles in the top row (2026-12-10). Instant save is on by default and saves
/// one second after the last change; autosave waits the Settings interval. At most one of the two is
/// on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveMode {
    /// Save after the interval chosen in Settings.
    pub autosave: bool,
    /// Save one second after the last change, whatever Settings says.
    pub instant: bool,
}

impl Default for SaveMode {
    fn default() -> Self {
        SaveMode {
            autosave: false,
            instant: true,
        }
    }
}

/// The save mode in a settings file's text. A missing or mistyped key uses its own default, so a bad
/// value never turns both toggles off. A file that says `autosave = true` and nothing about instant
/// save is a choice of autosave. A hand-edited file that has both on reads as instant save only,
/// because the two are exclusive.
pub fn save_mode_in(text: &str) -> SaveMode {
    let mut out = SaveMode::default();
    let Ok(doc) = parse_settings(text) else {
        return out;
    };
    if let Some(Value::Bool(on)) = doc.get(AUTOSAVE_ON_KEY) {
        out.autosave = on;
    }
    if let Some(Value::Bool(on)) = doc.get(INSTANT_SAVE_KEY) {
        out.instant = on;
    } else if out.autosave {
        out.instant = false;
    }
    if out.autosave && out.instant {
        out.autosave = false;
    }
    out
}

/// The save mode from the user's settings file.
pub fn save_mode() -> SaveMode {
    user_settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| save_mode_in(&text))
        .unwrap_or_default()
}

/// A settings file's text with both save-mode keys set, every other setting kept. Turning one on
/// turns the other off here as well, so the file itself can never hold two on (2026-12-10).
pub fn settings_with_save_mode(
    existing: &str,
    autosave: bool,
    instant: bool,
) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    let (autosave, instant) = if instant {
        (false, true)
    } else {
        (autosave, false)
    };
    doc.set(AUTOSAVE_ON_KEY, Value::Bool(autosave));
    doc.set(INSTANT_SAVE_KEY, Value::Bool(instant));
    Ok(doc.to_toml())
}

/// Writes both save-mode keys in one atomic rename, preserving every other setting (2026-12-10).
pub fn set_save_mode(autosave: bool, instant: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let text = settings_with_save_mode(&existing, autosave, instant)?;
    write_atomic(&path, &text)
}

/// The order of the file tree in a settings file's text; A to Z when it is missing or unknown.
pub fn tree_sort_in(text: &str) -> TreeSort {
    match parse_settings(text)
        .ok()
        .and_then(|doc| doc.get(TREE_SORT_KEY))
    {
        Some(Value::Str(id)) => TreeSort::from_id(id.trim()),
        _ => TreeSort::default(),
    }
}

/// The order of the file tree from the user's settings file.
pub fn tree_sort() -> TreeSort {
    user_settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| tree_sort_in(&text))
        .unwrap_or_default()
}

/// Keeps the order of the file tree, and every other setting as it is.
pub fn set_tree_sort(sort: TreeSort) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let mut doc = parse_settings(&read_existing_settings(&path)?).map_err(|e| e.to_string())?;
    doc.set(TREE_SORT_KEY, Value::Str(sort.id().to_string()));
    write_atomic(&path, &doc.to_toml())
}

/// The note-text font in a settings file's text: the stored family, or `""` for CommitMono (D253).
pub fn prose_font_in(text: &str) -> String {
    match parse_settings(text)
        .ok()
        .and_then(|doc| doc.get(PROSE_FONT_KEY))
    {
        Some(Value::Str(family)) => family.trim().to_string(),
        _ => String::new(),
    }
}

/// A settings file's text with the note-text font set, every other setting kept (D253).
pub fn settings_with_prose_font(text: &str, family: &str) -> Result<String, String> {
    let mut doc = parse_settings(text).map_err(|e| e.to_string())?;
    doc.set(PROSE_FONT_KEY, Value::Str(family.trim().to_string()));
    Ok(doc.to_toml())
}

/// The note-text font from `settings.toml`: a family name, or `""` for CommitMono (D253).
pub fn prose_font() -> String {
    user_settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| prose_font_in(&text))
        .unwrap_or_default()
}

/// Writes the note-text font, preserving every other setting (D253).
pub fn set_prose_font(family: &str) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let text = settings_with_prose_font(&existing, family)?;
    write_atomic(&path, &text)
}

/// The recycle-bin retention period: one hour to one year, or [`TRASH_KEEP_ALWAYS`] (item 8, D367).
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
        _ => TRASH_KEEP_ALWAYS,
    }
}

/// Writes the recycle-bin retention period, preserving every other setting (item 8).
pub fn set_trash_ttl_secs(secs: i64) -> Result<(), String> {
    let secs = if secs == TRASH_KEEP_ALWAYS {
        0
    } else {
        secs.clamp(3600, 365 * 24 * 3600)
    };
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let mut doc = parse_settings(&existing).map_err(|e| e.to_string())?;
    doc.set(TRASH_TTL_KEY, Value::Int(secs));
    write_atomic(&path, &doc.to_toml())
}

/// Whether the window starts dark. D213 makes the app dark only, so this is always true; the
/// argument is kept so old callers and captures do not change.
pub fn starts_dark(_flag_dark: bool, _saved: Option<&str>) -> bool {
    true
}

/// The mode named in the settings file. D213 makes the app dark only: a saved `light` or `auto`
/// is migrated to dark, and a missing key is dark too.
pub fn theme_mode(_saved: Option<&str>) -> ThemeMode {
    ThemeMode::Dark
}

/// The saved mode in the settings file at `path`.
pub fn saved_theme_mode_at(path: &Path) -> ThemeMode {
    theme_mode(saved_theme_at(path).as_deref())
}

/// The saved mode in the user's settings file.
pub fn saved_theme_mode() -> ThemeMode {
    theme_mode(saved_theme().as_deref())
}

/// Whether a mode shows dark pages. D213: always, whatever the system does.
pub fn dark_for(_mode: ThemeMode, _system_dark: bool) -> bool {
    true
}

/// The mode's text for the settings file. D213: always `dark`.
pub fn mode_text(_mode: ThemeMode) -> &'static str {
    "dark"
}

/// The settings text with `appearance.theme` set to `mode`. Everything else is kept. Fails, and changes
/// nothing, when the existing text does not parse.
pub fn settings_with_theme_mode(existing: &str, mode: ThemeMode) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    doc.set(THEME_KEY, Value::Str(mode_text(mode).to_string()));
    Ok(doc.to_toml())
}

/// Writes `mode` into the settings file at `path`, atomically (REQ-SET-2).
pub fn save_theme_mode_at(path: &Path, mode: ThemeMode) -> Result<(), String> {
    let existing = read_existing_settings(path)?;
    let text = settings_with_theme_mode(&existing, mode)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    write_atomic(path, &text)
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
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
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
    let existing = read_existing_settings(path)?;
    let text = settings_with_theme(&existing, dark)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    write_atomic(path, &text)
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
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    doc.set(HIGH_CONTRAST_KEY, Value::Bool(high));
    Ok(doc.to_toml())
}

/// Saves the high-contrast request in the user's settings file, atomically.
pub fn save_high_contrast(high: bool) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    let existing = read_existing_settings(&path)?;
    let text = settings_with_high_contrast(&existing, high)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    write_atomic(&path, &text)
}

/// The settings key that records the file a theme was loaded from (D150). The saved copy of the theme itself
/// lives beside `settings.toml`, so the app keeps working after the source file is moved.
pub const THEME_FILE_KEY: &str = "appearance.theme_file";

/// The value of `appearance.theme_file` in settings text.
pub fn theme_file_setting(existing: &str) -> Option<String> {
    let doc = parse_settings(existing).ok()?;
    match doc.get(THEME_FILE_KEY) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

/// Settings text with the loaded theme's path recorded, or with the key removed when there is no custom theme.
pub fn settings_with_theme_file(existing: &str, path: Option<&str>) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    match path {
        Some(p) => doc.set(THEME_FILE_KEY, Value::Str(p.to_string())),
        None => {
            doc.remove(THEME_FILE_KEY);
        }
    }
    Ok(doc.to_toml())
}

/// Writes the chosen theme file into the settings file at `path`, atomically.
pub fn save_theme_file_at(settings: &Path, file: Option<&Path>) -> Result<(), String> {
    let existing = read_existing_settings(settings)?;
    let file_text = match file {
        Some(p) => Some(
            p.to_str()
                .ok_or_else(|| format!("{} is not valid UTF-8 text", p.display()))?,
        ),
        None => None,
    };
    let text = settings_with_theme_file(&existing, file_text)
        .map_err(|e| format!("{} does not parse: {e}", settings.display()))?;
    write_atomic(settings, &text)
}

/// Records the loaded theme file in the user's settings.
pub fn save_theme_file(file: Option<&Path>) -> Result<(), String> {
    let path = user_settings_path().ok_or_else(|| "there is no state folder".to_string())?;
    save_theme_file_at(&path, file)
}

/// The file a theme was loaded from, as recorded in settings.
pub fn saved_theme_file() -> Option<PathBuf> {
    let path = user_settings_path()?;
    theme_file_setting(&std::fs::read_to_string(path).ok()?).map(PathBuf::from)
}

/// The private copy of a loaded or edited theme, beside the settings file at `settings`.
pub fn custom_theme_path_at(settings: &Path) -> PathBuf {
    settings
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("custom-theme.toml")
}

/// The private copy of a loaded or edited theme, inside the application state folder
/// (`<Data>/State/custom-theme.toml`).
pub fn custom_theme_path() -> Option<PathBuf> {
    Some(crate::applog::state_dir()?.join("custom-theme.toml"))
}

/// Write a theme as its private copy beside `settings` (the pure helper tests use), atomically.
/// Returns the path written.
pub fn save_custom_theme_at(settings: &Path, text: &str) -> Result<PathBuf, String> {
    let path = custom_theme_path_at(settings);
    write_atomic(&path, text)?;
    Ok(path)
}

/// Write a theme as its private copy in `<Data>/State`, atomically. Returns the path written.
pub fn save_custom_theme(text: &str) -> Result<PathBuf, String> {
    let path = custom_theme_path().ok_or_else(|| "there is no state folder".to_string())?;
    write_atomic(&path, text)?;
    Ok(path)
}

/// Remove a saved custom theme and its settings entry, going back to the built-ins (D150).
pub fn clear_custom_theme() -> Result<(), String> {
    if let Some(path) = custom_theme_path()
        && path.exists()
    {
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    save_theme_file(None)
}

/// Load the private custom theme beside `settings` (the pure helper tests use).
pub fn load_custom_theme_at(settings: &Path) -> Result<Option<Theme>, String> {
    load_theme_file(&custom_theme_path_at(settings))
}

/// Load the private custom theme at `path`. A missing file is no theme; a bad file is reported rather
/// than silently replaced, so an invalid edit can never flip the appearance without the person seeing why.
fn load_theme_file(path: &Path) -> Result<Option<Theme>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let theme = theme_from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let problems = validate_theme(&theme);
    if !problems.is_empty() {
        return Err(format!("{}: {}", path.display(), problem_list(&problems)));
    }
    Ok(Some(theme))
}

/// The problems of a theme as one line of plain words.
pub fn problem_list(problems: &[regolith_markdown_app_model::ThemeProblem]) -> String {
    let texts: Vec<String> = problems.iter().map(ToString::to_string).collect();
    texts.join("; ")
}

/// Load the private custom theme from `<Data>/State`.
pub fn load_custom_theme() -> Result<Option<Theme>, String> {
    let Some(path) = custom_theme_path() else {
        return Ok(None);
    };
    load_theme_file(&path)
}

/// Reads `#rrggbb`, `#rgb`, or the same with an alpha channel (`#rrggbbaa`, `#rgba`). `None` for anything
/// else. The alpha form is needed to edit the translucent `selection` token of a theme (D150).
pub fn parse_hex_color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    // Slicing by byte below would panic on a multi-byte character (#éé is four bytes).
    if !hex.is_ascii() {
        return None;
    }
    let expand = |h: &str| -> Option<u8> { u8::from_str_radix(h, 16).ok() };
    let (r, g, b, a) = match hex.len() {
        3 | 4 => (
            expand(&hex[0..1])? * 17,
            expand(&hex[1..2])? * 17,
            expand(&hex[2..3])? * 17,
            if hex.len() == 4 {
                expand(&hex[3..4])? * 17
            } else {
                255
            },
        ),
        6 | 8 => (
            expand(&hex[0..2])?,
            expand(&hex[2..4])?,
            expand(&hex[4..6])?,
            if hex.len() == 8 {
                expand(&hex[6..8])?
            } else {
                255
            },
        ),
        _ => return None,
    };
    Some(Rgba { r, g, b, a })
}

/// Writes a colour as `#rrggbb`, or `#rrggbbaa` when it is translucent, as the theme files expect.
pub fn hex_color(color: Rgba) -> String {
    if color.a == 255 {
        format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.r, color.g, color.b, color.a
        )
    }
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
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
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
    let existing = read_existing_settings(&path)?;
    let text = settings_with_accent(&existing, accent)
        .map_err(|e| format!("{} does not parse: {e}", path.display()))?;
    write_atomic(&path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn history_settings_default_and_round_trip() {
        let defaults = HistorySettings::default();
        assert!(defaults.enabled && defaults.versions && defaults.saves);
        assert!(
            defaults.repository,
            "D268 §7: create a repository by default"
        );
        assert_eq!(defaults.version_idle_minutes, 10);
        assert_eq!(defaults.save_coalesce_seconds, 30);
        let text = "history.enabled = false\nhistory.repository = false\nhistory.version_idle_minutes = 45\nhistory.save_coalesce_seconds = 120\n";
        let read = history_settings_in(text);
        assert!(!read.enabled);
        assert!(!read.repository, "Don't use git is remembered");
        assert!(read.versions && read.saves);
        assert_eq!(read.version_idle_minutes, 45);
        assert_eq!(read.save_coalesce_seconds, 120);
        // Out-of-range values fall back to the default for that key, not to zero.
        let odd = history_settings_in(
            "history.version_idle_minutes = 0\nhistory.save_coalesce_seconds = 9999\n",
        );
        assert_eq!(odd.version_idle_minutes, 10);
        assert_eq!(odd.save_coalesce_seconds, 30);
    }

    #[test]
    fn extract_cache_cap_defaults_to_200mb_and_reads_the_setting() {
        // Media 2 (owner): a user setting (extract.cache_max_mb), 200 MB to start; 0 = unbounded.
        assert_eq!(extract_cache_max_bytes_in(""), 200 * 1024 * 1024);
        assert_eq!(
            extract_cache_max_bytes_in("extract.cache_max_mb = 50\n"),
            50 * 1024 * 1024
        );
        assert_eq!(extract_cache_max_bytes_in("extract.cache_max_mb = 0\n"), 0);
        assert_eq!(
            extract_cache_max_bytes_in("extract.cache_max_mb = -3\n"),
            200 * 1024 * 1024,
            "a negative value is invalid and falls back to the default"
        );
    }

    #[test]
    fn thumbnails_cache_cap_defaults_to_200mb_and_reads_the_setting() {
        // The thumbnail cap follows the extract cap's policy (D321): a user setting
        // (thumbnails.cache_max_mb), 200 MB to start; 0 = unbounded.
        assert_eq!(thumbnails_cache_max_bytes_in(""), 200 * 1024 * 1024);
        assert_eq!(
            thumbnails_cache_max_bytes_in("thumbnails.cache_max_mb = 50\n"),
            50 * 1024 * 1024
        );
        assert_eq!(
            thumbnails_cache_max_bytes_in("thumbnails.cache_max_mb = 0\n"),
            0
        );
        assert_eq!(
            thumbnails_cache_max_bytes_in("thumbnails.cache_max_mb = -3\n"),
            200 * 1024 * 1024,
            "a negative value is invalid and falls back to the default"
        );
        assert_eq!(
            thumbnails_cache_max_bytes_in("thumbnails.cache_max_mb = \"lots\"\n"),
            200 * 1024 * 1024,
            "a non-numeric value is invalid and falls back to the default"
        );
    }

    #[test]
    fn week_start_defaults_to_monday_and_reads_the_setting() {
        // Md 9a (owner): a user setting (week_start), Monday to start; anything invalid
        // or missing falls back to Monday.
        assert_eq!(week_start_in(""), Weekday::Monday);
        assert_eq!(week_start_in("week_start = \"sunday\"\n"), Weekday::Sunday);
        assert_eq!(week_start_in("week_start = \"Sun\"\n"), Weekday::Sunday);
        assert_eq!(
            week_start_in("week_start = \"SATURDAY\"\n"),
            Weekday::Saturday
        );
        assert_eq!(
            week_start_in("week_start = \"funday\"\n"),
            Weekday::Monday,
            "an unknown weekday name falls back to Monday"
        );
        assert_eq!(
            week_start_in("week_start = 3\n"),
            Weekday::Monday,
            "a non-text value falls back to Monday"
        );
    }

    #[test]
    fn a_history_key_is_written_without_losing_the_others() {
        let original = "appearance.theme = \"dark\"\nhistory.enabled = true\n";
        let text = settings_with_history_value(original, HISTORY_VERSIONS_KEY, Value::Bool(false))
            .expect("write");
        let read = history_settings_in(&text);
        assert!(!read.versions);
        assert!(read.enabled);
        assert_eq!(theme_setting(&text).as_deref(), Some("dark"));
    }

    #[test]
    fn the_save_mode_round_trips_defaults_and_falls_back() {
        // Owner, 2026-12-25: instant save is on by default and autosave waits five minutes.
        let default = SaveMode::default();
        assert!(!default.autosave && default.instant);
        assert_eq!(DEFAULT_AUTOSAVE_MS, 5 * 60 * 1000);
        assert_eq!(
            save_mode_in(""),
            SaveMode {
                autosave: false,
                instant: true
            }
        );
        // A choice made before the default changed is kept.
        let chosen = save_mode_in("[editor]\nautosave = true\n");
        assert!(chosen.autosave && !chosen.instant, "{chosen:?}");
        // Round trip through the writer, which keeps the other settings untouched.
        let original = "[editor]\nautosave_ms = 5000\n";
        let instant = settings_with_save_mode(original, false, true).expect("write");
        let read = save_mode_in(&instant);
        assert!(!read.autosave && read.instant, "{read:?}");
        assert!(instant.contains("autosave_ms = 5000"), "{instant}");
        let autosave = settings_with_save_mode(&instant, true, false).expect("write");
        let read = save_mode_in(&autosave);
        assert!(read.autosave && !read.instant, "{read:?}");
        // Both off is a state the file can hold.
        let off = settings_with_save_mode(&autosave, false, false).expect("write");
        let read = save_mode_in(&off);
        assert!(!read.autosave && !read.instant, "{read:?}");
        // An invalid value falls back to that key's default, never to "off".
        let bad = save_mode_in("[editor]\nautosave = \"yes\"\ninstant_save = 1\n");
        assert!(!bad.autosave && bad.instant, "{bad:?}");
        let half_bad = save_mode_in("[editor]\nautosave = false\ninstant_save = \"on\"\n");
        assert!(!half_bad.autosave && half_bad.instant, "{half_bad:?}");
        let off = save_mode_in("[editor]\nautosave = false\ninstant_save = false\n");
        assert!(!off.autosave && !off.instant, "{off:?}");
        // A hand-edited file with both on reads as instant save only: the two are exclusive.
        let both = save_mode_in("[editor]\nautosave = true\ninstant_save = true\n");
        assert!(!both.autosave && both.instant, "{both:?}");
    }

    #[test]
    fn the_autosave_interval_label_uses_the_largest_whole_unit() {
        // D357: the toggle shows its interval in brackets, whole units only.
        assert_eq!(autosave_interval_label(250), "250 ms");
        assert_eq!(autosave_interval_label(500), "500 ms");
        assert_eq!(autosave_interval_label(2000), "2 s");
        assert_eq!(autosave_interval_label(5000), "5 s");
        assert_eq!(autosave_interval_label(15_000), "15 s");
        assert_eq!(autosave_interval_label(60_000), "1 min");
        assert_eq!(autosave_interval_label(120_000), "2 min");
        // Not whole in any larger unit: milliseconds, never rounded.
        assert_eq!(autosave_interval_label(2500), "2500 ms");
    }

    #[test]
    fn a_missing_or_legacy_setting_is_dark() {
        // D213: dark only. Nothing is chosen from the system or a saved light mode.
        assert_eq!(theme_mode(None), ThemeMode::Dark);
        assert_eq!(theme_mode(Some("auto")), ThemeMode::Dark);
        assert_eq!(theme_mode(Some("light")), ThemeMode::Dark);
        assert_eq!(theme_mode(Some("dark")), ThemeMode::Dark);
        assert!(dark_for(ThemeMode::Light, true));
        assert!(dark_for(ThemeMode::Dark, false));
        assert!(dark_for(ThemeMode::Auto, true));
        assert!(dark_for(ThemeMode::Auto, false));
    }

    #[test]
    fn the_interface_scales_default_to_one_and_clamp() {
        // SET-5: a missing, mistyped or out-of-range key uses 100 % for that key only.
        assert_eq!(scale_in(""), ScaleSettings::default());
        let both = scale_in("[appearance]\ntext_scale = 1.25\nui_scale = 0.9\n");
        assert_eq!(
            both,
            ScaleSettings {
                text: 1.25,
                ui: 0.9,
                weight: 500
            }
        );
        // Out of range clamps to the contract's ends rather than falling back.
        let high = scale_in("[appearance]\ntext_scale = 9.0\nui_scale = 0.1\n");
        assert_eq!(
            high,
            ScaleSettings {
                text: 3.0,
                ui: 0.5,
                weight: 500
            }
        );
        // A wrong type is the default for that key and does not drag the other one.
        let mistyped = scale_in("[appearance]\ntext_scale = \"big\"\nui_scale = 1.1\n");
        assert_eq!(
            mistyped,
            ScaleSettings {
                text: 1.0,
                ui: 1.1,
                weight: 500
            }
        );
        // An integer is a usable number for a Float setting (the contract's own check accepts it).
        let integer = scale_in("[appearance]\ntext_scale = 2\nui_scale = 1\n");
        assert_eq!(
            integer,
            ScaleSettings {
                text: 2.0,
                ui: 1.0,
                weight: 500
            }
        );
        // A non-finite value is the default, never a NaN the layout then multiplies by.
        let non_finite = scale_in("[appearance]\ntext_scale = NaN\nui_scale = inf\n");
        assert_eq!(non_finite, ScaleSettings::default());
    }

    #[test]
    fn the_note_font_round_trips_and_defaults_to_commitmono() {
        assert_eq!(prose_font_in(""), "");
        assert_eq!(prose_font_in("[editor]\nautosave_ms = 2000\n"), "");
        let original = "[editor]\nautosave_ms = 5000\n";
        let serif = settings_with_prose_font(original, "serif").expect("set");
        assert_eq!(prose_font_in(&serif), "serif");
        assert!(serif.contains("autosave_ms = 5000"), "{serif}");
        let custom = settings_with_prose_font(&serif, "  Noto Serif  ").expect("set");
        assert_eq!(prose_font_in(&custom), "Noto Serif");
        let back = settings_with_prose_font(&custom, "").expect("reset");
        assert_eq!(prose_font_in(&back), "");
    }

    #[test]
    fn writing_a_mode_keeps_the_other_settings() {
        let original = "appearance.theme = \"light\"\n[editor]\nfont = \"Inter\"\n";
        let text = settings_with_theme_mode(original, ThemeMode::Auto).unwrap();
        assert_eq!(theme_setting(&text).as_deref(), Some("dark"));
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
        assert_eq!(
            parse_hex_color("#éé"),
            None,
            "multi-byte text must not panic"
        );
    }

    #[test]
    fn a_translucent_token_can_be_edited_without_losing_its_alpha() {
        let color = parse_hex_color("#b3d4ff80").expect("eight digits");
        assert_eq!(
            color,
            Rgba {
                a: 128,
                ..parse_hex_color("#b3d4ff").unwrap()
            }
        );
        assert_eq!(hex_color(color), "#b3d4ff80");
        assert_eq!(
            parse_hex_color("#abc8"),
            Some(Rgba {
                a: 136,
                ..parse_hex_color("#aabbcc").unwrap()
            })
        );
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
    fn a_theme_file_choice_is_saved_and_can_be_cleared_without_touching_other_keys() {
        let original = "appearance.theme = \"dark\"\n[editor]\nfont = \"Inter\"\n";
        let text = settings_with_theme_file(original, Some("/home/me/paper.toml")).unwrap();
        assert_eq!(
            theme_file_setting(&text).as_deref(),
            Some("/home/me/paper.toml")
        );
        assert_eq!(theme_setting(&text).as_deref(), Some("dark"));
        assert!(text.contains("font = \"Inter\""));
        let cleared = settings_with_theme_file(&text, None).unwrap();
        assert_eq!(theme_file_setting(&cleared), None);
        assert_eq!(theme_setting(&cleared).as_deref(), Some("dark"));
    }

    #[test]
    fn a_damaged_settings_file_is_not_overwritten() {
        let base = scratch_root();
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join(format!("regolith-theme-bad-{}.toml", std::process::id()));
        std::fs::write(&path, "not toml = = =").unwrap();
        assert!(save_theme_mode_at(&path, ThemeMode::Dark).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not toml = = =");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn an_unreadable_settings_file_is_an_error_not_an_empty_one() {
        let base = scratch_root();
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join(format!("regolith-theme-utf8-{}.toml", std::process::id()));
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(read_existing_settings(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), vec![0xff, 0xfe]);
        std::fs::remove_file(&path).unwrap();
        write_atomic(&path, "x = 1\n").expect("write");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x = 1\n");
        std::fs::remove_file(&path).unwrap();
    }

    /// T12: every setting the pages write is read back, one write keeps the others, and a file that does not
    /// parse is left alone. The functions use the user's own settings file, so the test runs itself again as a
    /// child process with a state folder of its own.
    #[test]
    fn every_saved_setting_reads_back() {
        const CHILD: &str = "REGOLITH_TEST_SETTINGS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let dir =
                regolith_markdown_testkit::tempdir::TempDir::new("settings").expect("a folder");
            let done = std::process::Command::new(std::env::current_exe().expect("this test"))
                .args([
                    "--exact",
                    "themepref::tests::every_saved_setting_reads_back",
                ])
                .args(["--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .env("XDG_STATE_HOME", dir.path())
                .env("LOCALAPPDATA", dir.path())
                .env_remove("REGOLITH_OCR_DET")
                .env_remove("REGOLITH_OCR_REC")
                .env_remove("REGOLITH_DATA_DIR")
                .output()
                .expect("started");
            let said = String::from_utf8_lossy(&done.stdout);
            assert!(
                done.status.success(),
                "{said}{}",
                String::from_utf8_lossy(&done.stderr)
            );
            assert!(said.contains("1 passed"), "the child ran the test: {said}");
            return;
        }
        let path = user_settings_path().expect("a state folder");
        assert!(!path.exists(), "a folder of its own");
        // Without a file: the defaults.
        assert_eq!(history_settings(), HistorySettings::default());
        assert_eq!(ocr_settings(), OcrSettings::default());
        assert_eq!(
            (autosave_ms(), trash_ttl_secs()),
            (DEFAULT_AUTOSAVE_MS, DEFAULT_TRASH_TTL_SECS)
        );
        assert_eq!((prose_font().as_str(), spelling().as_str()), ("", "auto"));

        let ok = |result: Result<(), String>| result.expect("written");
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
        std::fs::write(
            &path,
            "# mine\n[own]\nkey = 1 # kept\nocr.detection_model = \"/legacy/det.onnx\"\nocr.recognition_model = \"/legacy/rec.onnx\"\n",
        )
        .expect("written");
        ok(set_history_enabled(false));
        ok(set_history_repository(false));
        ok(set_history_versions(false));
        ok(set_history_saves(false));
        ok(set_history_sync_saves(false));
        ok(set_history_version_idle_minutes(500));
        ok(set_history_save_coalesce_seconds(1));
        ok(set_ocr_enabled(true));
        ok(set_autosave_ms(5_000));
        ok(set_spelling("en_GB"));
        ok(set_prose_font(" Charter "));
        ok(set_trash_ttl_secs(1));
        ok(set_scale(crate::themepref::UI_SCALE_KEY, 1.25));
        ok(set_save_mode(true, false));
        ok(set_text_weight(700));
        assert!(set_text_weight(600).is_err(), "600 does not ship");
        assert_eq!(
            history_settings(),
            HistorySettings {
                enabled: false,
                repository: false,
                versions: false,
                saves: false,
                sync_saves: false,
                version_idle_minutes: 120,
                save_coalesce_seconds: 10,
            }
        );
        let ocr = ocr_settings();
        assert!(ocr.enabled);
        assert_eq!(ocr.detection, None, "legacy model paths are ignored");
        assert_eq!(ocr.recognition, None, "legacy model paths are ignored");
        let models = crate::applog::models_dir().expect("a fixed models folder");
        std::fs::create_dir_all(&models).expect("models folder");
        std::fs::write(models.join("text-detection.onnx"), b"det").expect("det model");
        std::fs::write(models.join("text-recognition.onnx"), b"rec").expect("rec model");
        let ocr = ocr_settings();
        assert_eq!(
            ocr.detection.as_deref(),
            Some(models.join("text-detection.onnx").as_path())
        );
        assert_eq!(
            ocr.recognition.as_deref(),
            Some(models.join("text-recognition.onnx").as_path())
        );
        assert_eq!((autosave_ms(), trash_ttl_secs()), (5_000, 3_600));
        assert_eq!(
            (prose_font().as_str(), spelling().as_str()),
            ("Charter", "en_GB")
        );
        assert_eq!((scales().ui, scales().weight), (1.25, 700));
        ok(set_trash_ttl_secs(TRASH_KEEP_ALWAYS));
        assert_eq!(trash_ttl_secs(), TRASH_KEEP_ALWAYS);
        assert_eq!(
            save_mode(),
            save_mode_in(&std::fs::read_to_string(&path).expect("read"))
        );
        assert_ne!(save_mode(), save_mode_in(""), "not the default");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(
            text.starts_with("# mine\n") && text.contains("[own]\nkey = 1 # kept\n"),
            "{text}"
        );

        // A theme of one's own, and back.
        let theme = regolith_markdown_app_model::builtin_themes().remove(0);
        let copy =
            save_custom_theme(&regolith_markdown_app_model::theme_to_toml(&theme)).expect("kept");
        assert!(copy.is_file());
        assert_eq!(
            copy,
            crate::applog::state_dir()
                .expect("a state folder")
                .join("custom-theme.toml"),
            "the custom theme lives inside Data/State"
        );
        assert_eq!(load_custom_theme(), Ok(Some(theme)));
        ok(clear_custom_theme());
        assert_eq!(load_custom_theme(), Ok(None));

        // Broken by hand: nothing is written over it, and the defaults are used.
        std::fs::write(&path, "[history\nenabled = false").expect("written");
        for result in [
            set_history_enabled(true),
            set_ocr_enabled(false),
            set_autosave_ms(1_000),
            set_spelling("off"),
            set_prose_font("x"),
            set_trash_ttl_secs(7_200),
            set_save_mode(true, false),
        ] {
            assert!(result.is_err());
        }
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "[history\nenabled = false"
        );
        assert_eq!(history_settings(), HistorySettings::default());
    }
}
