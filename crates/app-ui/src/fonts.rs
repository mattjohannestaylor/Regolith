//! Font stacks and the reading width (REQ-VIS-3, REQ-SET-3, D181). CommitMonoV143 is bundled and
//! is the default for the interface, prose and code; each setting still overrides its own role.

/// The family name inside the bundled CommitMonoV143 OTF files (D181). The release directory is
/// `CommitMonoV143`, but the static faces call the family `CommitMono`; the variable font file calls
/// itself `CommitMonoV143` and its default instance is very light, so the bundled faces are the
/// static 400 and 700 cuts.
pub const BUNDLED_FONT_FAMILY: &str = "CommitMono";

/// Families tried in order when the user chose no UI or prose font (D181).
pub const DEFAULT_STACK: [&str; 4] = [BUNDLED_FONT_FAMILY, "Noto Sans", "system-ui", "sans-serif"];

/// Families tried in order when the user chose no code font (D181).
pub const MONOSPACE_STACK: [&str; 4] = [
    BUNDLED_FONT_FAMILY,
    "DejaVu Sans Mono",
    "ui-monospace",
    "monospace",
];

fn stack(setting: &str, fallback: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chosen = setting.trim();
    if !chosen.is_empty() {
        out.push(chosen.to_string());
    }
    out.extend(fallback.iter().map(|f| f.to_string()));
    out
}

/// The interface font stack for the setting `fonts.ui`: the chosen family first, then fallbacks.
pub fn ui_font_stack(setting: &str) -> Vec<String> {
    stack(setting, &DEFAULT_STACK)
}

/// The prose font stack for `fonts.prose`.
pub fn prose_font_stack(setting: &str) -> Vec<String> {
    stack(setting, &DEFAULT_STACK)
}

/// The code font stack for `fonts.code`.
pub fn code_font_stack(setting: &str) -> Vec<String> {
    stack(setting, &MONOSPACE_STACK)
}

/// The readable line length in characters for `editor.line_length`: `None` for no limit (0 or
/// less), at most 400 `[A]`.
pub fn line_length_chars(setting: i64) -> Option<u32> {
    if setting <= 0 {
        None
    } else {
        Some(setting.min(400) as u32)
    }
}
