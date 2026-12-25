//! Themes as token files (REQ-SET-2): validation with the WCAG contrast formula, the one built-in
//! dark theme, reading a theme from TOML, and the D213 rule that every mode resolves to dark.

use crate::contract::{
    REQUIRED_COLOR_TOKENS, Rgba, Theme, ThemeError, ThemeKind, ThemeMode, ThemeProblem, Value,
};
use crate::tomlite::{self, Line};

fn channel(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Rgba) -> f64 {
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

pub(crate) fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn color<'a>(theme: &'a Theme, name: &str) -> Option<&'a Rgba> {
    theme.colors.iter().find(|(n, _)| n == name).map(|(_, c)| c)
}

pub(crate) fn validate(theme: &Theme) -> Vec<ThemeProblem> {
    let mut out = Vec::new();
    for token in REQUIRED_COLOR_TOKENS {
        if color(theme, token).is_none() {
            out.push(ThemeProblem::MissingToken(token.to_string()));
        }
    }
    for token in REQUIRED_COLOR_TOKENS {
        if token == "selection" {
            continue;
        }
        if color(theme, token).is_some_and(|c| c.a != 255) {
            out.push(ThemeProblem::NotOpaque(token.to_string()));
        }
    }
    // D213: the only shipped theme is dark and high contrast, so every theme is held to AAA text
    // contrast. A custom theme cannot be selected into a light mode; keeping one threshold also keeps
    // the contract simple.
    let text_min = 7.0;
    let pairs: [(&str, f64); 7] = [
        ("text", text_min),
        ("text-muted", text_min),
        ("link", text_min),
        ("error", text_min),
        ("accent", 3.0),
        ("border", 3.0),
        ("focus-ring", 3.0),
    ];
    if let Some(bg) = color(theme, "background") {
        for (name, min) in pairs {
            if let Some(fg) = color(theme, name) {
                let ratio = contrast(*fg, *bg);
                if ratio < min {
                    out.push(ThemeProblem::LowContrast {
                        pair: format!("{name} on background"),
                        ratio,
                    });
                }
            }
        }
    }
    // D358: surfaces that carry text (rows, cards, selected rows) are held to the same
    // thresholds, so a custom theme cannot load with unreadable selected rows. A translucent
    // selection token composites over its surface, so only an opaque selection is checked.
    for (surface_name, min) in [("surface", text_min), ("selection", text_min)] {
        let Some(surface) = color(theme, surface_name) else {
            continue;
        };
        if surface_name == "selection" && surface.a != 255 {
            continue;
        }
        for name in ["text", "text-muted", "link", "error"] {
            if let Some(fg) = color(theme, name) {
                let ratio = contrast(*fg, *surface);
                if ratio < min {
                    out.push(ThemeProblem::LowContrast {
                        pair: format!("{name} on {surface_name}"),
                        ratio,
                    });
                }
            }
        }
    }
    if let Some(surface) = color(theme, "surface") {
        for (name, min) in [("accent", 3.0), ("border", 3.0), ("focus-ring", 3.0)] {
            if let Some(fg) = color(theme, name) {
                let ratio = contrast(*fg, *surface);
                if ratio < min {
                    out.push(ThemeProblem::LowContrast {
                        pair: format!("{name} on surface"),
                        ratio,
                    });
                }
            }
        }
    }
    let ascending_n = |v: &[f32], steps: usize| {
        v.len() == steps
            && v.iter().all(|x| x.is_finite() && *x > 0.0)
            && v.windows(2).all(|w| w[0] < w[1])
    };
    if !ascending_n(&theme.type_scale, 5) {
        out.push(ThemeProblem::BadScale("type_scale".to_string()));
    }
    if !ascending_n(&theme.spacing_scale, 5) {
        out.push(ThemeProblem::BadScale("spacing_scale".to_string()));
    }
    if !theme.radius.is_finite() || theme.radius < 0.0 {
        out.push(ThemeProblem::BadScale("radius".to_string()));
    }
    if !ascending_n(&theme.motion_ms, 3) {
        out.push(ThemeProblem::BadScale("motion_ms".to_string()));
    }
    out
}

fn rgba(hex: &str) -> Rgba {
    let h = hex.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    Rgba {
        r: byte(0),
        g: byte(2),
        b: byte(4),
        a: if h.len() == 8 { byte(6) } else { 255 },
    }
}

/// The sixteen terminal colours every shipped theme carries (REQ-VIS-5).
///
/// D213: the palette is part of the visual contract, not decoration. `ansi-1`/`ansi-9` are the brand
/// red; `ansi-2` is success/yes, `ansi-3` warning, `ansi-4` information. Nothing else is tinted, so a
/// green mark always means a positive state and a red mark always means the brand or a destructive act.
const ANSI: [&str; 16] = [
    "#1a0d10", "#ff2b3b", "#5ffa68", "#ffd166", "#8ecbff", "#ff77c8", "#60fdff", "#e9edf1",
    "#8a5a62", "#ff8a8a", "#a6ffb0", "#ffe08a", "#b8dcff", "#ffb3e0", "#b3faff", "#ffffff",
];

fn theme(id: &str, kind: ThemeKind, colors: [&str; 10]) -> Theme {
    let mut all: Vec<(String, Rgba)> = REQUIRED_COLOR_TOKENS
        .iter()
        .zip(colors)
        .map(|(n, c)| ((*n).to_string(), rgba(c)))
        .collect();
    all.push(("cursor".to_string(), rgba(colors[2])));
    for (i, c) in ANSI.iter().enumerate() {
        all.push((format!("ansi-{i}"), rgba(c)));
    }
    Theme {
        id: id.to_string(),
        kind,
        colors: all,
        // 0.5.4 (owner): every size is a tenth larger than the 11/13/15/18/24 it was.
        type_scale: vec![12.1, 14.3, 16.5, 19.8, 26.4],
        spacing_scale: vec![2.0, 4.0, 8.0, 16.0, 32.0],
        // D233: a small radius, not zero: GPUI Kit maps a zero theme radius to "everything square",
        // including a radio's indicator, which then reads as a checkbox. Two pixels keeps Regolith's
        // crisp corners while the indicator stays a circle.
        radius: 2.0,
        motion_ms: vec![120.0, 180.0, 280.0],
        code_theme: match kind {
            ThemeKind::Light => "github-light",
            ThemeKind::Dark => "github-dark",
            ThemeKind::HighContrast => "high-contrast",
        }
        .to_string(),
    }
}

pub(crate) fn builtin() -> Vec<Theme> {
    // D213 (owner): the application is dark only, and the dark theme is the high-contrast theme.
    // The palette is the Blended Sigmoid red: near-black warm ground, crimson identity, cool-white text.
    // Text/muted/link/error clear 7:1 (AAA); border clears 3:1; accent is the brand fill at 5.5:1.
    // There is deliberately no light or separate high-contrast theme.
    vec![theme(
        "dark",
        ThemeKind::HighContrast,
        [
            "#070203", "#17070b", "#e9edf1", "#c9bdc1", "#ff2b3b", "#8a5a62", "#3d080f", "#ffb3b3",
            "#ff8a8a", "#ffe0d6",
        ],
    )]
}

fn parse_color(s: &str) -> Result<Rgba, ThemeError> {
    let h = s
        .strip_prefix('#')
        .ok_or_else(|| ThemeError::Parse(format!("{s:?} is not a colour like #rrggbb")))?;
    if (h.len() != 6 && h.len() != 8) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ThemeError::Parse(format!(
            "{s:?} is not a colour like #rrggbb"
        )));
    }
    Ok(rgba(s))
}

fn floats(v: &Value) -> Result<Vec<f32>, ThemeError> {
    match v {
        Value::List(items) => items
            .iter()
            .map(|i| match i {
                Value::Float(f) => Ok(*f as f32),
                Value::Int(n) => Ok(*n as f32),
                _ => Err(ThemeError::Parse("a scale holds numbers".to_string())),
            })
            .collect(),
        _ => Err(ThemeError::Parse(
            "a scale is a list of numbers".to_string(),
        )),
    }
}

pub(crate) fn from_toml(text: &str) -> Result<Theme, ThemeError> {
    let lines = tomlite::parse(text).map_err(ThemeError::Parse)?;
    let mut t = Theme {
        id: String::new(),
        kind: ThemeKind::Light,
        colors: Vec::new(),
        type_scale: Vec::new(),
        spacing_scale: Vec::new(),
        // Old token files predate these two keys; their absence means the shipped defaults, not an
        // invalid theme.
        radius: 2.0,
        motion_ms: vec![120.0, 180.0, 280.0],
        code_theme: String::new(),
    };
    let mut table = String::new();
    let mut has_kind = false;
    for line in lines {
        match line {
            Line::Raw(_) => {}
            Line::Table(name) => {
                if name != "colors" {
                    return Err(ThemeError::Parse(format!("unknown table {name:?}")));
                }
                table = name;
            }
            Line::Entry { key, value, .. } => match (table.as_str(), key.as_str(), &value) {
                ("", "id", Value::Str(s)) => t.id = s.clone(),
                ("", "kind", Value::Str(s)) => {
                    t.kind = match s.as_str() {
                        // D213: there is no light mode. A light token file is refused at the door
                        // rather than loaded and then ignored, so the reason is visible.
                        "light" => {
                            return Err(ThemeError::Parse(
                                "the app is dark only; a theme must be dark or high-contrast"
                                    .to_string(),
                            ));
                        }
                        "dark" => ThemeKind::Dark,
                        "high-contrast" | "high_contrast" => ThemeKind::HighContrast,
                        other => return Err(ThemeError::Parse(format!("unknown kind {other:?}"))),
                    };
                    has_kind = true;
                }
                ("", "code_theme", Value::Str(s)) => t.code_theme = s.clone(),
                ("", "type_scale", v) => t.type_scale = floats(v)?,
                ("", "spacing_scale", v) => t.spacing_scale = floats(v)?,
                ("", "radius", Value::Float(f)) => t.radius = *f as f32,
                ("", "radius", Value::Int(n)) => t.radius = *n as f32,
                ("", "motion_ms", v) => t.motion_ms = floats(v)?,
                ("colors", name, Value::Str(s)) => {
                    t.colors.push((name.to_string(), parse_color(s)?))
                }
                ("colors", name, _) => {
                    return Err(ThemeError::Parse(format!("colour {name} needs a string")));
                }
                ("", key, _) => {
                    return Err(ThemeError::Parse(format!("unknown key {key:?}")));
                }
                (table, key, _) => {
                    return Err(ThemeError::Parse(format!(
                        "unknown key {key:?} in table {table:?}"
                    )));
                }
            },
        }
    }
    if t.id.is_empty() || !has_kind {
        return Err(ThemeError::Parse(
            "a theme needs an id and a kind".to_string(),
        ));
    }
    Ok(t)
}

/// Change one colour token, leaving every other token and the scales as they were. An unknown token is a
/// parse error, so a misspelled name cannot silently add a token the window never reads (D150).
pub(crate) fn with_color(theme: &Theme, name: &str, color: Rgba) -> Result<Theme, ThemeError> {
    let mut out = theme.clone();
    let Some((_, slot)) = out.colors.iter_mut().find(|(n, _)| n == name) else {
        return Err(ThemeError::Parse(format!("no colour token named {name:?}")));
    };
    *slot = color;
    Ok(out)
}

/// Write a colour as the `#rrggbbaa` the theme reader understands (six digits when opaque).
fn color_hex(c: Rgba) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
    }
}

fn kind_text(kind: ThemeKind) -> &'static str {
    match kind {
        ThemeKind::Light => "light",
        ThemeKind::Dark => "dark",
        ThemeKind::HighContrast => "high-contrast",
    }
}

/// Serialize a theme as the token file [`from_toml`] reads. The result round trips exactly, including
/// translucent tokens such as `selection`, so a colour edit can be saved and reopened (D150).
pub(crate) fn to_toml(theme: &Theme) -> String {
    let mut out = String::new();
    out.push_str(&format!("id = {}\n", tomlite::quote(&theme.id)));
    out.push_str(&format!(
        "kind = {}\n",
        tomlite::quote(kind_text(theme.kind))
    ));
    out.push_str(&format!(
        "code_theme = {}\n",
        tomlite::quote(&theme.code_theme)
    ));
    for (name, values) in [
        ("type_scale", &theme.type_scale),
        ("spacing_scale", &theme.spacing_scale),
        ("motion_ms", &theme.motion_ms),
    ] {
        let items: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        out.push_str(&format!("{name} = [{}]\n", items.join(", ")));
    }
    out.push_str(&format!("radius = {}\n", theme.radius));
    out.push_str("\n[colors]\n");
    for (name, color) in &theme.colors {
        out.push_str(&format!(
            "{} = {}\n",
            tomlite::quote(name),
            tomlite::quote(&color_hex(*color))
        ));
    }
    out
}

pub(crate) fn select(
    _mode: ThemeMode,
    _system_dark: bool,
    _system_high_contrast: bool,
    themes: &[Theme],
) -> Option<&Theme> {
    // D213: dark only. The mode and the system request are kept in the signature for settings-file
    // compatibility, but there is exactly one theme to choose. A custom theme is placed first by the
    // window, so it still wins when present.
    themes.first()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_matches_the_textbook() {
        let black = Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
        let white = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        assert!((contrast(black, white) - 21.0).abs() < 1e-6);
        let grey = Rgba {
            r: 0x77,
            g: 0x77,
            b: 0x77,
            a: 255,
        };
        assert!((contrast(grey, white) - 4.48).abs() < 0.01);
    }

    #[test]
    fn the_builtin_themes_are_valid() {
        for t in builtin() {
            assert_eq!(validate(&t), vec![], "{}", t.id);
        }
    }

    #[test]
    fn problems_read_as_plain_words() {
        let low = ThemeProblem::LowContrast {
            pair: "text on background".to_string(),
            ratio: 2.345,
        };
        assert_eq!(
            low.to_string(),
            "text on background is hard to read (contrast 2.3)"
        );
        let error = from_toml("id = ").expect_err("not TOML").to_string();
        assert!(
            error.starts_with("the theme file cannot be read: ") && !error.contains("Parse("),
            "{error}"
        );
    }

    #[test]
    fn a_non_finite_scale_step_is_a_bad_scale() {
        for bad in [f32::INFINITY, f32::NAN] {
            let mut t = builtin().into_iter().next().expect("the shipped theme");
            t.type_scale[4] = bad;
            assert!(
                validate(&t).iter().any(
                    |p| matches!(p, ThemeProblem::BadScale(name) if name.as_str() == "type_scale")
                ),
                "type_scale ending in {bad} must not validate"
            );
        }
    }
}
