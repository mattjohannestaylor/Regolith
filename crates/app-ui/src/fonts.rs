//! Font stacks and the reading width (REQ-VIS-3, REQ-SET-3, D181). CommitMonoV143 is bundled and
//! is the default for the interface, prose and code; each setting still overrides its own role.

/// The family name inside the bundled CommitMonoV143 OTF files (D181). The release directory is
/// `CommitMonoV143`, but the static faces call the family `CommitMono`; the variable font file calls
/// itself `CommitMonoV143` and its default instance is very light, so the bundled faces are the
/// static 400 and 700 cuts.
pub const BUNDLED_FONT_FAMILY: &str = "CommitMono";

/// Families tried in order when the user chose no UI or prose font (D181).
pub const DEFAULT_STACK: [&str; 4] = [BUNDLED_FONT_FAMILY, "Noto Sans", "system-ui", "sans-serif"];

/// CJK families tried after CommitMono, which has no CJK glyphs (ED-6, D259). Each covers kana and
/// kanji with plain outline glyphs, so the text colour applies to every character alike; without a
/// named fallback the platform picked a different face per script and they drew in different tones.
pub const CJK_FALLBACKS: [&str; 5] = [
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "Source Han Sans",
    "Noto Sans JP",
    "Droid Sans Fallback",
];

/// The [`CJK_FALLBACKS`] that are installed, in order. Only installed families are named: GPUI loads
/// every fallback family it is given.
pub fn installed_fallbacks(installed: &[String]) -> Vec<String> {
    CJK_FALLBACKS
        .iter()
        .filter(|f| installed.iter().any(|i| i == *f))
        .map(|f| f.to_string())
        .collect()
}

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

/// Installed families tried, in order, for the generic note fonts (D253). GPUI matches a family by
/// its exact name, so `serif` and `sans-serif` are resolved here to something on the machine.
const SERIF_CANDIDATES: [&str; 6] = [
    "Noto Serif",
    "DejaVu Serif",
    "Liberation Serif",
    "Source Serif 4",
    "FreeSerif",
    "C059",
];
const SANS_CANDIDATES: [&str; 7] = [
    "Noto Sans",
    "Inter",
    "Cantarell",
    "DejaVu Sans",
    "Liberation Sans",
    "Adwaita Sans",
    "FreeSans",
];

/// Windows' installed serif and sans faces, used after the defaults when the user chooses a
/// generic family (`serif`, `sans-serif`) on Windows.
#[cfg(windows)]
const PLATFORM_SERIF_CANDIDATES: &[&str] = &["Cambria", "Georgia", "Times New Roman"];
#[cfg(not(windows))]
const PLATFORM_SERIF_CANDIDATES: &[&str] = &[];
#[cfg(windows)]
const PLATFORM_SANS_CANDIDATES: &[&str] = &["Segoe UI", "Calibri", "Arial"];
#[cfg(not(windows))]
const PLATFORM_SANS_CANDIDATES: &[&str] = &[];

/// The family the note text is drawn in for the `fonts.prose` setting (D253): `""` is CommitMono,
/// `serif` and `sans-serif` become the first installed family of their kind, anything else is that
/// family if it is installed. The second value is `true` when the choice was not installed and
/// CommitMono was used instead (logged once as `font fallback <name>`).
pub fn resolve_prose_family(setting: &str, installed: &[String]) -> (String, bool) {
    let chosen = setting.trim();
    let has = |name: &str| installed.iter().any(|f| f == name);
    let found = match chosen {
        "" => return (BUNDLED_FONT_FAMILY.to_string(), false),
        "serif" => SERIF_CANDIDATES
            .iter()
            .chain(PLATFORM_SERIF_CANDIDATES.iter())
            .find(|f| has(f))
            .map(|f| f.to_string()),
        "sans-serif" => SANS_CANDIDATES
            .iter()
            .chain(PLATFORM_SANS_CANDIDATES.iter())
            .find(|f| has(f))
            .map(|f| f.to_string()),
        name if has(name) => Some(name.to_string()),
        _ => None,
    };
    match found {
        Some(family) => (family, false),
        None => (BUNDLED_FONT_FAMILY.to_string(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed6_cjk_fallbacks_name_only_installed_families_in_order() {
        let installed: Vec<String> = ["Droid Sans Fallback", "CommitMono", "Noto Sans CJK JP"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            installed_fallbacks(&installed),
            vec![
                "Noto Sans CJK JP".to_string(),
                "Droid Sans Fallback".to_string()
            ]
        );
        assert!(installed_fallbacks(&[]).is_empty());
    }

    #[test]
    fn d253_note_fonts_resolve_to_installed_families() {
        let installed: Vec<String> = ["CommitMono", "DejaVu Serif", "Cantarell", "My Face"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            resolve_prose_family("", &installed),
            ("CommitMono".to_string(), false)
        );
        assert_eq!(
            resolve_prose_family("serif", &installed),
            ("DejaVu Serif".to_string(), false)
        );
        assert_eq!(
            resolve_prose_family("sans-serif", &installed),
            ("Cantarell".to_string(), false)
        );
        assert_eq!(
            resolve_prose_family(" My Face ", &installed),
            ("My Face".to_string(), false)
        );
        assert_eq!(
            resolve_prose_family("Nope Sans", &installed),
            ("CommitMono".to_string(), true)
        );
        assert_eq!(
            resolve_prose_family("serif", &[]),
            ("CommitMono".to_string(), true)
        );
    }
}
