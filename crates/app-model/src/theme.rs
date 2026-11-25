//! Themes as token files (REQ-SET-2): validation with the WCAG contrast formula, the built-in
//! themes, reading a theme from TOML and choosing a theme for the mode and the system.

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
    let high = theme.kind == ThemeKind::HighContrast;
    let text_min = if high { 7.0 } else { 4.5 };
    let pairs: [(&str, f64); 6] = [
        ("text", text_min),
        ("text-muted", text_min),
        ("link", text_min),
        ("error", text_min),
        ("accent", 3.0),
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
    let ascending =
        |v: &[f32]| v.len() == 5 && v.iter().all(|x| *x > 0.0) && v.windows(2).all(|w| w[0] < w[1]);
    if !ascending(&theme.type_scale) {
        out.push(ThemeProblem::BadScale("type_scale".to_string()));
    }
    if !ascending(&theme.spacing_scale) {
        out.push(ThemeProblem::BadScale("spacing_scale".to_string()));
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
const ANSI: [&str; 16] = [
    "#000000", "#c91b00", "#00a600", "#c7c400", "#0225c7", "#c930c7", "#00a6b2", "#c7c7c7",
    "#686868", "#ff6e67", "#5ffa68", "#fffc67", "#6871ff", "#ff77ff", "#60fdff", "#ffffff",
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
        type_scale: vec![11.0, 13.0, 15.0, 18.0, 24.0],
        spacing_scale: vec![2.0, 4.0, 8.0, 16.0, 32.0],
        code_theme: match kind {
            ThemeKind::Light => "github-light",
            ThemeKind::Dark => "github-dark",
            ThemeKind::HighContrast => "high-contrast",
        }
        .to_string(),
    }
}

pub(crate) fn builtin() -> Vec<Theme> {
    vec![
        // D181: Obsidian's tinted surfaces crossed with a modern terminal palette. Every pair
        // still clears WCAG AA (AAA for high contrast); see req_vis_5_* in the app-ui acceptance suite.
        theme(
            "light",
            ThemeKind::Light,
            [
                "#f6f4f8",
                "#ffffff",
                "#241f2e",
                "#625b73",
                "#6d4aff",
                "#d8d3e2",
                "#ded6ff80",
                "#3b5bdb",
                "#b3264a",
                "#7c5cff",
            ],
        ),
        theme(
            "dark",
            ThemeKind::Dark,
            [
                "#16141c",
                "#211e2b",
                "#eae7f2",
                "#aaa4bd",
                "#a98cff",
                "#38334a",
                "#4a3f7a80",
                "#8fb8ff",
                "#ff7089",
                "#c4a7ff",
            ],
        ),
        theme(
            "high-contrast",
            ThemeKind::HighContrast,
            [
                "#000000",
                "#0d0b14",
                "#ffffff",
                "#f0eef7",
                "#ffe680",
                "#ffffff",
                "#ffe68080",
                "#9ecbff",
                "#ff9c9c",
                "#ffe680",
            ],
        ),
    ]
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
        code_theme: String::new(),
    };
    let mut table = String::new();
    let mut has_kind = false;
    for line in lines {
        match line {
            Line::Raw(_) => {}
            Line::Table(name) => table = name,
            Line::Entry { key, value, .. } => match (table.as_str(), key.as_str(), &value) {
                ("", "id", Value::Str(s)) => t.id = s.clone(),
                ("", "kind", Value::Str(s)) => {
                    t.kind = match s.as_str() {
                        "light" => ThemeKind::Light,
                        "dark" => ThemeKind::Dark,
                        "high-contrast" | "high_contrast" => ThemeKind::HighContrast,
                        other => return Err(ThemeError::Parse(format!("unknown kind {other:?}"))),
                    };
                    has_kind = true;
                }
                ("", "code_theme", Value::Str(s)) => t.code_theme = s.clone(),
                ("", "type_scale", v) => t.type_scale = floats(v)?,
                ("", "spacing_scale", v) => t.spacing_scale = floats(v)?,
                ("colors", name, Value::Str(s)) => {
                    t.colors.push((name.to_string(), parse_color(s)?))
                }
                ("colors", name, _) => {
                    return Err(ThemeError::Parse(format!("colour {name} needs a string")));
                }
                _ => {}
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
    ] {
        let items: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        out.push_str(&format!("{name} = [{}]\n", items.join(", ")));
    }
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
    mode: ThemeMode,
    system_dark: bool,
    system_high_contrast: bool,
    themes: &[Theme],
) -> Option<&Theme> {
    let want = if system_high_contrast {
        ThemeKind::HighContrast
    } else {
        match mode {
            ThemeMode::Light => ThemeKind::Light,
            ThemeMode::Dark => ThemeKind::Dark,
            ThemeMode::Auto if system_dark => ThemeKind::Dark,
            ThemeMode::Auto => ThemeKind::Light,
        }
    };
    themes.iter().find(|t| t.kind == want)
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
}
