//! The print pipeline (6.18.10, REQ-CMD-6, REQ-BLK-14, D69): a note's text and drawn blocks become
//! pages of vector operations, the pages go to a PDF writer, and the bytes go to a [`PrintSink`].
//!
//! The pagination is the model of [`crate::print`] (`paginate`): a block that fits a page is not
//! split, a wider drawing is scaled to the text width with [`plan_print`] (REQ-BLK-14). Charts and
//! sanitized SVG are converted element by element to paths and text (their output is ours or was
//! sanitized, so the input is trusted to be small). Elements outside the converted subset are left
//! out and counted, and the count is reported in [`PrintResult::notes`]; nothing is silently wrong.
//! `rg-html` is drawn from the layout's operations, as vectors, so it needs no bitmap.
//!
//! The Linux print dialog (the XDG portal) is behind the `print-portal` feature: [`PortalSink`] opens it,
//! and without the feature it says so. [`FileSink`] writes the PDF where the user chooses. With the `print-portal` feature (D86) the
//! system dialog opens instead. Written, not compiled (D54).

use std::path::PathBuf;

use regolith_markdown_blocks::sanitize::{
    SanitizedHtml, SvgElement, SvgNode, sanitize_generated_svg,
};
use regolith_markdown_blocks::{BlockOutput, layout_html, plan_print};
use regolith_markdown_pdf_core::{
    PathSeg, PdfFont, PdfOp, PdfPage, PdfRgb, PdfWriteError, PdfWriter,
};
use regolith_markdown_render_diagrams::html::{Color, commit_width, parse_color};
use regolith_markdown_render_diagrams::{DrawOp, Face, HtmlLayout, Theme};

use crate::print::{PrintBlock, PrintKind, PrintSetup, paginate};

/// Line height of text, as a multiple of its size.
const LINE_GAP: f32 = 1.35;
/// Average glyph width of the proportional face, as a multiple of the size (the layout's estimate).
const GLYPH: f32 = 0.52;
/// Default size of body text in points.
pub const BODY_SIZE: f32 = 11.0;

/// One thing to print, in points.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintInput {
    /// Text, wrapped to the width of the page.
    Paragraph {
        /// What it is, for pagination.
        kind: PrintKind,
        /// The text.
        text: String,
        /// Font size.
        size: f32,
    },
    /// Laid out rows, each with its height and its operations from its own top left. A page may end
    /// after any of them.
    Rows {
        /// What it is, for pagination.
        kind: PrintKind,
        /// The rows from top to bottom.
        rows: Vec<(f32, Vec<PdfOp>)>,
        /// Whether the layout stopped at its limit.
        truncated: bool,
    },
    /// A drawing of its own size, its operations from its top left.
    Drawing {
        /// Width.
        width: f32,
        /// Height.
        height: f32,
        /// The operations.
        ops: Vec<PdfOp>,
        /// Elements that could not be converted and were left out.
        unsupported: usize,
    },
}

/// The paper and the document.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintOptions {
    /// Page width in points.
    pub page_width: f32,
    /// Page height in points.
    pub page_height: f32,
    /// Margin on all four sides, in points.
    pub margin: f32,
    /// The document title.
    pub title: String,
}

impl PrintOptions {
    /// A4 with 56 pt margins.
    pub fn a4(title: &str) -> PrintOptions {
        PrintOptions {
            page_width: 595.0,
            page_height: 842.0,
            margin: 56.0,
            title: title.to_string(),
        }
    }
}

/// What printing produced.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintResult {
    /// The pages, for tests and previews.
    pub pages: Vec<PdfPage>,
    /// The PDF bytes.
    pub bytes: Vec<u8>,
    /// What was simplified or left out, in plain words.
    pub notes: Vec<String>,
}

/// Why printing failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrintError {
    /// There is nothing to print.
    Empty,
    /// The writer refused the pages.
    Writer(PdfWriteError),
}

impl std::fmt::Display for PrintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrintError::Empty | PrintError::Writer(PdfWriteError::NoPages) => {
                write!(f, "there is nothing to print")
            }
            PrintError::Writer(PdfWriteError::BadPageSize) => {
                write!(f, "the page size is not valid")
            }
            PrintError::Writer(PdfWriteError::Backend(reason)) => write!(f, "{reason}"),
        }
    }
}

const BLACK: PdfRgb = PdfRgb { r: 0, g: 0, b: 0 };

fn rgb(c: Color) -> PdfRgb {
    PdfRgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

/// The PDF face for a layout face.
pub fn font_of(face: Face) -> PdfFont {
    match face {
        Face::Regular => PdfFont::Helvetica,
        Face::Bold => PdfFont::HelveticaBold,
        Face::Italic => PdfFont::HelveticaOblique,
        Face::BoldItalic => PdfFont::HelveticaBoldOblique,
        Face::Mono => PdfFont::Courier,
    }
}

fn rect_segs(x: f32, y: f32, w: f32, h: f32) -> Vec<PathSeg> {
    vec![
        PathSeg::Move(x, y),
        PathSeg::Line(x + w, y),
        PathSeg::Line(x + w, y + h),
        PathSeg::Line(x, y + h),
        PathSeg::Close,
    ]
}

fn hline(x0: f32, x1: f32, y: f32, width: f32, color: PdfRgb) -> PdfOp {
    PdfOp::Path {
        segs: vec![PathSeg::Move(x0, y), PathSeg::Line(x1, y)],
        fill: None,
        stroke: Some((color, width)),
    }
}

/// The operations of a laid-out `rg-html` block, as PDF operations (vectors, not a bitmap).
pub fn html_ops(layout: &HtmlLayout) -> Vec<PdfOp> {
    let mut out = Vec::new();
    for op in &layout.ops {
        match op {
            // Drawn by whoever placed it.
            DrawOp::Placed { .. } => {}
            DrawOp::Rect { x, y, w, h, fill } => {
                out.push(PdfOp::Path {
                    segs: rect_segs(*x, *y, *w, *h),
                    fill: Some(rgb(*fill)),
                    stroke: None,
                });
            }
            DrawOp::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                out.push(PdfOp::Path {
                    segs: vec![PathSeg::Move(*x1, *y1), PathSeg::Line(*x2, *y2)],
                    fill: None,
                    stroke: Some((rgb(*color), *width)),
                });
            }
            DrawOp::Text {
                x,
                y,
                size,
                face,
                color,
                text,
                underline,
                strike,
            } => {
                let color = rgb(*color);
                // Every face is CommitMono now (ED-5), monospace included.
                let _ = face;
                let width = commit_width(text, *size);
                out.push(PdfOp::Text {
                    x: *x,
                    y: *y,
                    size: *size,
                    font: font_of(*face),
                    color,
                    text: text.clone(),
                });
                if *underline {
                    out.push(hline(
                        *x,
                        x + width,
                        y + size * 0.12,
                        (size * 0.06).max(0.5),
                        color,
                    ));
                }
                if *strike {
                    out.push(hline(
                        *x,
                        x + width,
                        y - size * 0.3,
                        (size * 0.06).max(0.5),
                        color,
                    ));
                }
            }
        }
    }
    out
}

/// An operation `k` times as large.
pub(crate) fn scaled(op: &PdfOp, k: f32) -> PdfOp {
    map_op(op, |x, y| (x * k, y * k), k)
}

/// Move or scale an operation: `f` maps each point, `k` scales sizes and stroke widths.
pub(crate) fn map_op(op: &PdfOp, f: impl Fn(f32, f32) -> (f32, f32), k: f32) -> PdfOp {
    match op {
        PdfOp::Path { segs, fill, stroke } => PdfOp::Path {
            segs: segs
                .iter()
                .map(|seg| match *seg {
                    PathSeg::Move(x, y) => {
                        let (a, b) = f(x, y);
                        PathSeg::Move(a, b)
                    }
                    PathSeg::Line(x, y) => {
                        let (a, b) = f(x, y);
                        PathSeg::Line(a, b)
                    }
                    PathSeg::Curve(x1, y1, x2, y2, x3, y3) => {
                        let (a, b) = f(x1, y1);
                        let (c, d) = f(x2, y2);
                        let (e, g) = f(x3, y3);
                        PathSeg::Curve(a, b, c, d, e, g)
                    }
                    PathSeg::Close => PathSeg::Close,
                })
                .collect(),
            fill: *fill,
            stroke: (*stroke).map(|(c, w)| (c, w * k)),
        },
        PdfOp::Text {
            x,
            y,
            size,
            font,
            color,
            text,
        } => {
            let (a, b) = f(*x, *y);
            PdfOp::Text {
                x: a,
                y: b,
                size: size * k,
                font: *font,
                color: *color,
                text: text.clone(),
            }
        }
    }
}

/// A drawn SVG: its size, its operations and the number of elements that could not be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgDrawing {
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
    /// The operations, from the top left.
    pub ops: Vec<PdfOp>,
    /// Elements left out.
    pub unsupported: usize,
}

fn attr<'e>(e: &'e SvgElement, name: &str) -> Option<&'e str> {
    e.attrs
        .iter()
        .find(|(k, _)| k.as_str() == name)
        .map(|(_, v)| v.as_str())
}

fn numbers(v: &str) -> Vec<f32> {
    v.split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|t| t.parse::<f32>().ok())
        .filter(|n| n.is_finite())
        .collect()
}

fn num(e: &SvgElement, name: &str) -> f32 {
    attr(e, name)
        .and_then(|v| numbers(v).first().copied())
        .unwrap_or(0.0)
}

fn dim(e: &SvgElement, name: &str) -> Option<f32> {
    let v = attr(e, name)?.trim();
    if v.ends_with('%') {
        return None;
    }
    numbers(v.trim_end_matches("px"))
        .first()
        .copied()
        .filter(|n| *n > 0.0)
}

fn text_of(e: &SvgElement, out: &mut String, depth: usize) {
    if depth > 64 {
        return;
    }
    for c in &e.children {
        match c {
            SvgNode::Text(t) => out.push_str(t),
            SvgNode::Element(child) => text_of(child, out, depth + 1),
        }
    }
}

/// Split path data into command letters and numbers.
fn tokens(d: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in d.chars() {
        if c.is_ascii_alphabetic() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(c.to_string());
        } else if c.is_whitespace() || c == ',' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if ((c == '-' || c == '+') && !cur.is_empty() && !cur.ends_with(['e', 'E']))
            || (c == '.' && cur.contains('.'))
        {
            out.push(std::mem::take(&mut cur));
            cur.push(c);
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Absolute M, L, H, V, C and Z in user units. Anything else (relative commands, arcs, quadratic
/// curves) returns `None`, and the element is counted as left out.
fn parse_path(d: &str) -> Option<Vec<PathSeg>> {
    let toks = tokens(d);
    let num_at =
        |i: usize| -> Option<f32> { toks.get(i)?.parse::<f32>().ok().filter(|n| n.is_finite()) };
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut cmd: Option<char> = None;
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    while i < toks.len() {
        let t = &toks[i];
        if t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic() {
            let c = t.chars().next()?;
            i += 1;
            match c {
                'M' | 'L' | 'H' | 'V' | 'C' | 'Q' => cmd = Some(c),
                'Z' => {
                    out.push(PathSeg::Close);
                    cur = start;
                    cmd = None;
                }
                _ => return None,
            }
            continue;
        }
        match cmd? {
            'M' => {
                let (x, y) = (num_at(i)?, num_at(i + 1)?);
                i += 2;
                out.push(PathSeg::Move(x, y));
                cur = (x, y);
                start = cur;
                cmd = Some('L');
            }
            'L' => {
                let (x, y) = (num_at(i)?, num_at(i + 1)?);
                i += 2;
                out.push(PathSeg::Line(x, y));
                cur = (x, y);
            }
            'H' => {
                let x = num_at(i)?;
                i += 1;
                cur = (x, cur.1);
                out.push(PathSeg::Line(cur.0, cur.1));
            }
            'V' => {
                let y = num_at(i)?;
                i += 1;
                cur = (cur.0, y);
                out.push(PathSeg::Line(cur.0, cur.1));
            }
            'C' => {
                let v: Vec<f32> = (0..6)
                    .map(|k| num_at(i + k))
                    .collect::<Option<Vec<f32>>>()?;
                i += 6;
                out.push(PathSeg::Curve(v[0], v[1], v[2], v[3], v[4], v[5]));
                cur = (v[4], v[5]);
            }
            // PDF has cubic curves only.
            'Q' => {
                let (x1, y1) = (num_at(i)?, num_at(i + 1)?);
                let (x, y) = (num_at(i + 2)?, num_at(i + 3)?);
                i += 4;
                let toward = |from: f32, to: f32| from + (to - from) * 2.0 / 3.0;
                out.push(PathSeg::Curve(
                    toward(cur.0, x1),
                    toward(cur.1, y1),
                    toward(x, x1),
                    toward(y, y1),
                    x,
                    y,
                ));
                cur = (x, y);
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Walk {
    scale: f32,
    vb_x: f32,
    vb_y: f32,
    fg: PdfRgb,
    ops: Vec<PdfOp>,
    unsupported: usize,
}

impl Walk {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.vb_x) * self.scale, (y - self.vb_y) * self.scale)
    }

    fn map_segs(&self, segs: Vec<PathSeg>) -> Vec<PathSeg> {
        segs.into_iter()
            .map(|seg| match seg {
                PathSeg::Move(x, y) => {
                    let (a, b) = self.map(x, y);
                    PathSeg::Move(a, b)
                }
                PathSeg::Line(x, y) => {
                    let (a, b) = self.map(x, y);
                    PathSeg::Line(a, b)
                }
                PathSeg::Curve(x1, y1, x2, y2, x3, y3) => {
                    let (a, b) = self.map(x1, y1);
                    let (c, d) = self.map(x2, y2);
                    let (e, g) = self.map(x3, y3);
                    PathSeg::Curve(a, b, c, d, e, g)
                }
                PathSeg::Close => PathSeg::Close,
            })
            .collect()
    }

    /// A paint value: `none`, `currentcolor`, a color, or (counted as left out) anything else.
    fn paint(&mut self, value: Option<&str>, default_on: bool) -> Option<PdfRgb> {
        let fallback = if default_on { Some(self.fg) } else { None };
        match value.map(str::trim) {
            None => fallback,
            Some("none") => None,
            Some(v) if v.eq_ignore_ascii_case("currentcolor") => Some(self.fg),
            Some(v) => match parse_color(v) {
                Some(c) => Some(rgb(c)),
                None => {
                    self.unsupported += 1;
                    fallback
                }
            },
        }
    }

    fn emit(
        &mut self,
        e: &SvgElement,
        segs: Vec<PathSeg>,
        fill_default: bool,
        stroke_default: bool,
    ) {
        let fill = self.paint(attr(e, "fill"), fill_default);
        let stroke_color = self.paint(attr(e, "stroke"), stroke_default);
        let stroke = stroke_color.map(|c| {
            let w = dim(e, "stroke-width").unwrap_or(1.0) * self.scale;
            (c, w.max(0.25))
        });
        if fill.is_none() && stroke.is_none() {
            return;
        }
        self.ops.push(PdfOp::Path { segs, fill, stroke });
    }

    fn ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathSeg> {
        const K: f32 = 0.5523;
        let (x0, y0) = self.map(cx + rx, cy);
        let mut v = vec![PathSeg::Move(x0, y0)];
        let arcs = [
            (cx + rx, cy + ry * K, cx + rx * K, cy + ry, cx, cy + ry),
            (cx - rx * K, cy + ry, cx - rx, cy + ry * K, cx - rx, cy),
            (cx - rx, cy - ry * K, cx - rx * K, cy - ry, cx, cy - ry),
            (cx + rx * K, cy - ry, cx + rx, cy - ry * K, cx + rx, cy),
        ];
        for (a, b, c, d, e, f) in arcs {
            let (a, b) = self.map(a, b);
            let (c, d) = self.map(c, d);
            let (e, f) = self.map(e, f);
            v.push(PathSeg::Curve(a, b, c, d, e, f));
        }
        v.push(PathSeg::Close);
        v
    }

    fn walk(&mut self, e: &SvgElement, depth: usize) {
        if depth > 64 {
            self.unsupported += 1;
            return;
        }
        match e.tag {
            "svg" | "g" => {
                if attr(e, "transform").is_some() {
                    self.unsupported += 1;
                    return;
                }
                for c in &e.children {
                    if let SvgNode::Element(child) = c {
                        self.walk(child, depth + 1);
                    }
                }
            }
            // Metadata and definitions draw nothing themselves.
            "title" | "desc" | "defs" | "clipPath" | "mask" | "marker" | "pattern" | "symbol" => {}
            _ if attr(e, "transform").is_some() => self.unsupported += 1,
            "rect" => {
                let (w, h) = (num(e, "width"), num(e, "height"));
                if w > 0.0 && h > 0.0 {
                    let (x, y) = (num(e, "x"), num(e, "y"));
                    let (x0, y0) = self.map(x, y);
                    let segs = rect_segs(x0, y0, w * self.scale, h * self.scale);
                    self.emit(e, segs, true, false);
                }
            }
            "line" => {
                let (x1, y1) = self.map(num(e, "x1"), num(e, "y1"));
                let (x2, y2) = self.map(num(e, "x2"), num(e, "y2"));
                self.emit(
                    e,
                    vec![PathSeg::Move(x1, y1), PathSeg::Line(x2, y2)],
                    false,
                    true,
                );
            }
            "circle" | "ellipse" => {
                let (cx, cy) = (num(e, "cx"), num(e, "cy"));
                let (rx, ry) = if e.tag == "circle" {
                    (num(e, "r"), num(e, "r"))
                } else {
                    (num(e, "rx"), num(e, "ry"))
                };
                if rx > 0.0 && ry > 0.0 {
                    let segs = self.ellipse(cx, cy, rx, ry);
                    self.emit(e, segs, true, false);
                }
            }
            "polyline" | "polygon" => {
                let v = attr(e, "points").map(numbers).unwrap_or_default();
                if v.len() >= 4 {
                    let mut segs = Vec::new();
                    for (k, p) in v.as_chunks::<2>().0.iter().enumerate() {
                        let (x, y) = self.map(p[0], p[1]);
                        segs.push(if k == 0 {
                            PathSeg::Move(x, y)
                        } else {
                            PathSeg::Line(x, y)
                        });
                    }
                    if e.tag == "polygon" {
                        segs.push(PathSeg::Close);
                    }
                    self.emit(e, segs, true, e.tag == "polyline");
                }
            }
            "path" => match attr(e, "d").and_then(parse_path) {
                Some(segs) => {
                    let mapped = self.map_segs(segs);
                    self.emit(e, mapped, true, false);
                }
                None => self.unsupported += 1,
            },
            "text" => {
                let Some(fill) = self.paint(attr(e, "fill"), true) else {
                    return;
                };
                let size = dim(e, "font-size").unwrap_or(16.0);
                let mut text = String::new();
                text_of(e, &mut text, 0);
                if text.trim().is_empty() {
                    return;
                }
                let (x, y) = self.map(num(e, "x"), num(e, "y"));
                let size = size * self.scale;
                let width = text.chars().count() as f32 * size * GLYPH;
                let x = match attr(e, "text-anchor") {
                    Some("middle") => x - width / 2.0,
                    Some("end") => x - width,
                    _ => x,
                };
                let bold = attr(e, "font-weight")
                    .is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
                let italic = attr(e, "font-style").is_some_and(|s| s == "italic");
                let mono = attr(e, "font-family").is_some_and(|f| {
                    f.to_ascii_lowercase().contains("mono")
                        || f.to_ascii_lowercase().contains("courier")
                });
                let font = match (mono, bold, italic) {
                    (true, _, _) => PdfFont::Courier,
                    (false, true, true) => PdfFont::HelveticaBoldOblique,
                    (false, true, false) => PdfFont::HelveticaBold,
                    (false, false, true) => PdfFont::HelveticaOblique,
                    _ => PdfFont::Helvetica,
                };
                self.ops.push(PdfOp::Text {
                    x,
                    y,
                    size,
                    font,
                    color: fill,
                    text,
                });
            }
            // tspan is handled inside its text; anything else is not in the converted subset.
            "tspan" => {}
            _ => self.unsupported += 1,
        }
    }
}

/// Convert a (sanitized) SVG document into PDF operations at its natural size on paper.
pub fn svg_drawing(svg: &str, theme: &Theme) -> Result<SvgDrawing, String> {
    let s = sanitize_generated_svg(svg).map_err(|e| e.to_string())?;
    let root = &s.root;
    let vb = attr(root, "viewBox")
        .map(numbers)
        .filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0)
        .unwrap_or_else(|| {
            vec![
                0.0,
                0.0,
                dim(root, "width").unwrap_or(300.0),
                dim(root, "height").unwrap_or(150.0),
            ]
        });
    let (vb_w, vb_h) = (vb[2].max(1e-3), vb[3].max(1e-3));
    let out_w = dim(root, "width").unwrap_or(vb_w);
    let out_h = dim(root, "height").unwrap_or(vb_h);
    let scale = (out_w / vb_w).min(out_h / vb_h);
    let fg = parse_color(&theme.foreground).map(rgb).unwrap_or(BLACK);
    let mut w = Walk {
        scale,
        vb_x: vb[0],
        vb_y: vb[1],
        fg,
        ops: Vec::new(),
        unsupported: 0,
    };
    w.walk(root, 0);
    Ok(SvgDrawing {
        width: vb_w * scale,
        height: vb_h * scale,
        ops: w.ops,
        unsupported: w.unsupported,
    })
}

/// The advance of CommitMono's regular face: 560 units per 1000 (D181). Every glyph has the same
/// width, so wrapping can count characters instead of asking a proportional font for metrics.
const COMMITMONO_ADVANCE_EM: f32 = 0.56;

/// Wrap text into lines that fit `max_w`, measured with the bundled CommitMono's fixed advance, the
/// font the print writer draws with (D125, D126, D181).
pub fn wrap(text: &str, size: f32, max_w: f32) -> Vec<String> {
    let space = COMMITMONO_ADVANCE_EM * size;
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0f32;
    for word in text.split_whitespace() {
        let ww = word.chars().count() as f32 * COMMITMONO_ADVANCE_EM * size;
        if !cur.is_empty() && cur_w + space + ww > max_w {
            lines.push(std::mem::take(&mut cur));
            cur_w = 0.0;
        }
        if !cur.is_empty() {
            cur.push(' ');
            cur_w += space;
        }
        cur.push_str(word);
        cur_w += ww;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The print input of one block's output, at `width` points on paper. A query prints its text
/// alternative (REQ-BLK-13), not its table; a failed block prints its message.
pub fn input_of_block(out: &BlockOutput, width: f32, theme: &Theme) -> Option<PrintInput> {
    let from_svg = |svg: &str| -> Option<PrintInput> {
        let d = svg_drawing(svg, theme).ok()?;
        Some(PrintInput::Drawing {
            width: d.width,
            height: d.height,
            ops: d.ops,
            unsupported: d.unsupported,
        })
    };
    match out {
        BlockOutput::Chart(c) => from_svg(&c.svg),
        BlockOutput::Svg { svg, .. } => from_svg(svg),
        BlockOutput::Html(h) => Some(html_input(h, width, theme)),
        BlockOutput::Query(q) => Some(PrintInput::Paragraph {
            kind: PrintKind::Paragraph,
            text: q.result.alt.clone(),
            size: BODY_SIZE,
        }),
        BlockOutput::Error(f) => Some(PrintInput::Paragraph {
            kind: PrintKind::Paragraph,
            text: format!("{} block: {}", f.kind, f.error),
            size: BODY_SIZE,
        }),
    }
}

fn html_input(h: &SanitizedHtml, width: f32, theme: &Theme) -> PrintInput {
    let layout = layout_html(h, width, theme);
    PrintInput::Drawing {
        width: layout.width,
        height: layout.height,
        ops: html_ops(&layout),
        unsupported: 0,
    }
}

/// Lay the inputs out on pages, write the PDF and report what was simplified (REQ-CMD-6, REQ-BLK-14).
pub fn print_document(
    items: &[PrintInput],
    opts: &PrintOptions,
    writer: &dyn PdfWriter,
) -> Result<PrintResult, PrintError> {
    let usable_w = (opts.page_width - 2.0 * opts.margin).max(1.0);
    let usable_h = (opts.page_height - 2.0 * opts.margin).max(1.0);
    let setup = PrintSetup {
        page_height: opts.page_height,
        margin_top: opts.margin,
        margin_bottom: opts.margin,
    };
    let mut blocks: Vec<PrintBlock> = Vec::new();
    let mut parts: Vec<Vec<Vec<PdfOp>>> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for item in items {
        match item {
            PrintInput::Paragraph { kind, text, size } => {
                let lines = wrap(text, *size, usable_w);
                if lines.is_empty() {
                    continue;
                }
                let heights = vec![size * LINE_GAP; lines.len()];
                let ops: Vec<Vec<PdfOp>> = lines
                    .into_iter()
                    .map(|t| {
                        vec![PdfOp::Text {
                            x: 0.0,
                            y: *size,
                            size: *size,
                            font: PdfFont::Helvetica,
                            color: BLACK,
                            text: t,
                        }]
                    })
                    .collect();
                blocks.push(PrintBlock::new(*kind, heights));
                parts.push(ops);
            }
            PrintInput::Rows {
                kind,
                rows,
                truncated,
            } => {
                blocks.push(PrintBlock::new(*kind, rows.iter().map(|r| r.0).collect()));
                parts.push(rows.iter().map(|r| r.1.clone()).collect());
                if *truncated {
                    notes.push("a block was too long to print and was cut short".to_string());
                }
            }
            PrintInput::Drawing {
                width,
                height,
                ops,
                unsupported,
            } => {
                let s = plan_print(
                    f64::from(*width),
                    f64::from(*height),
                    f64::from(usable_w),
                    f64::from(usable_h),
                    f64::from(usable_h),
                )
                .scale as f32;
                let scaled: Vec<PdfOp> = ops
                    .iter()
                    .map(|op| map_op(op, |x, y| (x * s, y * s), s))
                    .collect();
                blocks.push(PrintBlock::new(PrintKind::Diagram, vec![height * s]));
                parts.push(vec![scaled]);
                if *unsupported > 0 {
                    notes.push(format!("{unsupported} element(s) of a drawing could not be printed and were left out"));
                }
                if s < 1.0 {
                    notes.push("a drawing wider than the page was scaled down to fit".to_string());
                }
            }
        }
    }
    if blocks.is_empty() {
        return Err(PrintError::Empty);
    }
    let layout = paginate(&blocks, &setup);
    let mut pages = Vec::with_capacity(layout.len());
    for page in &layout {
        let mut ops = Vec::new();
        let mut y = opts.margin;
        for placed in &page.items {
            let block = &blocks[placed.block];
            for li in placed.lines.clone() {
                let lh = block.line_heights[li];
                let dx = opts.margin;
                let dy = y;
                for op in &parts[placed.block][li] {
                    ops.push(map_op(op, |x, yy| (x + dx, yy + dy), 1.0));
                }
                y += lh;
            }
        }
        pages.push(PdfPage {
            width: opts.page_width,
            height: opts.page_height,
            ops,
        });
    }
    if layout.iter().any(|p| p.overflow) {
        notes.push("a drawing taller than a page runs past the bottom margin".to_string());
    }
    let bytes = writer
        .write(&pages, &opts.title)
        .map_err(PrintError::Writer)?;
    Ok(PrintResult {
        pages,
        bytes,
        notes,
    })
}

/// Where a finished PDF goes.
pub trait PrintSink {
    /// Deliver the bytes. Returns the path or the reason it failed, in plain words.
    fn deliver(&self, bytes: &[u8], title: &str) -> Result<PathBuf, String>;
}

/// Write the PDF into a folder, named after the title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSink {
    /// The folder.
    pub dir: PathBuf,
}

impl PrintSink for FileSink {
    fn deliver(&self, bytes: &[u8], title: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let stem: String = title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let stem = if stem.is_empty() {
            "note".to_string()
        } else {
            stem
        };
        // The folder is the user's own; a PDF already there may be anything (D6).
        crate::durable::write_beside(&self.dir, &stem, "pdf", bytes).map_err(|e| e.to_string())
    }
}

/// The system print dialog (XDG portal). Not in this build: it says so instead of printing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortalSink;

impl PrintSink for PortalSink {
    /// Without the `print-portal` feature this says so. With it, the system print dialog opens; the
    /// call waits for it, so the caller runs this off the interface thread.
    fn deliver(&self, bytes: &[u8], title: &str) -> Result<PathBuf, String> {
        #[cfg(all(feature = "print-portal", target_os = "linux"))]
        {
            portal::deliver(bytes, title)
        }
        #[cfg(not(all(feature = "print-portal", target_os = "linux")))]
        {
            let _ = (bytes, title);
            Err("the system print dialog is not in this build; save the PDF and print it from a viewer".to_string())
        }
    }
}

/// The XDG print portal (D86): the dialog takes the PDF as a file descriptor. Linux only.
#[cfg(all(feature = "print-portal", target_os = "linux"))]
mod portal {
    use std::path::PathBuf;

    use ashpd::desktop::print::{PageSetup, PrintProxy, Settings};

    /// Write the PDF into the application cache folder, prepare the dialog, and print the file
    /// through it. Nothing is written outside `<Data>`.
    pub fn deliver(bytes: &[u8], title: &str) -> Result<PathBuf, String> {
        let dir = crate::applog::cache_dir()
            .ok_or_else(|| "there is no application data folder for the print file".to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("regolith-print-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        futures_lite::future::block_on(async {
            let proxy = PrintProxy::new().await.map_err(|e| e.to_string())?;
            let prepared = proxy
                .prepare_print(
                    None,
                    title,
                    Settings::default(),
                    PageSetup::default(),
                    None,
                    true,
                )
                .await
                .map_err(|e| e.to_string())?
                .response()
                .map_err(|e| e.to_string())?;
            proxy
                .print(None, title, &file, Some(prepared.token), true)
                .await
                .map_err(|e| e.to_string())?
                .response()
                .map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        })?;
        Ok(path)
    }
}
