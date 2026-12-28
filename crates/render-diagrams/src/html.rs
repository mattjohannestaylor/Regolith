//! The layout of the safe HTML subset (`rg-html`, 6.18.4; D67 layout part, DEFAULTED to own layout).
//!
//! The sanitizer of `blocks` produces a tree of allowlisted elements. This module turns such a tree
//! into positioned drawing operations through the [`HtmlRenderer`] trait. The one implementation
//! here, [`OwnLayout`], is a minimal block-and-inline flow with no new dependency: paragraphs,
//! headings, lists, tables with grid lines, quotes, rules, and the text styles of the subset.
//!
//! Text is drawn in CommitMono, the font the app ships and bundles into the SVG renderer's font database (D181,
//! D259), and measured with its fixed advance: [`COMMIT_EM`] of an em for every character in every face, one em for a
//! wide character (Chinese, Japanese, Korean, emoji). That makes the layout deterministic across machines, so it can
//! be golden-tested, and it matches the drawn text in the window and in the PDF writer, which measures the same
//! advance. Words of one style on one line are emitted as one text operation with their spaces, so a run boundary
//! (`a <b>bold</b> word`) never loses the space next to it (ED-5). [`glyph_em`] still reports Inter's advances
//! (D125) for callers that draw with Inter.
//!
//! The input types here are plain data, so this crate keeps no dependency on `blocks`
//! (`docs/code_documentation/crate-graph.toml`). The conversion from the sanitizer's tree is in `blocks`.
//!
//! Nothing here runs code, opens the network or reads and writes files (P12). Layout is bounded:
//! depth, and a cap on the number of drawing operations, after which `truncated` is set.
//!
//! Written, not compiled (D54).

use crate::contract::Theme;
use crate::inter_widths::{BOLD, REGULAR};

/// Whether a character takes a full em: Hangul, CJK, full-width forms and the emoji blocks.
/// The width of `text` in CommitMono at `size`.
pub fn commit_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| if is_wide(c) { 1.0 } else { COMMIT_EM })
        .sum::<f32>()
        * size
}

fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD)
}

/// The width of one character in em, in the proportional face: Inter's own advance when the table has the character,
/// one em for a wide character and 0.6 em for any other (D125).
pub fn glyph_em(c: char, bold: bool) -> f32 {
    let table = if bold { BOLD } else { REGULAR };
    match table.binary_search_by_key(&(c as u32), |&(code, _)| code) {
        Ok(i) => f32::from(table[i].1) / 1000.0,
        Err(_) if is_wide(c) => 1.0,
        Err(_) => 0.6,
    }
}

/// CommitMono's advance, in em: every glyph of every face is 560 units of 1000 (D181).
pub const COMMIT_EM: f32 = 0.56;

/// Font size of text with no size of its own, in layout units (1 unit is 1 px at 100 %).
pub const BASE_SIZE: f32 = 14.0;
/// Line height as a multiple of the largest font size on the line.
pub const LINE_GAP: f32 = 1.35;
/// Most drawing operations one layout may produce; beyond it the rest is dropped and `truncated` is set.
pub const MAX_OPS: usize = 50_000;
/// Deepest element nesting the layout follows.
const MAX_DEPTH: usize = 64;

/// An sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Color {
    /// `#rrggbb`, lower case.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Parse `#rgb`, `#rrggbb` or one of a few names. Anything else (such as `var(--x)`) is `None`, and
/// the caller keeps the inherited color.
pub fn parse_color(value: &str) -> Option<Color> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 => {
                let d: Vec<u8> = hex
                    .chars()
                    .map(|c| c.to_digit(16).map(|d| d as u8 * 17))
                    .collect::<Option<_>>()?;
                Some(Color {
                    r: d[0],
                    g: d[1],
                    b: d[2],
                })
            }
            6 => {
                let p = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
                Some(Color {
                    r: p(0)?,
                    g: p(2)?,
                    b: p(4)?,
                })
            }
            _ => None,
        };
    }
    let (r, g, b) = match v.as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "red" => (220, 38, 38),
        "green" => (22, 163, 74),
        "blue" => (37, 99, 235),
        "orange" => (234, 88, 12),
        "yellow" => (234, 179, 8),
        _ => return None,
    };
    Some(Color { r, g, b })
}

/// A node of the input tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HtmlNode {
    /// Decoded text.
    Text(String),
    /// An element.
    Element(HtmlElement),
}

/// An element with its attributes (other than `style`) and its canonical `style` string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlElement {
    /// The tag name.
    pub tag: String,
    /// Attributes in source order.
    pub attrs: Vec<(String, String)>,
    /// The `style` attribute, `prop: value; ...`, or empty.
    pub style: String,
    /// Children.
    pub children: Vec<HtmlNode>,
}

impl HtmlElement {
    /// The value of an attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A whole input tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HtmlDocument {
    /// Top-level nodes.
    pub nodes: Vec<HtmlNode>,
}

/// The font face of a text operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Proportional, upright.
    Regular,
    /// Proportional, bold.
    Bold,
    /// Proportional, italic.
    Italic,
    /// Proportional, bold and italic.
    BoldItalic,
    /// Monospace.
    Mono,
}

/// One drawing operation, in layout units from the top left of the layout.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawOp {
    /// A filled rectangle.
    Rect {
        /// Left.
        x: f32,
        /// Top.
        y: f32,
        /// Width.
        w: f32,
        /// Height.
        h: f32,
        /// Fill color.
        fill: Color,
    },
    /// A run of text placed on its baseline.
    Text {
        /// Left edge.
        x: f32,
        /// Baseline.
        y: f32,
        /// Font size.
        size: f32,
        /// Face.
        face: Face,
        /// Color.
        color: Color,
        /// The text, with no line breaks.
        text: String,
        /// Underlined.
        underline: bool,
        /// Struck through.
        strike: bool,
    },
    /// A straight line.
    Line {
        /// Start x.
        x1: f32,
        /// Start y.
        y1: f32,
        /// End x.
        x2: f32,
        /// End y.
        y2: f32,
        /// Stroke width.
        width: f32,
        /// Stroke color.
        color: Color,
    },
    /// The place of something the caller draws itself (see [`placed`]).
    Placed {
        /// What was given to [`placed`].
        id: usize,
        /// Left edge.
        x: f32,
        /// Baseline.
        y: f32,
        /// The size of one em there.
        size: f32,
        /// Its height above the baseline.
        up: f32,
        /// Its depth below the baseline.
        down: f32,
    },
}

/// The tag of [`placed`]. No HTML has it: the sanitizer lets only known tags through.
const PLACED: &str = "rg-placed";

/// An element that keeps room in a line for something the caller draws, such as a formula. The sizes are in em of the
/// text it stands in; the layout answers with a [`DrawOp::Placed`]. What is wider than the line is made smaller.
pub fn placed(id: usize, width: f32, up: f32, down: f32) -> HtmlNode {
    let attr = |name: &str, value: String| (name.to_string(), value);
    HtmlNode::Element(HtmlElement {
        tag: PLACED.to_string(),
        attrs: vec![
            attr("id", id.to_string()),
            attr("width", width.to_string()),
            attr("up", up.to_string()),
            attr("down", down.to_string()),
        ],
        style: String::new(),
        children: Vec::new(),
    })
}

/// The laid-out block: its size and what to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct HtmlLayout {
    /// Width used.
    pub width: f32,
    /// Height used.
    pub height: f32,
    /// The drawing operations, in paint order.
    pub ops: Vec<DrawOp>,
    /// Whether the operation cap cut the layout short.
    pub truncated: bool,
}

impl HtmlLayout {
    /// The layout as a deterministic SVG document, used for golden tests and for the PDF writer's
    /// vector check. Not an output format of the product.
    pub fn svg(&self) -> String {
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
            n(self.width),
            n(self.height),
            n(self.width),
            n(self.height)
        );
        for op in &self.ops {
            match op {
                DrawOp::Placed { .. } => {}
                DrawOp::Rect { x, y, w, h, fill } => out.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                    n(*x),
                    n(*y),
                    n(*w),
                    n(*h),
                    fill.hex()
                )),
                DrawOp::Line { x1, y1, x2, y2, width, color } => out.push_str(&format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
                    n(*x1),
                    n(*y1),
                    n(*x2),
                    n(*y2),
                    color.hex(),
                    n(*width)
                )),
                DrawOp::Text { x, y, size, face, color, text, underline, strike } => {
                    // ED-5 (D259): CommitMono by name, which the window's SVG font database
                    // holds (`app-ui/src/bundled.rs`); a generic family there resolves to
                    // whatever face the system lists first.
                    let (family, weight, style) = match face {
                        Face::Regular | Face::Mono => ("CommitMono", "normal", "normal"),
                        Face::Bold => ("CommitMono", "bold", "normal"),
                        Face::Italic => ("CommitMono", "normal", "italic"),
                        Face::BoldItalic => ("CommitMono", "bold", "italic"),
                    };
                    let deco = match (underline, strike) {
                        (true, true) => "underline line-through",
                        (true, false) => "underline",
                        (false, true) => "line-through",
                        _ => "none",
                    };
                    out.push_str(&format!(
                        "<text xml:space=\"preserve\" x=\"{}\" y=\"{}\" font-size=\"{}\" font-family=\"{}\" font-weight=\"{}\" font-style=\"{}\" text-decoration=\"{}\" fill=\"{}\">{}</text>",
                        n(*x),
                        n(*y),
                        n(*size),
                        family,
                        weight,
                        style,
                        deco,
                        color.hex(),
                        escape(text)
                    ));
                }
            }
        }
        out.push_str("</svg>");
        out
    }
}

fn n(v: f32) -> String {
    format!("{v:.2}")
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// A layout backend (D67, 6.18.9). Implementations must be pure: the same tree, width and theme give
/// the same operations, and no implementation may read files, open the network or run code.
pub trait HtmlRenderer: Send + Sync {
    /// A stable name and version, part of the cache key so that changing the backend redraws.
    fn name(&self) -> String;

    /// Lay out a tree within `width` layout units, with the colors of `theme`.
    fn layout(&self, doc: &HtmlDocument, width: f32, theme: &Theme) -> HtmlLayout;
}

/// The minimal own layout of the safe subset (D67 layout part, DEFAULTED).
#[derive(Clone, Copy, Debug, Default)]
pub struct OwnLayout;

impl HtmlRenderer for OwnLayout {
    fn name(&self) -> String {
        "own-layout-1".to_string()
    }

    fn layout(&self, doc: &HtmlDocument, width: f32, theme: &Theme) -> HtmlLayout {
        let w = if width.is_finite() && width >= 1.0 {
            width.min(4000.0)
        } else {
            1.0
        };
        let fg = parse_color(&theme.foreground).unwrap_or(Color { r: 0, g: 0, b: 0 });
        let base = Style {
            size: BASE_SIZE,
            bold: false,
            italic: false,
            mono: false,
            pre: false,
            underline: false,
            strike: false,
            color: fg,
            align: Align::Left,
        };
        let mut ctx = Ctx {
            ops: Vec::new(),
            truncated: false,
        };
        let height = layout_children(&mut ctx, &doc.nodes, 0.0, 0.0, w, base, None, 0);
        HtmlLayout {
            width: w,
            height,
            ops: ctx.ops,
            truncated: ctx.truncated,
        }
    }
}

// ---- internals ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug)]
struct Style {
    size: f32,
    bold: bool,
    italic: bool,
    mono: bool,
    /// Spaces and line ends count, as in `pre`.
    pre: bool,
    underline: bool,
    strike: bool,
    color: Color,
    align: Align,
}

impl Style {
    fn face(&self) -> Face {
        if self.mono {
            return Face::Mono;
        }
        match (self.bold, self.italic) {
            (true, true) => Face::BoldItalic,
            (true, false) => Face::Bold,
            (false, true) => Face::Italic,
            _ => Face::Regular,
        }
    }

    /// The width of `text` at this style's size, in CommitMono: [`COMMIT_EM`] a character, one em for a wide one.
    fn text_w(&self, text: &str) -> f32 {
        commit_width(text, self.size)
    }

    /// The width of the space between two words.
    fn space_w(&self) -> f32 {
        COMMIT_EM * self.size
    }

    /// Whether `other` draws exactly like `self`, so the two can share one text operation.
    fn same_run(&self, other: &Style) -> bool {
        self.face() == other.face()
            && self.size == other.size
            && self.color == other.color
            && self.underline == other.underline
            && self.strike == other.strike
    }
}

struct Ctx {
    ops: Vec<DrawOp>,
    truncated: bool,
}

impl Ctx {
    fn push(&mut self, op: DrawOp) {
        if self.ops.len() >= MAX_OPS {
            self.truncated = true;
        } else {
            self.ops.push(op);
        }
    }
}

/// Box properties of one block element.
#[derive(Clone, Debug)]
struct Boxy {
    /// top, right, bottom, left.
    pad: [f32; 4],
    /// top, bottom.
    margin: [f32; 2],
    bg: Option<Color>,
    border: Option<(f32, Color)>,
    indent: f32,
}

impl Default for Boxy {
    fn default() -> Self {
        Boxy {
            pad: [0.0; 4],
            margin: [0.0; 2],
            bg: None,
            border: None,
            indent: 0.0,
        }
    }
}

fn is_inline(tag: &str) -> bool {
    matches!(
        tag,
        "span"
            | "strong"
            | "b"
            | "em"
            | "i"
            | "u"
            | "s"
            | "code"
            | "kbd"
            | "samp"
            | "small"
            | "sub"
            | "sup"
            | "mark"
            | "abbr"
            | "a"
            | "img"
            | "br"
            | PLACED
    )
}

fn tag_style(tag: &str, parent: Style) -> Style {
    let mut s = parent;
    match tag {
        "h1" => {
            s.size = parent.size * 2.0;
            s.bold = true
        }
        "h2" => {
            s.size = parent.size * 1.6;
            s.bold = true
        }
        "h3" => {
            s.size = parent.size * 1.35;
            s.bold = true
        }
        "h4" => {
            s.size = parent.size * 1.15;
            s.bold = true
        }
        "h5" | "th" | "strong" | "b" | "dt" | "summary" => s.bold = true,
        "h6" => {
            s.size = parent.size * 0.9;
            s.bold = true
        }
        "em" | "i" | "caption" | "figcaption" => s.italic = true,
        "u" | "a" => s.underline = true,
        "s" => s.strike = true,
        "code" | "kbd" | "samp" => s.mono = true,
        "pre" => {
            s.mono = true;
            s.pre = true
        }
        "small" => s.size = parent.size * 0.85,
        "sub" | "sup" => s.size = parent.size * 0.75,
        _ => {}
    }
    s
}

fn default_margin(tag: &str, size: f32) -> [f32; 2] {
    let half = 0.5 * size;
    match tag {
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "pre" | "blockquote"
        | "table" | "figure" | "dl" | "details" | "hr" => [half, half],
        "li" | "dt" | "dd" => [0.15 * size, 0.15 * size],
        _ => [0.0, 0.0],
    }
}

fn declarations(style: &str) -> Vec<(String, String)> {
    style
        .split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

fn px(v: &str) -> Option<f32> {
    let t = v.trim().trim_end_matches("px").trim();
    let n: f32 = t.parse().ok()?;
    (n.is_finite() && (0.0..=2000.0).contains(&n)).then_some(n)
}

fn four(v: &str) -> Option<[f32; 4]> {
    let vals: Vec<f32> = v.split_whitespace().map(px).collect::<Option<Vec<f32>>>()?;
    Some(match vals.as_slice() {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => return None,
    })
}

fn apply(decls: &[(String, String)], st: &mut Style, bx: &mut Boxy) {
    for (k, v) in decls {
        match k.as_str() {
            "color" => {
                if let Some(c) = parse_color(v) {
                    st.color = c;
                }
            }
            "background-color" | "background" => {
                if let Some(c) = parse_color(v) {
                    bx.bg = Some(c);
                }
            }
            "font-weight" => {
                st.bold = matches!(v.as_str(), "bold" | "bolder")
                    || v.parse::<u32>().is_ok_and(|n| n >= 600);
            }
            "font-style" => st.italic = matches!(v.as_str(), "italic" | "oblique"),
            "text-decoration" | "text-decoration-line" => {
                st.underline = v.contains("underline");
                st.strike = v.contains("line-through");
            }
            "text-align" => {
                st.align = match v.as_str() {
                    "center" => Align::Center,
                    "right" => Align::Right,
                    _ => Align::Left,
                }
            }
            "font-size" => {
                if let Some(p) = px(v).filter(|p| *p > 0.0) {
                    st.size = p.min(72.0);
                }
            }
            "padding" => {
                if let Some(f) = four(v) {
                    bx.pad = f;
                }
            }
            "padding-top" => set1(&mut bx.pad[0], v),
            "padding-right" => set1(&mut bx.pad[1], v),
            "padding-bottom" => set1(&mut bx.pad[2], v),
            "padding-left" => set1(&mut bx.pad[3], v),
            "margin-top" => set1(&mut bx.margin[0], v),
            "margin-bottom" => set1(&mut bx.margin[1], v),
            "border" => {
                let mut width = None;
                let mut color = None;
                for tok in v.split_whitespace() {
                    if width.is_none() {
                        width = px(tok);
                    }
                    if color.is_none() {
                        color = parse_color(tok);
                    }
                }
                if let Some(w) = width {
                    bx.border = Some((
                        w.max(1.0),
                        color.unwrap_or(Color {
                            r: 153,
                            g: 153,
                            b: 153,
                        }),
                    ));
                }
            }
            _ => {}
        }
    }
}

fn set1(slot: &mut f32, v: &str) {
    if let Some(p) = px(v) {
        *slot = p;
    }
}

#[derive(Clone, Debug)]
enum Piece {
    Chunk {
        text: String,
        style: Style,
        space: bool,
        thing: Option<Thing>,
    },
    Break,
}

/// Something of the caller's in a line, in layout units.
#[derive(Clone, Copy, Debug)]
struct Thing {
    id: usize,
    width: f32,
    up: f32,
    down: f32,
    /// How much of its size is left after it was made to fit.
    scale: f32,
}

/// Collects inline pieces. `pending` is whether whitespace ended the last text, so the next word
/// gets a space before it even when it starts another element.
#[derive(Default)]
struct Collector {
    pieces: Vec<Piece>,
    pending: bool,
}

impl Collector {
    fn text(&mut self, t: &str, style: Style) {
        if style.pre {
            self.kept_text(t, style);
            return;
        }
        let mut space = self.pending;
        let mut word = String::new();
        for ch in t.chars() {
            if ch.is_whitespace() {
                if !word.is_empty() {
                    self.pieces.push(Piece::Chunk {
                        text: std::mem::take(&mut word),
                        style,
                        space,
                        thing: None,
                    });
                }
                space = true;
            } else {
                word.push(ch);
            }
        }
        if !word.is_empty() {
            self.pieces.push(Piece::Chunk {
                text: word,
                style,
                space,
                thing: None,
            });
            space = false;
        }
        self.pending = space;
    }

    /// Text with its spaces and line ends. A long line may still wrap before a word.
    fn kept_text(&mut self, t: &str, style: Style) {
        for (i, line) in t.split('\n').enumerate() {
            if i > 0 {
                self.brk();
            }
            let line = line.trim_end_matches('\r').replace('\t', "    ");
            let mut start = 0;
            let mut in_word = false;
            for (at, ch) in line.char_indices() {
                if ch.is_whitespace() && in_word {
                    self.chunk(&line[start..at], style);
                    start = at;
                }
                in_word = !ch.is_whitespace();
            }
            if start < line.len() {
                self.chunk(&line[start..], style);
            }
        }
    }

    fn chunk(&mut self, text: &str, style: Style) {
        self.pieces.push(Piece::Chunk {
            text: text.to_string(),
            style,
            space: false,
            thing: None,
        });
    }

    fn thing(&mut self, e: &HtmlElement, style: Style) {
        let em = |name: &str| {
            e.attr(name)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
        };
        let id = e.attr("id").and_then(|v| v.parse().ok());
        let (Some(id), Some(width), Some(up), Some(down)) = (id, em("width"), em("up"), em("down"))
        else {
            return;
        };
        self.pieces.push(Piece::Chunk {
            text: String::new(),
            style,
            space: self.pending,
            thing: Some(Thing {
                id,
                width: width * style.size,
                up: up * style.size,
                down: down * style.size,
                scale: 1.0,
            }),
        });
        self.pending = false;
    }

    fn brk(&mut self) {
        self.pieces.push(Piece::Break);
        self.pending = false;
    }

    fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn take(&mut self) -> Vec<Piece> {
        self.pending = false;
        std::mem::take(&mut self.pieces)
    }
}

fn collect(node: &HtmlNode, style: Style, col: &mut Collector, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match node {
        HtmlNode::Text(t) => col.text(t, style),
        HtmlNode::Element(e) => match e.tag.as_str() {
            "br" => col.brk(),
            PLACED => col.thing(e, style),
            "img" => {
                let alt = e
                    .attr("alt")
                    .filter(|a| !a.trim().is_empty())
                    .unwrap_or("image");
                col.text(&format!("[{alt}]"), style);
            }
            _ => {
                let mut s = tag_style(&e.tag, style);
                let mut bx = Boxy::default();
                apply(&declarations(&e.style), &mut s, &mut bx);
                for c in &e.children {
                    collect(c, s, col, depth + 1);
                }
            }
        },
    }
}

#[derive(Default)]
struct Line {
    items: Vec<Placed>,
    width: f32,
    size: f32,
}

impl Line {
    fn new(size: f32) -> Line {
        Line {
            size,
            ..Line::default()
        }
    }

    /// The baseline below the top of the line, and the line's height. Something tall makes room for itself.
    fn rise(&self) -> (f32, f32) {
        let things = || self.items.iter().filter_map(|item| item.thing);
        if things().next().is_none() {
            return (self.size, self.size * LINE_GAP);
        }
        let up = things().fold(self.size, |up, t| up.max(t.up));
        let down = things().fold(self.size * (LINE_GAP - 1.0), |down, t| down.max(t.down));
        (up, up + down)
    }
}

struct Placed {
    text: String,
    style: Style,
    x: f32,
    thing: Option<Thing>,
}

impl Placed {
    fn end(&self) -> f32 {
        self.x
            + self
                .thing
                .map_or_else(|| self.style.text_w(&self.text), |t| t.width)
    }
}

/// Greedy word wrap of `pieces` within `w`, drawn from `(x, y)`. Returns the height used.
fn flow(ctx: &mut Ctx, pieces: Vec<Piece>, x: f32, y: f32, w: f32, style: Style) -> f32 {
    let mut lines: Vec<Line> = Vec::new();
    let mut cur = Line::new(style.size);
    for p in pieces {
        match p {
            Piece::Break => lines.push(std::mem::replace(&mut cur, Line::new(style.size))),
            Piece::Chunk {
                text,
                style: s,
                space,
                thing,
            } => {
                let thing = thing.map(|t| {
                    let k = (w / t.width.max(1e-3)).min(1.0);
                    Thing {
                        id: t.id,
                        width: t.width * k,
                        up: t.up * k,
                        down: t.down * k,
                        scale: k,
                    }
                });
                let tw = thing.map_or_else(|| s.text_w(&text), |t| t.width);
                let sp = if space && !cur.items.is_empty() {
                    s.space_w()
                } else {
                    0.0
                };
                if !cur.items.is_empty() && cur.width + sp + tw > w {
                    lines.push(std::mem::replace(&mut cur, Line::new(style.size)));
                    cur.size = cur.size.max(s.size);
                    cur.items.push(Placed {
                        text,
                        style: s,
                        x: 0.0,
                        thing,
                    });
                    cur.width = tw;
                } else {
                    let x0 = cur.width + sp;
                    cur.size = cur.size.max(s.size);
                    cur.items.push(Placed {
                        text,
                        style: s,
                        x: x0,
                        thing,
                    });
                    cur.width = x0 + tw;
                }
            }
        }
    }
    if !cur.items.is_empty() {
        lines.push(cur);
    }
    let mut cy = y;
    for line in lines {
        let shift = match style.align {
            Align::Left => 0.0,
            Align::Center => ((w - line.width) / 2.0).max(0.0),
            Align::Right => (w - line.width).max(0.0),
        };
        let (up, height) = line.rise();
        let baseline = cy + up;
        // ED-5: words of one style join into one run with their spaces. At a style
        // boundary the space goes to the side without an underline or strike line,
        // so it is drawn but never decorated.
        let mut runs: Vec<(f32, Style, String, f32)> = Vec::new();
        let mut after_thing = false;
        for it in line.items {
            let end = it.end();
            if let Some(t) = it.thing {
                ctx.push(DrawOp::Placed {
                    id: t.id,
                    x: x + shift + it.x,
                    y: baseline,
                    size: it.style.size * t.scale,
                    up: t.up,
                    down: t.down,
                });
                after_thing = true;
                continue;
            }
            if std::mem::take(&mut after_thing) {
                runs.push((it.x, it.style, it.text, end));
                continue;
            }
            let gap = runs.last().is_some_and(|r| it.x > r.3 + 0.001);
            match runs.last_mut() {
                Some(r) if r.1.same_run(&it.style) => {
                    if gap {
                        r.2.push(' ');
                    }
                    r.2.push_str(&it.text);
                    r.3 = end;
                }
                Some(r) if gap && !r.1.underline && !r.1.strike => {
                    r.2.push(' ');
                    r.3 += r.1.space_w();
                    runs.push((it.x, it.style, it.text, end));
                }
                Some(r) if gap => {
                    let at = r.3;
                    runs.push((at, it.style, format!(" {}", it.text), end));
                }
                _ => runs.push((it.x, it.style, it.text, end)),
            }
        }
        for (at, s, text, _) in runs {
            ctx.push(DrawOp::Text {
                x: x + shift + at,
                y: baseline,
                size: s.size,
                face: s.face(),
                color: s.color,
                text,
                underline: s.underline,
                strike: s.strike,
            });
        }
        cy += height;
    }
    cy - y
}

/// Lay out a run of sibling nodes. Inline nodes are gathered into one flow; block elements break
/// the flow. `prefix` is a list marker placed before the first text.
#[allow(clippy::too_many_arguments)]
fn layout_children(
    ctx: &mut Ctx,
    nodes: &[HtmlNode],
    x: f32,
    y: f32,
    w: f32,
    style: Style,
    prefix: Option<String>,
    depth: usize,
) -> f32 {
    if depth > MAX_DEPTH {
        return 0.0;
    }
    let mut cy = y;
    let mut col = Collector::default();
    if let Some(p) = prefix {
        col.text(&p, style);
    }
    for n in nodes {
        match n {
            HtmlNode::Element(e) if !is_inline(&e.tag) => {
                if !col.is_empty() {
                    let pieces = col.take();
                    cy += flow(ctx, pieces, x, cy, w, style);
                }
                cy += layout_block(ctx, e, x, cy, w, style, None, depth + 1);
            }
            other => collect(other, style, &mut col, depth + 1),
        }
    }
    if !col.is_empty() {
        let pieces = col.take();
        cy += flow(ctx, pieces, x, cy, w, style);
    }
    cy - y
}

/// Lay out one block element at `(x, y)` within `w`. Returns its full height, margins included.
#[allow(clippy::too_many_arguments)]
fn layout_block(
    ctx: &mut Ctx,
    e: &HtmlElement,
    x: f32,
    y: f32,
    w: f32,
    parent: Style,
    prefix: Option<String>,
    depth: usize,
) -> f32 {
    if depth > MAX_DEPTH {
        return 0.0;
    }
    let mut st = tag_style(&e.tag, parent);
    let mut bx = Boxy {
        margin: default_margin(&e.tag, st.size),
        ..Boxy::default()
    };
    if matches!(e.tag.as_str(), "ul" | "ol" | "dd" | "blockquote") {
        bx.indent = if e.tag == "blockquote" {
            1.2 * st.size
        } else {
            2.0 * st.size
        };
    }
    if e.tag == "pre" {
        bx.pad = [0.5 * st.size; 4];
        bx.bg = Some(Color {
            r: 240,
            g: 240,
            b: 240,
        });
    }
    apply(&declarations(&e.style), &mut st, &mut bx);
    let top = y + bx.margin[0];

    match e.tag.as_str() {
        "hr" => {
            let rule_y = top + 0.5;
            let color = bx.border.map(|b| b.1).unwrap_or(Color {
                r: 153,
                g: 153,
                b: 153,
            });
            ctx.push(DrawOp::Line {
                x1: x,
                y1: rule_y,
                x2: x + w,
                y2: rule_y,
                width: 1.0,
                color,
            });
            return bx.margin[0] + 1.0 + bx.margin[1];
        }
        "table" => {
            let h = layout_table(ctx, e, x + bx.indent, top, w - bx.indent, st, depth + 1);
            return bx.margin[0] + h + bx.margin[1];
        }
        _ => {}
    }

    let inner_x = x + bx.indent + bx.pad[3];
    let inner_w = (w - bx.indent - bx.pad[1] - bx.pad[3]).max(1.0);
    let content_top = top + bx.pad[0];
    let idx = ctx.ops.len();
    let content_h = if matches!(e.tag.as_str(), "ul" | "ol") {
        let ordered = e.tag == "ol";
        let mut cy = content_top;
        let start = e.attr("start").and_then(|s| s.trim().parse::<usize>().ok());
        let mut count = start.map_or(0, |n| n.saturating_sub(1));
        for c in &e.children {
            match c {
                HtmlNode::Element(li) if li.tag == "li" => {
                    count += 1;
                    let marker = if ordered {
                        format!("{count}. ")
                    } else {
                        "\u{2022} ".to_string()
                    };
                    cy += layout_block(ctx, li, inner_x, cy, inner_w, st, Some(marker), depth + 1);
                }
                other => {
                    cy += layout_children(
                        ctx,
                        std::slice::from_ref(other),
                        inner_x,
                        cy,
                        inner_w,
                        st,
                        None,
                        depth + 1,
                    );
                }
            }
        }
        cy - content_top
    } else {
        layout_children(
            ctx,
            &e.children,
            inner_x,
            content_top,
            inner_w,
            st,
            prefix,
            depth + 1,
        )
    };
    let box_h = bx.pad[0] + content_h + bx.pad[2];
    // Backgrounds and borders are drawn first, behind the content they enclose.
    let mut under = Vec::new();
    if let Some(bg) = bx.bg {
        under.push(DrawOp::Rect {
            x: x + bx.indent,
            y: top,
            w: (w - bx.indent).max(1.0),
            h: box_h,
            fill: bg,
        });
    }
    if let Some((bw, color)) = bx.border {
        let (bx0, by0, bw_total, bh) = (x + bx.indent, top, (w - bx.indent).max(1.0), box_h);
        under.push(DrawOp::Rect {
            x: bx0,
            y: by0,
            w: bw_total,
            h: bw,
            fill: color,
        });
        under.push(DrawOp::Rect {
            x: bx0,
            y: by0 + bh - bw,
            w: bw_total,
            h: bw,
            fill: color,
        });
        under.push(DrawOp::Rect {
            x: bx0,
            y: by0,
            w: bw,
            h: bh,
            fill: color,
        });
        under.push(DrawOp::Rect {
            x: bx0 + bw_total - bw,
            y: by0,
            w: bw,
            h: bh,
            fill: color,
        });
    }
    if e.tag == "blockquote" {
        under.push(DrawOp::Rect {
            x: x + 0.5 * bx.indent,
            y: top,
            w: 3.0,
            h: box_h,
            fill: Color {
                r: 153,
                g: 153,
                b: 153,
            },
        });
    }
    if !under.is_empty() {
        let tail = ctx.ops.split_off(idx.min(ctx.ops.len()));
        for op in under {
            ctx.push(op);
        }
        for op in tail {
            ctx.push(op);
        }
    }
    bx.margin[0] + box_h + bx.margin[1]
}

/// A table: rows from `tr` (directly or inside `thead`, `tbody`, `tfoot`), columns of equal width,
/// a grid of thin lines. Returns the height of the table, without its margins.
fn layout_table(
    ctx: &mut Ctx,
    e: &HtmlElement,
    x: f32,
    y: f32,
    w: f32,
    st: Style,
    depth: usize,
) -> f32 {
    if depth > MAX_DEPTH {
        return 0.0;
    }
    let mut rows: Vec<&HtmlElement> = Vec::new();
    for c in &e.children {
        if let HtmlNode::Element(r) = c {
            match r.tag.as_str() {
                "tr" => rows.push(r),
                "thead" | "tbody" | "tfoot" => {
                    for cc in &r.children {
                        if let HtmlNode::Element(tr) = cc
                            && tr.tag == "tr"
                        {
                            rows.push(tr);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let cells: Vec<Vec<&HtmlElement>> = rows
        .iter()
        .map(|r| {
            r.children
                .iter()
                .filter_map(|c| match c {
                    HtmlNode::Element(cell) if cell.tag == "td" || cell.tag == "th" => Some(cell),
                    _ => None,
                })
                .take(64)
                .collect()
        })
        .collect();
    let ncols = cells.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let col_w = w / ncols as f32;
    let mut cy = y;
    for row in &cells {
        let mut row_h = 0.0f32;
        for (ci, cell) in row.iter().enumerate() {
            let mut cst = st;
            if cell.tag == "th" {
                cst.bold = true;
            }
            let mut dummy = Boxy::default();
            apply(&declarations(&cell.style), &mut cst, &mut dummy);
            let cx = x + ci as f32 * col_w;
            let content = layout_children(
                ctx,
                &cell.children,
                cx + 4.0,
                cy + 4.0,
                (col_w - 8.0).max(1.0),
                cst,
                None,
                depth + 1,
            );
            row_h = row_h.max(content + 8.0);
        }
        let grid = Color {
            r: 153,
            g: 153,
            b: 153,
        };
        for ci in 0..ncols {
            let x0 = x + ci as f32 * col_w;
            let x1 = x0 + col_w;
            ctx.push(DrawOp::Line {
                x1: x0,
                y1: cy,
                x2: x1,
                y2: cy,
                width: 1.0,
                color: grid,
            });
            ctx.push(DrawOp::Line {
                x1: x0,
                y1: cy + row_h,
                x2: x1,
                y2: cy + row_h,
                width: 1.0,
                color: grid,
            });
            ctx.push(DrawOp::Line {
                x1: x0,
                y1: cy,
                x2: x0,
                y2: cy + row_h,
                width: 1.0,
                color: grid,
            });
        }
        cy += row_h;
    }
    if !cells.is_empty() {
        let x_end = x + ncols as f32 * col_w;
        ctx.push(DrawOp::Line {
            x1: x_end,
            y1: y,
            x2: x_end,
            y2: cy,
            width: 1.0,
            color: Color {
                r: 153,
                g: 153,
                b: 153,
            },
        });
    }
    cy - y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_tables_are_sorted_so_they_can_be_searched() {
        assert!(REGULAR.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(BOLD.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(
            REGULAR.len(),
            BOLD.len(),
            "both faces have the same characters"
        );
    }

    #[test]
    fn a_glyph_is_as_wide_as_inter_makes_it_and_bold_is_wider() {
        assert!(glyph_em('i', false) < 0.3, "a narrow letter");
        assert!(glyph_em('W', false) > 0.9, "a wide letter");
        assert!(glyph_em('i', false) < glyph_em('W', false));
        assert!(
            glyph_em('a', true) > glyph_em('a', false),
            "bold is wider than regular"
        );
        assert!(
            (glyph_em(' ', false) - 0.281).abs() < 0.001,
            "the space of Inter Regular"
        );
    }

    #[test]
    fn a_wide_character_is_one_em_and_an_unknown_one_is_six_tenths() {
        assert_eq!(glyph_em('日', false), 1.0, "Chinese");
        assert_eq!(glyph_em('한', true), 1.0, "Korean");
        assert_eq!(glyph_em('\u{1F600}', false), 1.0, "an emoji");
        assert_eq!(
            glyph_em('\u{0301}', false),
            0.6,
            "a combining mark is not in the table"
        );
    }

    fn theme() -> Theme {
        Theme {
            id: "light".into(),
            foreground: "#111111".into(),
            background: "#ffffff".into(),
        }
    }

    fn el(tag: &str, style: &str, children: Vec<HtmlNode>) -> HtmlNode {
        HtmlNode::Element(HtmlElement {
            tag: tag.into(),
            attrs: Vec::new(),
            style: style.into(),
            children,
        })
    }

    fn txt(s: &str) -> HtmlNode {
        HtmlNode::Text(s.into())
    }

    fn texts(l: &HtmlLayout) -> Vec<String> {
        l.ops
            .iter()
            .filter_map(|op| {
                if let DrawOp::Text { text, .. } = op {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn colors_parse_in_three_forms_and_refuse_the_rest() {
        assert_eq!(
            parse_color("#fff"),
            Some(Color {
                r: 255,
                g: 255,
                b: 255
            })
        );
        assert_eq!(
            parse_color("#1A2b3c"),
            Some(Color {
                r: 0x1a,
                g: 0x2b,
                b: 0x3c
            })
        );
        assert_eq!(
            parse_color("Red").map(|c| c.hex()),
            Some("#dc2626".to_string())
        );
        assert_eq!(parse_color("var(--rg-border)"), None);
        assert_eq!(parse_color("#zz0000"), None);
        assert_eq!(
            parse_color("#é00"),
            None,
            "non-ASCII is refused, not sliced"
        );
    }

    #[test]
    fn words_wrap_within_the_width_and_keep_their_order() {
        let doc = HtmlDocument {
            nodes: vec![el(
                "p",
                "",
                vec![txt("one two three four five six seven eight nine ten")],
            )],
        };
        let narrow = OwnLayout.layout(&doc, 80.0, &theme());
        let wide = OwnLayout.layout(&doc, 2000.0, &theme());
        let t = texts(&narrow);
        assert_eq!(
            t.join(" "),
            "one two three four five six seven eight nine ten"
        );
        assert!(narrow.height > wide.height, "narrow wraps to more lines");
        let baselines: std::collections::BTreeSet<u32> = narrow
            .ops
            .iter()
            .filter_map(|op| {
                if let DrawOp::Text { y, .. } = op {
                    Some((*y * 100.0) as u32)
                } else {
                    None
                }
            })
            .collect();
        assert!(baselines.len() > 1);
    }

    #[test]
    fn inline_styles_keep_the_space_rule_of_html() {
        let doc = HtmlDocument {
            nodes: vec![el(
                "p",
                "",
                vec![
                    txt("a "),
                    el("strong", "", vec![txt("b")]),
                    txt("c"),
                    txt(" d"),
                ],
            )],
        };
        let l = OwnLayout.layout(&doc, 500.0, &theme());
        // ED-5 (D259): one run per style, spaces kept in the text exactly where HTML puts them:
        // after `a`, none between `b` and `c`, one inside `c d`.
        assert_eq!(texts(&l), vec!["a ", "b", "c d"]);
        let faces: Vec<Face> = l
            .ops
            .iter()
            .filter_map(|op| {
                if let DrawOp::Text { face, .. } = op {
                    Some(*face)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(faces, vec![Face::Regular, Face::Bold, Face::Regular]);
        let xs: Vec<f32> = l
            .ops
            .iter()
            .filter_map(|op| {
                if let DrawOp::Text { x, .. } = op {
                    Some(*x)
                } else {
                    None
                }
            })
            .collect();
        let em = COMMIT_EM * BASE_SIZE;
        assert!(
            (xs[1] - (xs[0] + 2.0 * em)).abs() < 0.01,
            "b starts after `a ` (two advances)"
        );
        assert!(
            (xs[2] - (xs[1] + em)).abs() < 0.01,
            "c starts right where b ends: no space"
        );
    }

    #[test]
    fn lists_get_markers_and_tables_get_grid_lines() {
        let li = |s: &str| el("li", "", vec![txt(s)]);
        let doc = HtmlDocument {
            nodes: vec![
                el("ol", "", vec![li("first"), li("second")]),
                el(
                    "table",
                    "",
                    vec![el(
                        "tr",
                        "",
                        vec![el("th", "", vec![txt("h")]), el("td", "", vec![txt("v")])],
                    )],
                ),
            ],
        };
        let l = OwnLayout.layout(&doc, 400.0, &theme());
        let t = texts(&l);
        // ED-5: the marker and its item text are one run (`1. first`).
        assert!(
            t.iter().any(|s| s.starts_with("1.")) && t.iter().any(|s| s.starts_with("2.")),
            "{t:?}"
        );
        assert!(t.contains(&"h".to_string()) && t.contains(&"v".to_string()));
        let lines = l
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Line { .. }))
            .count();
        assert_eq!(
            lines, 7,
            "three lines per cell for two cells, and one right edge"
        );
    }

    /// D360: a formula of the caller has its place in the line, on the baseline of the words, a tall one makes the line
    /// higher, and a wide one is made to fit.
    #[test]
    fn a_placed_thing_stands_on_the_baseline_and_makes_room() {
        let line = |width: f32, up: f32| {
            let doc = HtmlDocument {
                nodes: vec![el(
                    "p",
                    "",
                    vec![txt("a "), placed(7, width, up, 0.5), txt(", b")],
                )],
            };
            OwnLayout.layout(&doc, 200.0, &theme())
        };
        let ops = |l: &HtmlLayout| {
            let mut texts = Vec::new();
            let mut thing = None;
            for op in &l.ops {
                match op {
                    DrawOp::Text { x, y, text, .. } => texts.push((*x, *y, text.clone())),
                    DrawOp::Placed { id, x, y, size, .. } => thing = Some((*id, *x, *y, *size)),
                    _ => {}
                }
            }
            (texts, thing.expect("placed"))
        };
        let low = line(2.0, 0.5);
        let (texts, (id, x, y, size)) = ops(&low);
        let advance = COMMIT_EM * BASE_SIZE;
        assert_eq!((id, size), (7, BASE_SIZE));
        assert_eq!(texts.len(), 2);
        assert!((x - 2.0 * advance).abs() < 0.01, "after `a `: {x}");
        assert!(texts.iter().all(|t| t.1 == y), "one baseline");
        assert_eq!(texts[1].2, ", b");
        assert!((texts[1].0 - (x + 2.0 * BASE_SIZE)).abs() < 0.01);
        let high = line(2.0, 4.0);
        assert!((ops(&high).1.2 - y - 3.0 * BASE_SIZE).abs() < 0.01);
        assert!((high.height - low.height - 3.0 * BASE_SIZE).abs() < 0.01);
        let (_, (_, x, _, size)) = ops(&line(40.0, 1.0));
        assert_eq!(x, 0.0, "on a line of its own");
        assert!((size * 40.0 - 200.0).abs() < 0.01, "as wide as the page");
    }

    #[test]
    fn a_background_is_drawn_behind_its_text() {
        let doc = HtmlDocument {
            nodes: vec![el(
                "div",
                "background-color: #ff0000; padding: 4px",
                vec![txt("x")],
            )],
        };
        let l = OwnLayout.layout(&doc, 200.0, &theme());
        let rect_at = l
            .ops
            .iter()
            .position(|op| matches!(op, DrawOp::Rect { .. }))
            .expect("rect");
        let text_at = l
            .ops
            .iter()
            .position(|op| matches!(op, DrawOp::Text { .. }))
            .expect("text");
        assert!(rect_at < text_at);
    }

    #[test]
    fn layout_is_deterministic_and_svg_escapes_text() {
        let doc = HtmlDocument {
            nodes: vec![el("p", "", vec![txt("a < b & \"c\"")])],
        };
        let a = OwnLayout.layout(&doc, 300.0, &theme());
        let b = OwnLayout.layout(&doc, 300.0, &theme());
        assert_eq!(a, b);
        assert_eq!(a.svg(), b.svg());
        // Words are separate text elements, so each escaped character is checked on its own.
        assert!(
            a.svg().contains("&lt;")
                && a.svg().contains("&amp;")
                && a.svg().contains("&quot;c&quot;")
        );
        assert!(!a.svg().contains("<b "));
    }

    #[test]
    fn the_operation_cap_truncates_instead_of_growing() {
        let words: String = (0..(MAX_OPS + 10)).map(|_| "w ").collect();
        let doc = HtmlDocument {
            nodes: vec![el("p", "", vec![txt(&words)])],
        };
        // One word per line, so every word is its own operation (ED-5 joins words on a line).
        let l = OwnLayout.layout(&doc, 1.0, &theme());
        assert!(l.ops.len() <= MAX_OPS);
        assert!(l.truncated);
    }

    #[test]
    fn the_name_and_the_bad_width_are_safe() {
        assert_eq!(OwnLayout.name(), "own-layout-1");
        let doc = HtmlDocument {
            nodes: vec![txt("x")],
        };
        let l = OwnLayout.layout(&doc, f32::NAN, &theme());
        assert_eq!(l.width, 1.0);
        assert!(l.height.is_finite());
    }
}
