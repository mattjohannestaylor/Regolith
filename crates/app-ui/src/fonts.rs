//! Font stacks and the reading width (REQ-VIS-3, REQ-SET-3). The three fonts are chosen
//! independently; the default interface font is proportional, and a monospace interface stays
//! possible because the user can pick any family.

/// Proportional families tried in order when the user chose none.
pub const PROPORTIONAL_STACK: [&str; 4] = ["Inter", "Noto Sans", "system-ui", "sans-serif"];

/// Monospace families tried in order when the user chose none.
pub const MONOSPACE_STACK: [&str; 4] = [
    "JetBrains Mono",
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

/// The interface font stack for the setting `fonts.ui`: the chosen family first, then proportional
/// fallbacks.
pub fn ui_font_stack(setting: &str) -> Vec<String> {
    stack(setting, &PROPORTIONAL_STACK)
}

/// The prose font stack for `fonts.prose`.
pub fn prose_font_stack(setting: &str) -> Vec<String> {
    stack(setting, &PROPORTIONAL_STACK)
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
