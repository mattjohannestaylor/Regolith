//! The `style` attribute filter of 6.18.4: a fixed list of properties, each with a fixed grammar
//! of values. A declaration that is not on the list, or whose value does not match, is removed
//! whole; nothing is rewritten into something else. What is kept is written in one canonical form
//! (lower case, single spaces, `prop:value` joined by `;`).

/// The result of filtering one `style` attribute.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct StyleResult {
    /// The kept declarations in canonical form; empty when none survive.
    pub css: String,
    /// How many declarations were removed.
    pub removed: usize,
}

/// Most declarations read from one attribute; the rest count as removed.
const MAX_DECLS: usize = 64;

/// The theme variables a color may use.
const THEME_VARS: [&str; 5] = [
    "--rg-bg",
    "--rg-fg",
    "--rg-muted",
    "--rg-accent",
    "--rg-border",
];

const NAMED_COLORS: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen transparent";

#[derive(Clone, Copy)]
enum Kind {
    /// 1 to n lengths.
    Lengths(usize),
    /// A single color.
    Color,
    /// 1 to 4 colors.
    Colors,
    /// One keyword from the list.
    Keyword(&'static [&'static str]),
    /// 1 to 4 keywords from the list.
    Keywords(&'static [&'static str]),
    /// A number between 0 and 1.
    Unit,
    /// A non-negative number.
    Number,
    /// `flex` shorthand.
    Flex,
    /// `border` shorthand: lengths, border styles and colors in any order, at most three.
    Border,
    /// Generic font families.
    FontFamily,
    /// `normal`, a number or a length.
    LineHeight,
    /// A length or `normal`.
    Spacing,
    /// `none` or any of `underline line-through overline`.
    TextDecoration,
    /// A weight keyword or 100 to 900.
    FontWeight,
}

const BORDER_STYLES: &[&str] = &["none", "solid", "dashed", "dotted", "double"];

const PROPERTIES: &[(&str, Kind)] = &[
    ("color", Kind::Color),
    ("background-color", Kind::Color),
    ("border", Kind::Border),
    ("border-top", Kind::Border),
    ("border-right", Kind::Border),
    ("border-bottom", Kind::Border),
    ("border-left", Kind::Border),
    ("border-width", Kind::Lengths(4)),
    ("border-top-width", Kind::Lengths(1)),
    ("border-right-width", Kind::Lengths(1)),
    ("border-bottom-width", Kind::Lengths(1)),
    ("border-left-width", Kind::Lengths(1)),
    ("border-style", Kind::Keywords(BORDER_STYLES)),
    ("border-top-style", Kind::Keyword(BORDER_STYLES)),
    ("border-right-style", Kind::Keyword(BORDER_STYLES)),
    ("border-bottom-style", Kind::Keyword(BORDER_STYLES)),
    ("border-left-style", Kind::Keyword(BORDER_STYLES)),
    ("border-color", Kind::Colors),
    ("border-top-color", Kind::Color),
    ("border-right-color", Kind::Color),
    ("border-bottom-color", Kind::Color),
    ("border-left-color", Kind::Color),
    ("border-radius", Kind::Lengths(4)),
    ("border-top-left-radius", Kind::Lengths(1)),
    ("border-top-right-radius", Kind::Lengths(1)),
    ("border-bottom-left-radius", Kind::Lengths(1)),
    ("border-bottom-right-radius", Kind::Lengths(1)),
    ("padding", Kind::Lengths(4)),
    ("padding-top", Kind::Lengths(1)),
    ("padding-right", Kind::Lengths(1)),
    ("padding-bottom", Kind::Lengths(1)),
    ("padding-left", Kind::Lengths(1)),
    ("margin", Kind::Lengths(4)),
    ("margin-top", Kind::Lengths(1)),
    ("margin-right", Kind::Lengths(1)),
    ("margin-bottom", Kind::Lengths(1)),
    ("margin-left", Kind::Lengths(1)),
    ("width", Kind::Lengths(1)),
    ("min-width", Kind::Lengths(1)),
    ("max-width", Kind::Lengths(1)),
    ("height", Kind::Lengths(1)),
    ("min-height", Kind::Lengths(1)),
    (
        "display",
        Kind::Keyword(&["block", "inline", "inline-block", "flex", "none"]),
    ),
    ("flex", Kind::Flex),
    (
        "flex-direction",
        Kind::Keyword(&["row", "row-reverse", "column", "column-reverse"]),
    ),
    (
        "flex-wrap",
        Kind::Keyword(&["nowrap", "wrap", "wrap-reverse"]),
    ),
    ("flex-grow", Kind::Number),
    ("flex-shrink", Kind::Number),
    ("gap", Kind::Lengths(2)),
    (
        "justify-content",
        Kind::Keyword(&[
            "flex-start",
            "flex-end",
            "center",
            "space-between",
            "space-around",
            "space-evenly",
        ]),
    ),
    (
        "align-items",
        Kind::Keyword(&["flex-start", "flex-end", "center", "stretch", "baseline"]),
    ),
    (
        "align-self",
        Kind::Keyword(&[
            "auto",
            "flex-start",
            "flex-end",
            "center",
            "stretch",
            "baseline",
        ]),
    ),
    ("font-size", Kind::Lengths(1)),
    ("font-weight", Kind::FontWeight),
    (
        "font-style",
        Kind::Keyword(&["normal", "italic", "oblique"]),
    ),
    ("font-family", Kind::FontFamily),
    ("line-height", Kind::LineHeight),
    ("letter-spacing", Kind::Spacing),
    (
        "text-align",
        Kind::Keyword(&["left", "right", "center", "justify", "start", "end"]),
    ),
    ("text-decoration", Kind::TextDecoration),
    (
        "text-transform",
        Kind::Keyword(&["none", "uppercase", "lowercase", "capitalize"]),
    ),
    (
        "white-space",
        Kind::Keyword(&["normal", "nowrap", "pre", "pre-wrap", "pre-line"]),
    ),
    (
        "vertical-align",
        Kind::Keyword(&[
            "baseline",
            "top",
            "middle",
            "bottom",
            "sub",
            "super",
            "text-top",
            "text-bottom",
        ]),
    ),
    ("overflow", Kind::Keyword(&["visible", "hidden"])),
    ("opacity", Kind::Unit),
];

/// Whether `prop` is on the allowlist.
pub fn is_allowed_property(prop: &str) -> bool {
    PROPERTIES.iter().any(|(p, _)| *p == prop)
}

/// Split on `;` outside parentheses and quotes.
fn split_declarations(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ';' if depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            },
        }
    }
    out.push(&s[start..]);
    out
}

/// Split a value on white space outside parentheses.
fn tokens(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    for c in v.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                cur.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_number(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    if body.is_empty() || body.len() > 12 || body.ends_with('.') {
        return false;
    }
    let mut dots = 0;
    let mut digits = 0;
    for c in body.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' => dots += 1,
            _ => return false,
        }
    }
    dots <= 1 && digits >= 1
}

/// Collapse white space to single spaces and remove it just inside parentheses, so that
/// `var( --rg-bg )` and `var(--rg-bg)` have one form.
fn normalize(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut pending_space = false;
    for c in v.trim().chars() {
        if c.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() && !out.ends_with('(') && c != ')' {
            out.push(' ');
        }
        pending_space = false;
        out.push(c);
    }
    out
}

fn number_value(s: &str) -> Option<f64> {
    if !is_number(s) {
        return None;
    }
    let v: f64 = s.parse().ok()?;
    (v.is_finite() && v.abs() <= 100_000.0).then_some(v)
}

fn is_length(t: &str) -> bool {
    if t == "0" {
        return true;
    }
    for unit in ["rem", "px", "em", "pt", "%"] {
        if let Some(n) = t.strip_suffix(unit) {
            return number_value(n).is_some();
        }
    }
    false
}

pub(crate) fn is_color(t: &str) -> bool {
    if let Some(hex) = t.strip_prefix('#') {
        return (hex.len() == 3 || hex.len() == 6) && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    if let Some(inner) = t.strip_prefix("var(").and_then(|r| r.strip_suffix(')')) {
        return THEME_VARS.contains(&inner.trim());
    }
    for (name, count, third_percent) in [
        ("rgb", 3usize, false),
        ("rgba", 4, false),
        ("hsl", 3, true),
        ("hsla", 4, true),
    ] {
        if let Some(inner) = t
            .strip_prefix(name)
            .and_then(|r| r.strip_prefix('('))
            .and_then(|r| r.strip_suffix(')'))
        {
            let parts: Vec<&str> = inner
                .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() != count {
                return false;
            }
            return parts.iter().enumerate().all(|(i, p)| {
                let (n, pct) = match p.strip_suffix('%') {
                    Some(n) => (n, true),
                    None => (*p, false),
                };
                let Some(v) = number_value(n) else {
                    return false;
                };
                if i == 3 {
                    return !pct && (0.0..=1.0).contains(&v) || pct && (0.0..=100.0).contains(&v);
                }
                if third_percent && i > 0 {
                    return pct && (0.0..=100.0).contains(&v);
                }
                if third_percent {
                    return !pct || v.abs() <= 360.0;
                }
                if pct {
                    (0.0..=100.0).contains(&v)
                } else {
                    (0.0..=255.0).contains(&v)
                }
            });
        }
    }
    NAMED_COLORS.split(' ').any(|n| n == t)
}

fn valid(kind: Kind, value: &str) -> Option<String> {
    let toks = tokens(value);
    if toks.is_empty() {
        return None;
    }
    let join = |t: &[String]| t.join(" ");
    match kind {
        Kind::Lengths(max) => {
            (toks.len() <= max && toks.iter().all(|t| is_length(t))).then(|| join(&toks))
        }
        Kind::Color => (toks.len() == 1 && is_color(&toks[0])).then(|| join(&toks)),
        Kind::Colors => (toks.len() <= 4 && toks.iter().all(|t| is_color(t))).then(|| join(&toks)),
        Kind::Keyword(list) => {
            (toks.len() == 1 && list.contains(&toks[0].as_str())).then(|| join(&toks))
        }
        Kind::Keywords(list) => (toks.len() <= 4
            && toks.iter().all(|t| list.contains(&t.as_str())))
        .then(|| join(&toks)),
        Kind::Unit => {
            let v = number_value(&toks[0])?;
            (toks.len() == 1 && (0.0..=1.0).contains(&v)).then(|| join(&toks))
        }
        Kind::Number => {
            let v = number_value(&toks[0])?;
            (toks.len() == 1 && v >= 0.0).then(|| join(&toks))
        }
        Kind::Flex => {
            if toks.len() == 1 && ["auto", "none", "initial"].contains(&toks[0].as_str()) {
                return Some(join(&toks));
            }
            let ok = toks.len() <= 3
                && toks.iter().enumerate().all(|(i, t)| {
                    if i == 2 {
                        is_length(t)
                    } else {
                        number_value(t).is_some_and(|v| v >= 0.0)
                            || (i == 0 && is_length(t) && toks.len() == 1)
                    }
                });
            ok.then(|| join(&toks))
        }
        Kind::Border => {
            let ok = toks.len() <= 3
                && toks
                    .iter()
                    .all(|t| is_length(t) || BORDER_STYLES.contains(&t.as_str()) || is_color(t));
            ok.then(|| join(&toks))
        }
        Kind::FontFamily => {
            let items: Vec<&str> = value.split(',').map(str::trim).collect();
            let ok = !items.is_empty()
                && items.len() <= 4
                && items
                    .iter()
                    .all(|i| ["serif", "sans-serif", "monospace", "inherit"].contains(i));
            ok.then(|| items.join(", "))
        }
        Kind::LineHeight => (toks.len() == 1
            && (toks[0] == "normal"
                || is_length(&toks[0])
                || number_value(&toks[0]).is_some_and(|v| v >= 0.0)))
        .then(|| join(&toks)),
        Kind::Spacing => {
            (toks.len() == 1 && (toks[0] == "normal" || is_length(&toks[0]))).then(|| join(&toks))
        }
        Kind::TextDecoration => {
            let ok = (toks.len() == 1 && toks[0] == "none")
                || (toks.len() <= 3
                    && toks
                        .iter()
                        .all(|t| ["underline", "line-through", "overline"].contains(&t.as_str())));
            ok.then(|| join(&toks))
        }
        Kind::FontWeight => {
            let ok = toks.len() == 1
                && (["normal", "bold", "bolder", "lighter"].contains(&toks[0].as_str())
                    || toks[0]
                        .parse::<u32>()
                        .is_ok_and(|w| (100..=900).contains(&w) && w % 100 == 0));
            ok.then(|| join(&toks))
        }
    }
}

/// Characters that never appear in an accepted value: they start URLs, escapes, comments, rules.
fn forbidden_in_value(v: &str) -> bool {
    v.contains(['\\', '@', '<', '>', '{', '}', '!', '"', '\'', '`', '$'])
        || v.contains("/*")
        || v.contains("*/")
        || v.contains("url(")
        || v.contains("expression")
        || v.contains("calc(")
        || v.contains("image-set(")
        || v.contains("attr(")
        || v.contains("env(")
}

/// Filter a `style` attribute value.
pub fn filter_style(input: &str) -> StyleResult {
    let mut kept: Vec<(String, String)> = Vec::new();
    let mut removed = 0usize;
    let decls = split_declarations(input);
    for (n, decl) in decls.iter().enumerate() {
        let decl = decl.trim();
        if decl.is_empty() {
            continue;
        }
        if n >= MAX_DECLS {
            removed += 1;
            continue;
        }
        let Some((prop, value)) = decl.split_once(':') else {
            removed += 1;
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let value = normalize(&value.to_ascii_lowercase());
        let Some((_, kind)) = PROPERTIES.iter().find(|(p, _)| *p == prop) else {
            removed += 1;
            continue;
        };
        if forbidden_in_value(&value) {
            removed += 1;
            continue;
        }
        match valid(*kind, &value) {
            Some(v) => kept.push((prop, v)),
            None => removed += 1,
        }
    }
    let css = kept
        .iter()
        .map(|(p, v)| format!("{p}:{v}"))
        .collect::<Vec<_>>()
        .join(";");
    StyleResult { css, removed }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(s: &str) -> String {
        filter_style(s).css
    }

    #[test]
    fn allowed_declarations_are_written_in_one_canonical_form() {
        assert_eq!(
            css("COLOR : Red ;  margin:0   4px  1em 2pt"),
            "color:red;margin:0 4px 1em 2pt"
        );
        assert_eq!(
            css("background-color:#FFF; border: 1px SOLID #00aaff"),
            "background-color:#fff;border:1px solid #00aaff"
        );
        assert_eq!(
            css("color: var(--rg-accent); background-color: var( --rg-bg )"),
            "color:var(--rg-accent);background-color:var(--rg-bg)"
        );
        assert_eq!(
            css("color: rgb(1, 2, 3); color: hsl(120, 50%, 50%); color: rgba(0,0,0,0.5)"),
            "color:rgb(1, 2, 3);color:hsl(120, 50%, 50%);color:rgba(0,0,0,0.5)"
        );
        assert_eq!(
            css("display: flex; flex: 1 1 0%; gap: 4px 8px; justify-content: space-between"),
            "display:flex;flex:1 1 0%;gap:4px 8px;justify-content:space-between"
        );
        assert_eq!(
            css("font-family: Serif, monospace; font-weight: 700; line-height: 1.5; opacity: .5"),
            "font-family:serif, monospace;font-weight:700;line-height:1.5;opacity:.5"
        );
        assert_eq!(
            css("text-decoration: underline line-through; overflow: hidden"),
            "text-decoration:underline line-through;overflow:hidden"
        );
    }

    #[test]
    fn what_is_not_on_the_list_is_removed_and_counted() {
        let r = filter_style(
            "position: fixed; color: red; top: 0; z-index: 9; background: url(http://x/y.png)",
        );
        assert_eq!(r.css, "color:red");
        assert_eq!(r.removed, 4);
        assert_eq!(filter_style("behavior: url(x.htc)").css, "");
    }

    #[test]
    fn urls_calc_important_other_vars_at_rules_escapes_and_expressions_are_refused() {
        for v in [
            "color: url(x)",
            "width: calc(1px + 2px)",
            "color: red !important",
            "color: var(--other)",
            "color: var(--rg-bg, red)",
            "width: expression(alert(1))",
            "color: r\\65 d",
            "color: red /* c */",
            "background-color: @import",
            "width: 10px}",
            "color: {red}",
            "font-family: Arial",
            "font-family: 'serif'",
            "display: grid",
            "overflow: scroll",
            "width: 100vw",
            "width: auto",
            "width: 1e3px",
            "opacity: 2",
            "opacity: -1",
            "font-weight: 650",
            "color: #ggg",
            "color: #12",
            "color: rgb(300, 0, 0)",
            "color: rgb(1,2)",
            "margin: 1px 2px 3px 4px 5px",
            "border: 1px solid red blue",
            "flex: 1 2 3 4",
            "text-decoration: blink",
            "line-height: -1",
            "width: -",
            "width: .px",
            "color: image-set(x)",
        ] {
            let r = filter_style(v);
            assert_eq!(r.css, "", "{v:?} must be removed");
            assert_eq!(r.removed, 1, "{v:?}");
        }
    }

    #[test]
    fn semicolons_inside_parentheses_do_not_split_and_the_declaration_limit_holds() {
        assert_eq!(css("color: rgb(1;2;3)"), "");
        let many = (0..100).map(|_| "color:red").collect::<Vec<_>>().join(";");
        let r = filter_style(&many);
        assert_eq!(r.removed, 100 - MAX_DECLS);
        assert_eq!(r.css.matches("color:red").count(), MAX_DECLS);
    }

    #[test]
    fn every_listed_property_is_reachable_and_the_list_is_what_the_specification_names() {
        for p in [
            "color",
            "background-color",
            "border",
            "border-width",
            "border-style",
            "border-color",
            "border-radius",
            "padding",
            "margin",
            "width",
            "min-width",
            "max-width",
            "height",
            "min-height",
            "display",
            "flex",
            "flex-direction",
            "flex-wrap",
            "flex-grow",
            "flex-shrink",
            "gap",
            "justify-content",
            "align-items",
            "align-self",
            "font-size",
            "font-weight",
            "font-style",
            "font-family",
            "line-height",
            "letter-spacing",
            "text-align",
            "text-decoration",
            "text-transform",
            "white-space",
            "vertical-align",
            "overflow",
            "opacity",
        ] {
            assert!(is_allowed_property(p), "{p}");
        }
        for p in [
            "position",
            "background",
            "background-image",
            "content",
            "float",
            "z-index",
            "top",
            "transform",
            "filter",
            "cursor",
            "max-height",
            "font",
        ] {
            assert!(!is_allowed_property(p), "{p}");
        }
    }

    #[test]
    fn numbers_are_plain_decimals() {
        for ok in ["0", "1", "-1", "1.5", "-0.25", "100", ".5", "-.5"] {
            assert!(is_number(ok), "{ok}");
        }
        for bad in [
            "",
            "-",
            ".",
            "-.",
            "1.",
            "1e3",
            "+1",
            "1.2.3",
            "a",
            "--1",
            "1,5",
            "1234567890123",
        ] {
            assert!(!is_number(bad), "{bad}");
        }
    }

    #[test]
    fn hostile_values_never_panic() {
        let pieces = [
            "color", ":", ";", "(", ")", "rgb", "var(", "--rg-bg", "#", "1", "px", "%", " ", "\\",
            "\"", "'", "!", "é", "-", ".", ",",
        ];
        let mut state: u64 = 0x1234_5678_9ABC_DEF1;
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..(state % 24 + 1) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push_str(pieces[(state % pieces.len() as u64) as usize]);
            }
            let _ = filter_style(&s);
        }
    }
}
