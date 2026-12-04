//! Text annotations, drawn from the bundled outline font (REQ-IMG-4, D89).
//!
//! An annotation's text is a single line: its `at` is the left end of the baseline, its `size` the em
//! size in raster pixels. The faces come from the same CommitMono file the interface uses (D181),
//! compiled in rather than looked up on the system, so an annotation looks the same on every machine
//! and a golden image cannot change with the installed fonts. `ttf-parser` reads the glyph outlines
//! and `tiny-skia` (already present through `resvg`) fills them, which gives the text the same
//! anti-aliasing as an SVG.
//!
//! Annotations are labels, not documents: control characters are skipped, a character the face has
//! no glyph for advances by the font's nominal width instead of being drawn, and there is no
//! wrapping or BiDi reordering.

use resvg::tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Shader, Transform};
use ttf_parser::{Face, OutlineBuilder};

use crate::contract::Raster;
use crate::edit::{Pixel, put};

/// The interface face, compiled in. CommitMono Regular is the app's own font (D181); the SIL Open
/// Font Licence 1.1 text ships beside it in `assets/fonts/`.
const FONT: &[u8] = include_bytes!("../assets/fonts/CommitMono-Regular.otf");

/// Advance of a character with no glyph, in em units: CommitMono's own advance, so a missing glyph
/// leaves the gap its neighbours expect instead of closing it.
const MISSING_ADVANCE_EM: f32 = 0.56;

/// Builds the one path of a line's glyphs, in raster pixels.
struct Outlines {
    builder: PathBuilder,
    scale: f32,
    pen_x: f32,
    baseline: f32,
}

impl OutlineBuilder for Outlines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder
            .move_to(self.pen_x + x * self.scale, self.baseline - y * self.scale);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.builder
            .line_to(self.pen_x + x * self.scale, self.baseline - y * self.scale);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.builder.quad_to(
            self.pen_x + x1 * self.scale,
            self.baseline - y1 * self.scale,
            self.pen_x + x * self.scale,
            self.baseline - y * self.scale,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.builder.cubic_to(
            self.pen_x + x1 * self.scale,
            self.baseline - y1 * self.scale,
            self.pen_x + x2 * self.scale,
            self.baseline - y2 * self.scale,
            self.pen_x + x * self.scale,
            self.baseline - y * self.scale,
        );
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/// The glyph path for `text` with its baseline starting at `at`. `None` when the face cannot be read
/// or the line has no outline at all (empty, or only spaces).
fn path_of(text: &str, at: (f32, f32), size: f32) -> Option<Path> {
    let face = Face::parse(FONT, 0).ok()?;
    let em = size.max(1.0);
    let mut out = Outlines {
        builder: PathBuilder::new(),
        scale: em / f32::from(face.units_per_em().max(1)),
        pen_x: at.0,
        baseline: at.1,
    };
    for ch in text.chars() {
        if ch.is_control() {
            out.pen_x += em * MISSING_ADVANCE_EM;
            continue;
        }
        let Some(glyph) = face.glyph_index(ch) else {
            out.pen_x += em * MISSING_ADVANCE_EM;
            continue;
        };
        face.outline_glyph(glyph, &mut out);
        if let Some(advance) = face.glyph_hor_advance(glyph) {
            out.pen_x += f32::from(advance) * out.scale;
        }
    }
    out.builder.finish()
}

/// The tight box of the drawn ink in raster pixels: `(left, top, width, height)`.
///
/// This is what the image editor hit-tests to select and move an annotation; a line with no ink has
/// no box. The box is the outline bounds, so it includes the parts of a glyph that overflow its
/// advance (italic descenders, for example).
pub fn text_box(text: &str, at: (f32, f32), size: f32) -> Option<(f32, f32, f32, f32)> {
    let path = path_of(text, at, size)?;
    let bounds = path.bounds();
    let width = bounds.right() - bounds.left();
    let height = bounds.bottom() - bounds.top();
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some((bounds.left(), bounds.top(), width, height))
}

/// Draw a line of text onto `raster`, clipped to it. The colour's own alpha is applied to the
/// anti-aliased coverage, so a translucent label blends like every other annotation.
pub(crate) fn draw_text(raster: &mut Raster, text: &str, at: (f32, f32), size: f32, color: Pixel) {
    let Some(path) = path_of(text, at, size) else {
        return;
    };
    let bounds = path.bounds();
    let x0 = bounds.left().floor().max(0.0) as i64;
    let y0 = bounds.top().floor().max(0.0) as i64;
    let x1 = (bounds.right().ceil() as i64).min(i64::from(raster.width));
    let y1 = (bounds.bottom().ceil() as i64).min(i64::from(raster.height));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let Some(mut mask) = Pixmap::new(w, h) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(Color::from_rgba8(255, 255, 255, 255)),
        ..Paint::default()
    };
    let offset = Transform::from_translate(-x0 as f32, -y0 as f32);
    mask.as_mut()
        .fill_path(&path, &paint, FillRule::Winding, offset, None);
    for row in 0..h {
        for col in 0..w {
            let coverage = mask.pixels()[(row * w + col) as usize].alpha();
            if coverage == 0 {
                continue;
            }
            let alpha = (u16::from(color[3]) * u16::from(coverage) / 255) as u8;
            put(
                raster,
                x0 + i64::from(col),
                y0 + i64::from(row),
                [color[0], color[1], color[2], alpha],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32) -> Raster {
        Raster::from_fn(w, h, |_, _| [0, 0, 0, 255])
    }

    fn ink(raster: &Raster) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for y in 0..raster.height {
            for x in 0..raster.width {
                if raster.pixel(x, y) != [0, 0, 0, 255] {
                    out.push((x, y));
                }
            }
        }
        out
    }

    #[test]
    fn the_bundled_face_parses() {
        let face = Face::parse(FONT, 0).expect("the bundled CommitMono face is valid");
        assert!(face.units_per_em() > 0);
        assert!(face.glyph_index('A').is_some(), "the face has Latin glyphs");
    }

    #[test]
    fn a_line_draws_ink_inside_its_box_and_nowhere_else() {
        let mut r = solid(120, 60);
        draw_text(&mut r, "Text", (4.0, 30.0), 24.0, [255, 255, 255, 255]);
        let ink = ink(&r);
        assert!(!ink.is_empty(), "the line is drawn");
        let (x, y, w, h) = text_box("Text", (4.0, 30.0), 24.0).expect("a box");
        for (px, py) in ink {
            assert!(
                (px as f32) + 0.5 >= x - 1.0
                    && (px as f32) + 0.5 <= x + w + 1.0
                    && (py as f32) + 0.5 >= y - 1.0
                    && (py as f32) + 0.5 <= y + h + 1.0,
                "ink at ({px}, {py}) is outside the reported box"
            );
        }
    }

    #[test]
    fn a_longer_line_is_wider_and_a_bigger_size_is_taller() {
        let small = text_box("text", (0.0, 40.0), 16.0).expect("a box");
        let long = text_box("text annotation", (0.0, 40.0), 16.0).expect("a box");
        let big = text_box("text", (0.0, 40.0), 32.0).expect("a box");
        assert!(long.2 > small.2, "more characters take more width");
        assert!(big.3 > small.3, "a larger em size is taller");
    }

    #[test]
    fn empty_and_blank_lines_have_no_ink_and_no_box() {
        for text in ["", " ", "\n\t"] {
            assert!(text_box(text, (10.0, 10.0), 20.0).is_none(), "{text:?}");
            let mut r = solid(20, 20);
            draw_text(&mut r, text, (10.0, 10.0), 20.0, [255, 255, 255, 255]);
            assert!(ink(&r).is_empty(), "{text:?} drew nothing");
        }
    }

    #[test]
    fn text_outside_the_raster_is_clipped_without_panicking() {
        let mut r = solid(10, 10);
        draw_text(&mut r, "clipped", (-100.0, -100.0), 40.0, [255, 0, 0, 255]);
        draw_text(&mut r, "clipped", (200.0, 200.0), 40.0, [255, 0, 0, 255]);
        assert!(ink(&r).is_empty());
    }

    #[test]
    fn a_translucent_label_blends_with_what_is_under_it() {
        let mut r = Raster::from_fn(80, 40, |_, _| [200, 200, 200, 255]);
        let before = r.clone();
        draw_text(&mut r, "ink", (2.0, 28.0), 24.0, [0, 0, 0, 128]);
        let mut any_blend = false;
        for y in 0..r.height {
            for x in 0..r.width {
                if r.pixel(x, y) == before.pixel(x, y) {
                    continue;
                }
                let p = r.pixel(x, y);
                assert!(p[0] < 200, "the black label darkened the background");
                any_blend = true;
            }
        }
        assert!(any_blend);
    }
}
