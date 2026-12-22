//! The math backend (REQ-DGM-4, D360): RaTeX, a pure-Rust TeX parser and layout with KaTeX's metrics and fonts.
//! Compiled with the `math` feature.
//!
//! RaTeX gives a list of glyphs, rules and paths; this module writes them as one SVG of filled paths. The letters
//! become outlines from the bundled KaTeX fonts, so the picture needs no font where it is drawn, and no font of the
//! computer is looked up. A letter the KaTeX fonts do not have is an error, not a hole in the formula.
//!
//! A formula comes from a note, and a note may come from anybody. The source is capped here; RaTeX itself limits
//! nesting and macro expansion, and the size of a finished layout is checked before anything is drawn.

use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};

use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_types::color::Color;
use ratex_types::display_item::{DisplayItem, DisplayList};
use ratex_types::math_style::MathStyle;
use ratex_types::path_command::PathCommand;

use crate::contract::{ErrorKind, RenderError, Rendered, Renderer, Theme};

/// The backend's name and the version of the library, part of the cache key.
const BACKEND_NAME: &str = "ratex 0.1.16";

/// The size of one em in a [`Rendered`] formula, in layout units. The caller scales by its own text size.
pub const MATH_EM: f32 = 16.0;

/// The longest TeX source, in bytes, that is laid out. A page of aligned equations is a few thousand.
const MAX_TEX_BYTES: usize = 20_000;

/// SVG units in one em: fine enough for two decimals to place a curve exactly.
const UNITS: f64 = 100.0;

/// Room around a formula, in em: slanted letters and accents reach a little outside their box.
const PAD: f64 = 0.08;

/// The room around a [`Rendered`] formula, in em, for a caller that needs the place of a letter in it.
pub const MATH_PAD_EM: f32 = PAD as f32;

/// Typesets TeX math with RaTeX.
#[derive(Clone, Copy, Debug, Default)]
pub struct MathBackend;

fn failure(kind: ErrorKind, message: impl Into<String>) -> RenderError {
    RenderError {
        kind,
        message: message.into(),
        line: None,
        column: None,
    }
}

/// The 1-based line and column of byte `at` in `source`.
fn position(source: &str, at: usize) -> (u32, u32) {
    let mut end = at.min(source.len());
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    let before = &source[..end];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line as u32, column as u32)
}

fn typeset(tex: &str, display: bool, theme: &Theme) -> Result<Rendered, RenderError> {
    if tex.trim().is_empty() {
        return Err(failure(ErrorKind::Syntax, "the formula is empty"));
    }
    if tex.len() > MAX_TEX_BYTES {
        return Err(failure(
            ErrorKind::Unsupported,
            format!(
                "the formula is too long to draw: {} bytes (the limit is {MAX_TEX_BYTES})",
                tex.len()
            ),
        ));
    }
    let nodes = ratex_parser::parse(tex).map_err(|e| {
        let at = e.loc.as_ref().map(|loc| position(tex, loc.start));
        RenderError {
            kind: ErrorKind::Syntax,
            message: e.message,
            line: at.map(|p| p.0),
            column: at.map(|p| p.1),
        }
    })?;
    let options = LayoutOptions {
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        color: Color::from_hex(&theme.foreground).unwrap_or(Color::BLACK),
        ..LayoutOptions::default()
    };
    let boxed = layout(&nodes, &options);
    validate_layout(&boxed).map_err(|e| failure(ErrorKind::Unsupported, e.to_string()))?;
    let list = to_display_list(&boxed);
    let em = f64::from(MATH_EM);
    let (width, height) = (list.width + 2.0 * PAD, list.total_height() + 2.0 * PAD);
    if !width.is_finite() || !height.is_finite() || list.width <= 0.0 || list.total_height() <= 0.0
    {
        return Err(failure(ErrorKind::Unsupported, "the formula draws nothing"));
    }
    Ok(Rendered {
        svg: to_svg(&list, width, height)?,
        width: (width * em) as f32,
        height: (height * em) as f32,
        baseline: (!display).then_some(((list.height + PAD) * em) as f32),
    })
}

/// The list as an SVG document of `width` by `height` em.
fn to_svg(list: &DisplayList, width: f64, height: f64) -> Result<String, RenderError> {
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.2}\" height=\"{:.2}\" viewBox=\"0 0 {:.2} {:.2}\">",
        width * f64::from(MATH_EM),
        height * f64::from(MATH_EM),
        width * UNITS,
        height * UNITS
    );
    let at = |v: f64| (v + PAD) * UNITS;
    for item in &list.items {
        match item {
            DisplayItem::GlyphPath {
                x,
                y,
                scale,
                font,
                char_code,
                color,
            } => {
                let d = glyph(font, *char_code, at(*x), at(*y), scale * UNITS)?;
                if !d.is_empty() {
                    path(&mut out, &d, color);
                }
            }
            DisplayItem::Line {
                x,
                y,
                width,
                thickness,
                color,
                dashed,
            } => {
                let (left, right, line) = (at(*x), at(x + width), thickness * UNITS);
                let _ = write!(
                    out,
                    "<path d=\"M{left:.2} {y:.2}H{right:.2}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{line:.2}\"",
                    hex(color),
                    color.a,
                    y = at(*y),
                );
                if *dashed {
                    let _ = write!(out, " stroke-dasharray=\"{0:.2} {0:.2}\"", 4.0 * line);
                }
                out.push_str("/>");
            }
            DisplayItem::Rect {
                x,
                y,
                width,
                height,
                color,
            } => {
                let (left, top) = (at(*x), at(*y));
                let (right, bottom) = (at(x + width), at(y + height));
                let d = format!("M{left:.2} {top:.2}H{right:.2}V{bottom:.2}H{left:.2}Z");
                path(&mut out, &d, color);
            }
            DisplayItem::Path {
                x,
                y,
                commands,
                fill,
                color,
            } => {
                let d = commands_d(commands, at(*x), at(*y));
                if *fill {
                    path(&mut out, &d, color);
                } else {
                    let _ = write!(
                        out,
                        "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.2}\"/>",
                        hex(color),
                        color.a,
                        0.04 * UNITS
                    );
                }
            }
        }
    }
    out.push_str("</svg>");
    Ok(out)
}

fn hex(color: &Color) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(color.r),
        byte(color.g),
        byte(color.b)
    )
}

fn path(out: &mut String, d: &str, color: &Color) {
    let _ = write!(
        out,
        "<path d=\"{d}\" fill=\"{}\" fill-opacity=\"{:.3}\"/>",
        hex(color),
        color.a
    );
}

fn commands_d(commands: &[PathCommand], x0: f64, y0: f64) -> String {
    let (px, py) = (|v: f64| x0 + v * UNITS, |v: f64| y0 + v * UNITS);
    let mut d = String::new();
    for command in commands {
        let _ = match command {
            PathCommand::MoveTo { x, y } => write!(d, "M{:.2} {:.2}", px(*x), py(*y)),
            PathCommand::LineTo { x, y } => write!(d, "L{:.2} {:.2}", px(*x), py(*y)),
            PathCommand::QuadTo { x1, y1, x, y } => write!(
                d,
                "Q{:.2} {:.2} {:.2} {:.2}",
                px(*x1),
                py(*y1),
                px(*x),
                py(*y)
            ),
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => write!(
                d,
                "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                px(*x1),
                py(*y1),
                px(*x2),
                py(*y2),
                px(*x),
                py(*y)
            ),
            PathCommand::Close => write!(d, "Z"),
        };
    }
    d
}

/// Writes a glyph's outline as path data: font units to SVG units, with y pointing down.
struct Outline {
    d: String,
    x: f64,
    y: f64,
    scale: f64,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> (f64, f64) {
        (
            self.x + f64::from(x) * self.scale,
            self.y - f64::from(y) * self.scale,
        )
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "M{x:.2} {y:.2}");
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        let _ = write!(self.d, "L{x:.2} {y:.2}");
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        let _ = write!(self.d, "Q{x1:.2} {y1:.2} {x:.2} {y:.2}");
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        let _ = write!(self.d, "C{x1:.2} {y1:.2} {x2:.2} {y2:.2} {x:.2} {y:.2}");
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

/// The outline of one letter with its origin at `x`, `y`; empty for a space.
fn glyph(font: &str, code: u32, x: f64, y: f64, em: f64) -> Result<String, RenderError> {
    let missing = |ch: char| {
        failure(
            ErrorKind::Unsupported,
            format!("the math fonts have no '{ch}'"),
        )
    };
    let shown = char::from_u32(code).unwrap_or('\u{fffd}');
    let id = ratex_font::FontId::parse(font).ok_or_else(|| missing(shown))?;
    let ch = ratex_font::katex_ttf_glyph_char(id, code);
    if ch.is_whitespace() {
        return Ok(String::new());
    }
    let bytes = ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{font}.ttf"));
    let bytes = bytes.ok_or_else(|| missing(shown))?;
    let face = ttf_parser::Face::parse(&bytes, 0)
        .map_err(|e| failure(ErrorKind::Internal, format!("a math font is broken: {e}")))?;
    let glyph = face.glyph_index(ch).ok_or_else(|| missing(shown))?;
    let mut outline = Outline {
        d: String::new(),
        x,
        y,
        scale: em / f64::from(face.units_per_em()),
    };
    // A glyph without an outline (a zero-width mark) draws nothing.
    let _ = face.outline_glyph(glyph, &mut outline);
    Ok(outline.d)
}

impl Renderer for MathBackend {
    fn name(&self) -> String {
        BACKEND_NAME.to_string()
    }

    fn render_mermaid(&self, _source: &str, _theme: &Theme) -> Result<Rendered, RenderError> {
        Err(failure(
            ErrorKind::Unsupported,
            "this backend draws math only",
        ))
    }

    fn render_math(
        &self,
        tex: &str,
        display: bool,
        theme: &Theme,
    ) -> Result<Rendered, RenderError> {
        catch_unwind(AssertUnwindSafe(|| typeset(tex, display, theme)))
            .unwrap_or_else(|_| Err(failure(ErrorKind::Internal, "the math layout stopped")))
    }
}
