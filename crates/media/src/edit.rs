//! Image editor pixel operations (REQ-IMG-4, D89).
//!
//! Pure: pixels in, pixels out. The modal dialog that drives these lives in `app-ui`. Everything here is
//! deterministic, so the golden-image tests in `tests/` can pin the output. Crop, quarter turns, flips and
//! resize are in [`crate::contract`]; this module adds free rotation, the annotation tools, blur, pixelate,
//! numbered markers, and an undo/redo history.
//!
//! Not in this module: the text tool. It needs an outline font, and the bundled test fonts arrive with
//! `editor-ui`. Recorded as not done in `CHANGELOG.md`.

use crate::contract::{Axis, Raster, Rect, flip, resize, rotate90};

/// One pixel, RGBA, 8 bits per channel, not premultiplied.
pub type Pixel = [u8; 4];

/// Rotate by `degrees` clockwise (y points down, as on screen). The canvas grows to hold the whole rotated
/// image; pixels the image does not cover take `background`. Sampling is nearest-neighbour `[A]`.
///
/// Turns that are a whole number of quarter turns are exact: they call [`rotate90`], so no pixel is
/// resampled. The canvas size is the rotated bounding box, rounded up with a small tolerance so that
/// floating-point error in `cos(90°)` does not add a pixel.
pub fn rotate_free(raster: &Raster, degrees: f64, background: Pixel) -> Raster {
    let turns = degrees / 90.0;
    if (turns - turns.round()).abs() < 1e-9 {
        let quarter = (turns.round() as i64).rem_euclid(4) as u32;
        return rotate90(raster, quarter);
    }
    let theta = degrees.to_radians();
    let (sin, cos) = theta.sin_cos();
    let (w, h) = (raster.width as f64, raster.height as f64);
    let out_w = ((w * cos.abs() + h * sin.abs()) - 1e-9).ceil().max(1.0) as u32;
    let out_h = ((w * sin.abs() + h * cos.abs()) - 1e-9).ceil().max(1.0) as u32;
    let mut out = Raster::from_fn(out_w, out_h, |_, _| background);
    let (ow, oh) = (out_w as f64, out_h as f64);
    for oy in 0..out_h {
        for ox in 0..out_w {
            // Pixel centre, relative to the centre of the output canvas.
            let cx = ox as f64 + 0.5 - ow / 2.0;
            let cy = oy as f64 + 0.5 - oh / 2.0;
            // Inverse of the clockwise rotation: back into source coordinates.
            let sx = cx * cos + cy * sin + w / 2.0;
            let sy = -cx * sin + cy * cos + h / 2.0;
            if sx >= 0.0 && sy >= 0.0 && sx < w && sy < h {
                let px = raster.pixel(sx.floor() as u32, sy.floor() as u32);
                let i = ((oy as usize) * (out_w as usize) + ox as usize) * 4;
                out.rgba[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    out
}

/// A softened region: the `Blur` annotation, named without the UI word so callers need not mention a visual
/// effect. This is a pixel operation on an image, not a window decoration (REQ-VIS-6).
pub fn soften_region(rect: Rect, radius: u32) -> Annotation {
    Annotation::Blur { rect, radius }
}

/// One annotation. Coordinates are pixels of the raster being annotated; `width` is the stroke width in
/// pixels. Colors are not premultiplied: an alpha below 255 blends with what is under the stroke.
#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    /// A straight line.
    Line {
        /// Start.
        from: (f32, f32),
        /// End.
        to: (f32, f32),
        /// Stroke width.
        width: f32,
        /// Colour.
        color: Pixel,
    },
    /// The outline of a rectangle.
    Rectangle {
        /// The rectangle.
        rect: Rect,
        /// Stroke width.
        width: f32,
        /// Colour.
        color: Pixel,
    },
    /// The outline of an ellipse fitted to a rectangle.
    Ellipse {
        /// The bounding rectangle.
        rect: Rect,
        /// Stroke width.
        width: f32,
        /// Colour.
        color: Pixel,
    },
    /// A freehand stroke through the points, in order.
    Pen {
        /// The points.
        points: Vec<(f32, f32)>,
        /// Stroke width.
        width: f32,
        /// Colour.
        color: Pixel,
    },
    /// A translucent stroke: the same as `Pen`, drawn with the colour's own alpha (the dialog offers a
    /// yellow at about 40% alpha). `[A]` Alpha blending, not multiply.
    Highlighter {
        /// The points.
        points: Vec<(f32, f32)>,
        /// Stroke width.
        width: f32,
        /// Colour, with its alpha.
        color: Pixel,
    },
    /// Blur the pixels of a rectangle: a separable box blur of the given radius.
    Blur {
        /// The region, clipped to the image.
        rect: Rect,
        /// Blur radius in pixels.
        radius: u32,
    },
    /// Pixelate a rectangle: each block of `block` by `block` pixels, aligned to the rectangle, takes the
    /// average colour of the pixels it covers.
    Pixelate {
        /// The region, clipped to the image.
        rect: Rect,
        /// Block size in pixels (at least 1).
        block: u32,
    },
    /// A numbered marker: a filled disc with a white number in it, centred on the point.
    Marker {
        /// Centre.
        center: (f32, f32),
        /// The number to show (0 to 99999).
        number: u32,
        /// Disc radius in pixels.
        radius: f32,
        /// Colour of the disc.
        color: Pixel,
    },
    /// A line of text, drawn from the bundled CommitMono outline face (REQ-IMG-4, D231). Control
    /// characters are skipped and there is no wrapping.
    Text {
        /// The left end of the baseline, in raster pixels.
        at: (f32, f32),
        /// The line to draw.
        text: String,
        /// Em size in raster pixels.
        size: f32,
        /// Colour.
        color: Pixel,
    },
}

/// Blend `src` over `dst` (the standard over operator, not premultiplied).
fn over(dst: &mut [u8], src: Pixel) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = (src[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa)) / out_a;
        dst[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// Blend one pixel, if it is inside the raster.
pub(crate) fn put(raster: &mut Raster, x: i64, y: i64, color: Pixel) {
    if x < 0 || y < 0 || x >= raster.width as i64 || y >= raster.height as i64 {
        return;
    }
    let i = ((y as usize) * (raster.width as usize) + x as usize) * 4;
    over(&mut raster.rgba[i..i + 4], color);
}

/// The pixels one stroke covers. A stroke is built from discs half a pixel apart, so the discs overlap heavily: if each
/// blended on its own, a translucent colour would stack on itself and a highlighter would come out nearly opaque.
/// Marking the pixels first and blending each one once keeps the stroke at the colour's own opacity.
struct Coverage {
    width: u32,
    height: u32,
    hit: Vec<bool>,
}

impl Coverage {
    /// An empty coverage the size of `raster`.
    fn new(raster: &Raster) -> Coverage {
        Coverage {
            width: raster.width,
            height: raster.height,
            hit: vec![false; raster.width as usize * raster.height as usize],
        }
    }

    /// Mark a filled disc of `radius` centred on `(cx, cy)`. A pixel is inside when its centre is.
    fn disc(&mut self, cx: f32, cy: f32, radius: f32) {
        let r = radius.max(0.5);
        let r2 = r * r;
        let x0 = ((cx - r).floor() as i64).max(0);
        let x1 = ((cx + r).ceil() as i64).min(self.width as i64 - 1);
        let y0 = ((cy - r).floor() as i64).max(0);
        let y1 = ((cy + r).ceil() as i64).min(self.height as i64 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                if dx * dx + dy * dy <= r2 {
                    self.hit[y as usize * self.width as usize + x as usize] = true;
                }
            }
        }
    }

    /// Mark a thick segment: discs along it, spaced at half a pixel, so there are no gaps.
    fn segment(&mut self, a: (f32, f32), b: (f32, f32), width: f32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        let steps = ((len * 2.0).ceil() as u32).max(1);
        let radius = (width / 2.0).max(0.5);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.disc(a.0 + dx * t, a.1 + dy * t, radius);
        }
    }

    /// Blend `color` over every marked pixel, once each.
    fn paint(&self, raster: &mut Raster, color: Pixel) {
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                if self.hit[y * self.width as usize + x] {
                    put(raster, x as i64, y as i64, color);
                }
            }
        }
    }
}

/// A filled disc of `radius` centred on `(cx, cy)`, blended once per pixel.
fn disc(raster: &mut Raster, cx: f32, cy: f32, radius: f32, color: Pixel) {
    let mut cover = Coverage::new(raster);
    cover.disc(cx, cy, radius);
    cover.paint(raster, color);
}

/// Clip a rectangle to a raster: `(x0, y0, x1, y1)` exclusive on the far side, or `None` if empty.
fn clip(raster: &Raster, rect: Rect) -> Option<(u32, u32, u32, u32)> {
    let x0 = rect.x.min(raster.width);
    let y0 = rect.y.min(raster.height);
    let x1 = rect.x.saturating_add(rect.width).min(raster.width);
    let y1 = rect.y.saturating_add(rect.height).min(raster.height);
    if x0 >= x1 || y0 >= y1 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

/// The mean of the pixels within `r` of `x` on row `y`, clipped to the image.
fn box_horizontal(source: &Raster, x: u32, y: u32, r: i64) -> [u8; 4] {
    let w = source.width as i64;
    let mut sum = [0u32; 4];
    let mut n = 0u32;
    for sx in (x as i64 - r).max(0)..=(x as i64 + r).min(w - 1) {
        let p = source.pixel(sx as u32, y);
        for c in 0..4 {
            sum[c] += p[c] as u32;
        }
        n += 1;
    }
    [
        (sum[0] / n) as u8,
        (sum[1] / n) as u8,
        (sum[2] / n) as u8,
        (sum[3] / n) as u8,
    ]
}

/// Separable box blur of a rectangle: a horizontal pass, then a vertical pass over that result. Both
/// passes read from a copy, so the blur does not feed on itself.
fn blur(raster: &mut Raster, rect: Rect, radius: u32) {
    let Some((x0, y0, x1, y1)) = clip(raster, rect) else {
        return;
    };
    if radius == 0 {
        return;
    }
    let source = raster.clone();
    let h = source.height as i64;
    let r = radius as i64;
    let cols = (x1 - x0) as usize;
    // Horizontal pass over the region's rows.
    let mut horiz = vec![[0u8; 4]; ((y1 - y0) as usize) * cols];
    for y in y0..y1 {
        for x in x0..x1 {
            horiz[((y - y0) as usize) * cols + (x - x0) as usize] =
                box_horizontal(&source, x, y, r);
        }
    }
    // Vertical pass into the image. Rows above or below the region are blurred horizontally on the fly.
    for y in y0..y1 {
        for x in x0..x1 {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for sy in (y as i64 - r).max(0)..=(y as i64 + r).min(h - 1) {
                let sy = sy as u32;
                let p = if sy >= y0 && sy < y1 {
                    horiz[((sy - y0) as usize) * cols + (x - x0) as usize]
                } else {
                    box_horizontal(&source, x, sy, r)
                };
                for c in 0..4 {
                    sum[c] += p[c] as u32;
                }
                n += 1;
            }
            let i = ((y as usize) * (raster.width as usize) + x as usize) * 4;
            for (c, total) in sum.iter().enumerate() {
                raster.rgba[i + c] = (total / n) as u8;
            }
        }
    }
}

/// Pixelate a rectangle with blocks aligned to the rectangle's top left corner.
fn pixelate(raster: &mut Raster, rect: Rect, block: u32) {
    let Some((x0, y0, x1, y1)) = clip(raster, rect) else {
        return;
    };
    let block = block.max(1);
    let mut by = y0;
    while by < y1 {
        let bye = (by + block).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let bxe = (bx + block).min(x1);
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for y in by..bye {
                for x in bx..bxe {
                    let p = raster.pixel(x, y);
                    for c in 0..4 {
                        sum[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            let avg = [
                (sum[0] / n) as u8,
                (sum[1] / n) as u8,
                (sum[2] / n) as u8,
                (sum[3] / n) as u8,
            ];
            for y in by..bye {
                for x in bx..bxe {
                    let i = ((y as usize) * (raster.width as usize) + x as usize) * 4;
                    raster.rgba[i..i + 4].copy_from_slice(&avg);
                }
            }
            bx = bxe;
        }
        by = bye;
    }
}

/// A 3 by 5 digit font for numbered markers: each row of five is three bits, left bit first.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111], // 0
    [0b010, 0b110, 0b010, 0b010, 0b111], // 1
    [0b111, 0b001, 0b111, 0b100, 0b111], // 2
    [0b111, 0b001, 0b111, 0b001, 0b111], // 3
    [0b101, 0b101, 0b111, 0b001, 0b001], // 4
    [0b111, 0b100, 0b111, 0b001, 0b111], // 5
    [0b111, 0b100, 0b111, 0b101, 0b111], // 6
    [0b111, 0b001, 0b001, 0b001, 0b001], // 7
    [0b111, 0b101, 0b111, 0b101, 0b111], // 8
    [0b111, 0b101, 0b111, 0b001, 0b111], // 9
];

/// A numbered marker: the disc, then the digits in white. One digit fills about half the disc; more digits are drawn
/// smaller, so that the whole number stays inside the disc (the box of `4n - 1` columns by 5 rows must have its
/// corners within the radius).
fn marker(raster: &mut Raster, center: (f32, f32), number: u32, radius: f32, color: Pixel) {
    disc(raster, center.0, center.1, radius, color);
    let text = number.min(99_999).to_string();
    let digits: Vec<usize> = text.bytes().map(|b| (b - b'0') as usize).collect();
    let columns = (4 * digits.len() - 1) as f32;
    let fit = (2.0 * radius / (columns * columns + 25.0).sqrt()).floor() as i64;
    let scale = ((radius / 3.0).floor() as i64).min(fit).max(1);
    let glyph_w = 3 * scale;
    let gap = scale;
    let total_w = digits.len() as i64 * glyph_w + (digits.len() as i64 - 1) * gap;
    let total_h = 5 * scale;
    let left = center.0.round() as i64 - total_w / 2;
    let top = center.1.round() as i64 - total_h / 2;
    for (k, d) in digits.iter().enumerate() {
        let x_origin = left + k as i64 * (glyph_w + gap);
        for (row, &bits) in DIGITS[*d].iter().enumerate() {
            for col in 0..3i64 {
                if (bits >> (2 - col)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            put(
                                raster,
                                x_origin + col * scale + sx,
                                top + row as i64 * scale + sy,
                                [255, 255, 255, 255],
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Draw one annotation onto a raster, in place. Out-of-image parts are clipped.
pub fn draw(raster: &mut Raster, annotation: &Annotation) {
    match annotation {
        Annotation::Line {
            from,
            to,
            width,
            color,
        } => {
            let mut cover = Coverage::new(raster);
            cover.segment(*from, *to, *width);
            cover.paint(raster, *color);
        }
        Annotation::Rectangle { rect, width, color } => {
            let (x0, y0) = (rect.x as f32, rect.y as f32);
            let (x1, y1) = ((rect.x + rect.width) as f32, (rect.y + rect.height) as f32);
            let mut cover = Coverage::new(raster);
            cover.segment((x0, y0), (x1, y0), *width);
            cover.segment((x1, y0), (x1, y1), *width);
            cover.segment((x1, y1), (x0, y1), *width);
            cover.segment((x0, y1), (x0, y0), *width);
            cover.paint(raster, *color);
        }
        Annotation::Ellipse { rect, width, color } => {
            let rx = rect.width as f32 / 2.0;
            let ry = rect.height as f32 / 2.0;
            let cx = rect.x as f32 + rx;
            let cy = rect.y as f32 + ry;
            // One point per half pixel of circumference, so the outline has no gaps.
            let circumference = std::f32::consts::PI
                * (3.0 * (rx + ry) - ((3.0 * rx + ry) * (rx + 3.0 * ry)).sqrt());
            let n = ((circumference * 2.0).ceil() as u32).max(16);
            let mut cover = Coverage::new(raster);
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=n {
                let t = i as f32 / n as f32 * std::f32::consts::TAU;
                let p = (cx + rx * t.cos(), cy + ry * t.sin());
                if let Some(q) = prev {
                    cover.segment(q, p, *width);
                }
                prev = Some(p);
            }
            cover.paint(raster, *color);
        }
        Annotation::Pen {
            points,
            width,
            color,
        }
        | Annotation::Highlighter {
            points,
            width,
            color,
        } => {
            let mut cover = Coverage::new(raster);
            for pair in points.windows(2) {
                cover.segment(pair[0], pair[1], *width);
            }
            if let [only] = points.as_slice() {
                cover.disc(only.0, only.1, (width / 2.0).max(0.5));
            }
            cover.paint(raster, *color);
        }
        Annotation::Blur { rect, radius } => blur(raster, *rect, *radius),
        Annotation::Pixelate { rect, block } => pixelate(raster, *rect, *block),
        Annotation::Marker {
            center,
            number,
            radius,
            color,
        } => marker(raster, *center, *number, *radius, *color),
        Annotation::Text {
            at,
            text,
            size,
            color,
        } => crate::text::draw_text(raster, text, *at, *size, *color),
    }
}

/// Apply annotations in order to a copy of the raster. Pure.
pub fn apply_annotations(raster: &Raster, annotations: &[Annotation]) -> Raster {
    let mut out = raster.clone();
    for a in annotations {
        draw(&mut out, a);
    }
    out
}

/// An editing session with undo and redo (REQ-IMG-4). Each change is one step. A new change after an undo
/// discards the redo steps, as text editors do.
#[derive(Clone, Debug)]
pub struct EditSession {
    current: Raster,
    undo: Vec<Raster>,
    redo: Vec<Raster>,
    /// Counts every change, undo and redo, so a caller can tell whether a saved copy is still current.
    revision: u64,
}

impl EditSession {
    /// A session on `raster`, with no history.
    pub fn new(raster: Raster) -> EditSession {
        EditSession {
            current: raster,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
        }
    }

    /// The image as it is now.
    pub fn current(&self) -> &Raster {
        &self.current
    }

    /// A number that differs after every change, undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// True when there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// True when there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Replace the image with `next` as one step. Clears the redo steps.
    pub fn commit(&mut self, next: Raster) {
        let previous = std::mem::replace(&mut self.current, next);
        self.undo.push(previous);
        self.redo.clear();
        self.revision += 1;
    }

    /// Apply a transform as one step. The transform gets the current image and returns the new one.
    pub fn apply(&mut self, transform: impl FnOnce(&Raster) -> Raster) {
        let next = transform(&self.current);
        self.commit(next);
    }

    /// Apply annotations as one step.
    pub fn annotate(&mut self, annotations: &[Annotation]) {
        let next = apply_annotations(&self.current, annotations);
        self.commit(next);
    }

    /// Replace the current image without adding a step.
    ///
    /// The image editor uses this while a text annotation is being moved or restyled: placing the
    /// label was the one step, so dragging the same label updates that step instead of filling the
    /// undo history with every intermediate position. `undo` still returns to the image as it was
    /// before the label was placed. The redo steps are discarded, because they name images this
    /// amendment can no longer lead to.
    pub fn amend_last(&mut self, next: Raster) {
        self.current = next;
        self.redo.clear();
        self.revision += 1;
    }

    /// Rotate freely by `degrees` as one step.
    pub fn rotate_free(&mut self, degrees: f64, background: Pixel) {
        self.apply(|r| rotate_free(r, degrees, background));
    }

    /// Flip as one step.
    pub fn flip(&mut self, axis: Axis) {
        self.apply(|r| flip(r, axis));
    }

    /// Resize as one step.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.apply(|r| resize(r, width, height));
    }

    /// Undo the last step. `false` when there is none.
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(previous) => {
                let now = std::mem::replace(&mut self.current, previous);
                self.redo.push(now);
                self.revision += 1;
                true
            }
            None => false,
        }
    }

    /// Redo the last undone step. `false` when there is none.
    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                let now = std::mem::replace(&mut self.current, next);
                self.undo.push(now);
                self.revision += 1;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: Pixel) -> Raster {
        Raster::from_fn(w, h, |_, _| c)
    }

    #[test]
    fn an_amended_label_still_undoes_in_one_step() {
        let base = solid(40, 30, [10, 20, 30, 255]);
        let mut session = EditSession::new(base.clone());
        let label = |at: (f32, f32)| Annotation::Text {
            at,
            text: "ok".to_string(),
            size: 12.0,
            color: [255, 255, 255, 255],
        };
        session.annotate(&[label((3.0, 22.0))]);
        let placed = session.current().clone();
        let mut dragged = placed.clone();
        crate::text::draw_text(&mut dragged, "ok", (20.0, 10.0), 12.0, [255, 255, 255, 255]);
        session.amend_last(dragged.clone());
        assert_eq!(
            session.current().rgba,
            dragged.rgba,
            "the dragged label is the current image"
        );
        assert!(session.undo(), "placing the label was one step");
        assert_eq!(
            session.current().rgba,
            base.rgba,
            "undo returns to the image before the label"
        );
        assert!(!session.undo(), "dragging added no second step");
        assert_eq!(
            session.revision(),
            3,
            "the label, the drag and the undo each count; the undo that did nothing does not"
        );
    }

    /// The white pixels of a marker's digits, for a marker at the centre of a black 100 by 100 raster.
    fn marker_ink(number: u32, radius: f32) -> Vec<(u32, u32)> {
        let mut r = solid(100, 100, [0, 0, 0, 255]);
        let annotation = Annotation::Marker {
            center: (50.0, 50.0),
            number,
            radius,
            color: [200, 0, 0, 255],
        };
        draw(&mut r, &annotation);
        let mut ink = Vec::new();
        for y in 0..100u32 {
            for x in 0..100u32 {
                if r.pixel(x, y) == [255, 255, 255, 255] {
                    ink.push((x, y));
                }
            }
        }
        ink
    }

    #[test]
    fn a_marker_number_stays_inside_its_disc_however_many_digits_it_has() {
        for radius in [10.0f32, 14.0, 20.0] {
            for number in [7u32, 12, 123, 1234, 12345] {
                let ink = marker_ink(number, radius);
                assert!(
                    !ink.is_empty(),
                    "number {number}, radius {radius}: digits are drawn"
                );
                for (x, y) in ink {
                    let dx = x as f32 + 0.5 - 50.0;
                    let dy = y as f32 + 0.5 - 50.0;
                    let d = dx.hypot(dy);
                    assert!(
                        d <= radius + 1.0,
                        "number {number}, radius {radius}: ink at distance {d}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_one_digit_marker_keeps_its_size() {
        // The scale of a single digit is a third of the radius, rounded down, as before the fit rule.
        for (radius, scale) in [(9.0f32, 3u32), (12.0, 4), (21.0, 7)] {
            let ink = marker_ink(8, radius);
            let top = ink.iter().map(|p| p.1).min().expect("ink");
            let bottom = ink.iter().map(|p| p.1).max().expect("ink");
            assert_eq!(bottom - top + 1, 5 * scale, "radius {radius}");
        }
    }

    #[test]
    fn a_quarter_turn_by_angle_is_exact() {
        let r = Raster::from_fn(3, 2, |x, y| [x as u8, y as u8, 0, 255]);
        assert_eq!(rotate_free(&r, 90.0, [0; 4]), rotate90(&r, 1));
        assert_eq!(rotate_free(&r, -90.0, [0; 4]), rotate90(&r, 3));
    }

    #[test]
    fn a_free_rotation_grows_the_canvas_and_fills_the_corners() {
        let r = solid(10, 10, [200, 0, 0, 255]);
        let out = rotate_free(&r, 45.0, [0, 0, 255, 255]);
        assert_eq!((out.width, out.height), (15, 15), "ceil(10 * sqrt 2)");
        assert_eq!(
            out.pixel(0, 0),
            [0, 0, 255, 255],
            "a corner is outside the image"
        );
        assert_eq!(out.pixel(7, 7), [200, 0, 0, 255], "the centre is inside");
    }

    #[test]
    fn a_line_covers_its_end_points() {
        let mut r = solid(20, 20, [255, 255, 255, 255]);
        draw(
            &mut r,
            &Annotation::Line {
                from: (2.5, 2.5),
                to: (17.5, 2.5),
                width: 1.0,
                color: [0, 0, 0, 255],
            },
        );
        assert_eq!(r.pixel(2, 2), [0, 0, 0, 255]);
        assert_eq!(r.pixel(17, 2), [0, 0, 0, 255]);
        assert_eq!(r.pixel(10, 2), [0, 0, 0, 255]);
        assert_eq!(r.pixel(10, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn a_rectangle_is_an_outline() {
        let mut r = solid(20, 20, [255, 255, 255, 255]);
        let rect = Rect {
            x: 4,
            y: 4,
            width: 10,
            height: 10,
        };
        draw(
            &mut r,
            &Annotation::Rectangle {
                rect,
                width: 2.0,
                color: [255, 0, 0, 255],
            },
        );
        assert_eq!(r.pixel(4, 9), [255, 0, 0, 255]);
        assert_eq!(r.pixel(9, 4), [255, 0, 0, 255]);
        assert_eq!(
            r.pixel(9, 9),
            [255, 255, 255, 255],
            "the inside is not filled"
        );
    }

    #[test]
    fn an_ellipse_passes_through_the_middle_of_each_side() {
        let mut r = solid(30, 30, [255, 255, 255, 255]);
        // An odd size puts the centre on a pixel centre (14.5, 14.5), so the middles fall inside pixels.
        let rect = Rect {
            x: 4,
            y: 4,
            width: 21,
            height: 21,
        };
        draw(
            &mut r,
            &Annotation::Ellipse {
                rect,
                width: 2.0,
                color: [0, 0, 255, 255],
            },
        );
        assert_eq!(r.pixel(14, 4), [0, 0, 255, 255], "top middle");
        assert_eq!(r.pixel(4, 14), [0, 0, 255, 255], "left middle");
        assert_eq!(r.pixel(14, 14), [255, 255, 255, 255], "the centre is empty");
    }

    #[test]
    fn a_translucent_stroke_blends_with_what_is_under_it() {
        let mut r = solid(10, 10, [0, 0, 0, 255]);
        draw(
            &mut r,
            &Annotation::Highlighter {
                points: vec![(1.0, 5.0), (8.0, 5.0)],
                width: 2.0,
                color: [255, 255, 255, 128],
            },
        );
        let p = r.pixel(4, 5);
        assert!(
            p[0] > 100 && p[0] < 160,
            "about half white over black, got {p:?}"
        );
    }

    #[test]
    fn pixelate_averages_each_block() {
        // Columns alternate 0 and 254; one 2x2 block averages to 127 everywhere in it.
        let mut r = Raster::from_fn(2, 2, |x, _| {
            if x == 0 {
                [0, 0, 0, 255]
            } else {
                [254, 254, 254, 255]
            }
        });
        draw(
            &mut r,
            &Annotation::Pixelate {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 2,
                },
                block: 2,
            },
        );
        assert_eq!(r, solid(2, 2, [127, 127, 127, 255]));
    }

    #[test]
    fn pixelate_leaves_pixels_outside_its_rectangle_alone() {
        let mut r = Raster::from_fn(4, 1, |x, _| [x as u8 * 10, 0, 0, 255]);
        draw(
            &mut r,
            &Annotation::Pixelate {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 1,
                },
                block: 2,
            },
        );
        assert_eq!(r.pixel(2, 0), [20, 0, 0, 255]);
        assert_eq!(r.pixel(3, 0), [30, 0, 0, 255]);
    }

    #[test]
    fn blur_softens_an_edge_and_keeps_flat_areas_flat() {
        let mut flat = solid(12, 12, [90, 90, 90, 255]);
        draw(
            &mut flat,
            &Annotation::Blur {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 12,
                    height: 12,
                },
                radius: 2,
            },
        );
        assert_eq!(flat, solid(12, 12, [90, 90, 90, 255]));
        let mut edge = Raster::from_fn(12, 1, |x, _| {
            if x < 6 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        draw(
            &mut edge,
            &Annotation::Blur {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 12,
                    height: 1,
                },
                radius: 2,
            },
        );
        let (a, b) = (edge.pixel(5, 0)[0], edge.pixel(6, 0)[0]);
        assert!(
            a > 0 && a < 255 && b > 0 && b < 255,
            "the edge is softened: {a} {b}"
        );
    }

    #[test]
    fn a_marker_draws_its_disc_and_white_digits() {
        let mut r = solid(30, 30, [255, 255, 255, 255]);
        draw(
            &mut r,
            &Annotation::Marker {
                center: (15.0, 15.0),
                number: 1,
                radius: 9.0,
                color: [200, 0, 0, 255],
            },
        );
        // The digit "1" is scaled 3x; its stem is the middle column, which covers x 14 to 16 at the centre.
        assert_eq!(
            r.pixel(15, 15),
            [255, 255, 255, 255],
            "the stem of the digit is white"
        );
        assert_eq!(
            r.pixel(12, 15),
            [200, 0, 0, 255],
            "the disc is red where the digit has no ink"
        );
        assert_eq!(
            r.pixel(5, 5),
            [255, 255, 255, 255],
            "outside the disc is untouched"
        );
    }

    #[test]
    fn the_history_undoes_and_redoes_one_step_at_a_time() {
        let mut s = EditSession::new(solid(4, 4, [0, 0, 0, 255]));
        s.annotate(&[Annotation::Pixelate {
            rect: Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            block: 4,
        }]);
        s.flip(Axis::Horizontal);
        assert!(s.can_undo() && !s.can_redo());
        assert!(s.undo());
        assert!(s.can_redo());
        assert!(s.redo());
        assert!(!s.redo(), "nothing left to redo");
        s.undo();
        s.undo();
        assert!(!s.undo(), "the start is reached");
        assert_eq!(s.current(), &solid(4, 4, [0, 0, 0, 255]));
    }

    #[test]
    fn a_new_change_after_undo_clears_the_redo_steps() {
        let mut s = EditSession::new(solid(2, 2, [0, 0, 0, 255]));
        s.resize(3, 3);
        s.undo();
        s.flip(Axis::Vertical);
        assert!(!s.can_redo());
    }
}
