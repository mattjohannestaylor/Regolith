//! The golden-image harness (section 7.4, task G0-4 follow-up).
//!
//! What it does: hold an RGBA image, write it as a small PNG, read that PNG back, compare two images
//! with a per-channel tolerance plus a perceptual metric (mean CIE76 delta E), and run the update
//! workflow that regenerates goldens for human review.
//!
//! What it does not do: render anything. The software rasterizer that turns editor and widget state
//! into an [`Image`] belongs to `editor-ui` (5.11) and arrives with it, with the bundled test fonts and
//! no subpixel anti-aliasing that 7.4 requires. [`Image`] has just enough drawing (filled rectangles
//! and lines) to test the harness and to draw synthetic widgets. These images are test output only and
//! are never shipped, so HC-9 does not apply to them.
//!
//! PNG files are written with fixed-Huffman deflate that matches runs of pixels and repeats of the
//! previous row, so flat UI screenshots compress by a factor of fifty or more and goldens stay small in
//! the repository. The reader accepts what the writer writes (stored and fixed-Huffman blocks, filter 0,
//! 8-bit RGBA). The algorithm was checked in Python against zlib in both directions before it was
//! written here. A PNG from another tool will usually use dynamic Huffman blocks and is refused with a
//! clear message: make goldens with the update workflow.

use std::path::{Path, PathBuf};

use crate::hash::{adler32, crc32};
use crate::images::{PNG_SIGNATURE, png_chunk};

/// Set this environment variable to `1` to rewrite goldens instead of comparing against them.
pub const UPDATE_ENV: &str = "REGOLITH_UPDATE_GOLDENS";

/// An 8-bit RGBA image, row by row from the top left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes: R, G, B, A for each pixel.
    pub rgba: Vec<u8>,
}

impl Image {
    /// A `width` by `height` image filled with one colour.
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Image {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width as usize) * (height as usize) {
            rgba.extend_from_slice(&fill);
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        ((y as usize) * (self.width as usize) + x as usize) * 4
    }

    /// The pixel at (x, y). Panics outside the image.
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let o = self.offset(x, y);
        [
            self.rgba[o],
            self.rgba[o + 1],
            self.rgba[o + 2],
            self.rgba[o + 3],
        ]
    }

    /// Set the pixel at (x, y). Panics outside the image.
    pub fn set(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        let o = self.offset(x, y);
        self.rgba[o..o + 4].copy_from_slice(&pixel);
    }

    /// Fill a rectangle, clipped to the image.
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, pixel: [u8; 4]) {
        let x_end = x.saturating_add(w).min(self.width);
        let y_end = y.saturating_add(h).min(self.height);
        for yy in y..y_end {
            for xx in x..x_end {
                self.set(xx, yy, pixel);
            }
        }
    }

    /// A one-pixel horizontal line, clipped.
    pub fn hline(&mut self, x: u32, y: u32, len: u32, pixel: [u8; 4]) {
        self.fill_rect(x, y, len, 1, pixel);
    }

    /// A one-pixel vertical line, clipped.
    pub fn vline(&mut self, x: u32, y: u32, len: u32, pixel: [u8; 4]) {
        self.fill_rect(x, y, 1, len, pixel);
    }

    /// A one-pixel rectangle outline, clipped.
    pub fn stroke_rect(&mut self, x: u32, y: u32, w: u32, h: u32, pixel: [u8; 4]) {
        if w == 0 || h == 0 {
            return;
        }
        self.hline(x, y, w, pixel);
        self.hline(x, y + h - 1, w, pixel);
        self.vline(x, y, h, pixel);
        self.vline(x + w - 1, y, h, pixel);
    }
}

// ---------------------------------------------------------------------------------------------
// Deflate: fixed Huffman codes, matches only at two distances (one pixel back, one row back).

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn new() -> BitWriter {
        BitWriter {
            out: Vec::new(),
            acc: 0,
            n: 0,
        }
    }

    /// Write `count` bits of `value`, least significant bit first (how deflate packs fields).
    fn bits(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Write a Huffman code: most significant bit first.
    fn code(&mut self, code: u32, count: u32) {
        let mut reversed = 0u32;
        for i in 0..count {
            reversed |= ((code >> i) & 1) << (count - 1 - i);
        }
        self.bits(reversed, count);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push((self.acc & 0xFF) as u8);
        }
        self.out
    }
}

fn put_litlen(w: &mut BitWriter, symbol: u32) {
    match symbol {
        0..=143 => w.code(0x30 + symbol, 8),
        144..=255 => w.code(0x190 + symbol - 144, 9),
        256..=279 => w.code(symbol - 256, 7),
        _ => w.code(0xC0 + symbol - 280, 8),
    }
}

fn put_match(w: &mut BitWriter, length: usize, distance: usize) {
    let mut li = 0usize;
    for (i, base) in LEN_BASE.iter().enumerate() {
        if usize::from(*base) <= length {
            li = i;
        }
    }
    put_litlen(w, 257 + li as u32);
    w.bits(
        (length - usize::from(LEN_BASE[li])) as u32,
        u32::from(LEN_EXTRA[li]),
    );
    let mut di = 0usize;
    for (i, base) in DIST_BASE.iter().enumerate() {
        if usize::from(*base) <= distance {
            di = i;
        }
    }
    w.code(di as u32, 5);
    w.bits(
        (distance - usize::from(DIST_BASE[di])) as u32,
        u32::from(DIST_EXTRA[di]),
    );
}

/// A zlib stream: header, one fixed-Huffman block, Adler-32. `near` and `far` are the two match
/// distances to try (0 disables one).
fn zlib_compress(data: &[u8], near: usize, far: usize) -> Vec<u8> {
    let mut w = BitWriter::new();
    w.bits(1, 1); // final block
    w.bits(1, 2); // fixed Huffman codes
    let mut i = 0usize;
    while i < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        for d in [near, far] {
            if d > 0 && d <= i && d <= 32_768 {
                let mut l = 0usize;
                while i + l < data.len() && l < 258 && data[i + l] == data[i + l - d] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = d;
                }
            }
        }
        if best_len >= 3 {
            put_match(&mut w, best_len, best_dist);
            i += best_len;
        } else {
            put_litlen(&mut w, u32::from(data[i]));
            i += 1;
        }
    }
    put_litlen(&mut w, 256);
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&w.finish());
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Result<u32, String> {
        if self.pos >= self.data.len() {
            return Err("unexpected end of deflate data".to_string());
        }
        let b = (self.data[self.pos] >> self.bit) & 1;
        self.bit += 1;
        if self.bit == 8 {
            self.bit = 0;
            self.pos += 1;
        }
        Ok(u32::from(b))
    }

    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            v |= self.bit()? << i;
        }
        Ok(v)
    }

    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

fn read_litlen(r: &mut BitReader<'_>) -> Result<u32, String> {
    let mut v = 0u32;
    for n in 1..=9u32 {
        v = (v << 1) | r.bit()?;
        if n == 7 && v <= 0x17 {
            return Ok(256 + v);
        }
        if n == 8 {
            if (0x30..=0xBF).contains(&v) {
                return Ok(v - 0x30);
            }
            if (0xC0..=0xC7).contains(&v) {
                return Ok(280 + v - 0xC0);
            }
        }
        if n == 9 && (0x190..=0x1FF).contains(&v) {
            return Ok(144 + v - 0x190);
        }
    }
    Err("invalid Huffman code".to_string())
}

/// Decompress a zlib stream made of stored and fixed-Huffman blocks.
fn zlib_decompress(z: &[u8]) -> Result<Vec<u8>, String> {
    if z.len() < 6 || (u32::from(z[0]) * 256 + u32::from(z[1])) % 31 != 0 || z[0] & 0x0F != 8 {
        return Err("bad zlib header".to_string());
    }
    let mut r = BitReader {
        data: &z[2..],
        pos: 0,
        bit: 0,
    };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = r.bits(1)?;
        let kind = r.bits(2)?;
        match kind {
            0 => {
                r.align();
                let len = r.bits(16)?;
                let nlen = r.bits(16)?;
                if len != (!nlen & 0xFFFF) {
                    return Err("stored block LEN and NLEN disagree".to_string());
                }
                for _ in 0..len {
                    out.push(r.bits(8)? as u8);
                }
            }
            1 => loop {
                let symbol = read_litlen(&mut r)?;
                if symbol < 256 {
                    out.push(symbol as u8);
                } else if symbol == 256 {
                    break;
                } else {
                    let li = (symbol - 257) as usize;
                    if li > 28 {
                        return Err("invalid length symbol".to_string());
                    }
                    let length = usize::from(LEN_BASE[li]) + r.bits(u32::from(LEN_EXTRA[li]))? as usize;
                    let mut di = 0u32;
                    for _ in 0..5 {
                        di = (di << 1) | r.bit()?;
                    }
                    if di > 29 {
                        return Err("invalid distance symbol".to_string());
                    }
                    let di = di as usize;
                    let distance = usize::from(DIST_BASE[di]) + r.bits(u32::from(DIST_EXTRA[di]))? as usize;
                    if distance > out.len() {
                        return Err("match reaches before the start of the data".to_string());
                    }
                    for _ in 0..length {
                        let b = out[out.len() - distance];
                        out.push(b);
                    }
                }
            },
            _ => return Err("unsupported deflate block type (only stored and fixed-Huffman blocks are read; make goldens with the update workflow)".to_string()),
        }
        if last == 1 {
            break;
        }
    }
    r.align();
    let at = 2 + r.pos;
    if z.len() < at + 4 {
        return Err("missing Adler-32".to_string());
    }
    let stored = u32::from_be_bytes([z[at], z[at + 1], z[at + 2], z[at + 3]]);
    if stored != adler32(&out) {
        return Err("bad Adler-32".to_string());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// PNG: 8-bit RGBA, filter 0.

/// Write an image as a PNG.
pub fn encode_png(image: &Image) -> Vec<u8> {
    let stride = 1 + 4 * image.width as usize;
    let mut raw: Vec<u8> = Vec::with_capacity(stride * image.height as usize);
    for y in 0..image.height as usize {
        raw.push(0);
        let start = y * 4 * image.width as usize;
        raw.extend_from_slice(&image.rgba[start..start + 4 * image.width as usize]);
    }
    let mut ihdr: Vec<u8> = Vec::with_capacity(13);
    ihdr.extend_from_slice(&image.width.to_be_bytes());
    ihdr.extend_from_slice(&image.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit, RGBA, deflate, filter 0, no interlace
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&PNG_SIGNATURE);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_compress(&raw, 4, stride));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// Read a PNG written by [`encode_png`].
pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("not a PNG file".to_string());
    }
    let mut pos = 8usize;
    let mut size: Option<(u32, u32)> = None;
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_end = false;
    while pos + 12 <= bytes.len() && !saw_end {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let end = pos + 8 + len;
        if end + 4 > bytes.len() {
            return Err("truncated PNG chunk".to_string());
        }
        let data = &bytes[pos + 8..end];
        let stored =
            u32::from_be_bytes([bytes[end], bytes[end + 1], bytes[end + 2], bytes[end + 3]]);
        if crc32(&bytes[pos + 4..end]) != stored {
            return Err(format!(
                "bad CRC in PNG chunk {}",
                String::from_utf8_lossy(kind)
            ));
        }
        if kind == b"IHDR" {
            if data.len() != 13 || data[8..13] != [8, 6, 0, 0, 0] {
                return Err("unsupported PNG (expected 8-bit RGBA, no interlace)".to_string());
            }
            size = Some((
                u32::from_be_bytes([data[0], data[1], data[2], data[3]]),
                u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
            ));
        } else if kind == b"IDAT" {
            idat.extend_from_slice(data);
        } else if kind == b"IEND" {
            saw_end = true;
        }
        pos = end + 4;
    }
    if !saw_end {
        return Err("PNG has no IEND chunk".to_string());
    }
    let (width, height) = size.ok_or_else(|| "PNG has no IHDR chunk".to_string())?;
    let raw = zlib_decompress(&idat)?;
    let stride = 1 + 4 * width as usize;
    if raw.len() != stride * height as usize {
        return Err("PNG pixel data has the wrong length".to_string());
    }
    let mut rgba: Vec<u8> = Vec::with_capacity(4 * width as usize * height as usize);
    for y in 0..height as usize {
        let row = &raw[y * stride..(y + 1) * stride];
        if row[0] != 0 {
            return Err(
                "PNG row uses a filter other than 0 (make goldens with the update workflow)"
                    .to_string(),
            );
        }
        rgba.extend_from_slice(&row[1..]);
    }
    Ok(Image {
        width,
        height,
        rgba,
    })
}

// ---------------------------------------------------------------------------------------------
// Comparison.

fn srgb_to_linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn lab_f(t: f64) -> f64 {
    if t > 0.008_856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}

/// CIE L*a*b* of an sRGB colour (D65 white point).
pub fn srgb_to_lab(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = 0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b;
    let (fx, fy, fz) = (lab_f(x / 0.950_47), lab_f(y), lab_f(z / 1.088_83));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

/// CIE76 colour difference between two sRGB colours: about 1 is the smallest difference an eye
/// notices; 100 is white against black.
pub fn delta_e(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (l1, a1, b1) = srgb_to_lab(a[0], a[1], a[2]);
    let (l2, a2, b2) = srgb_to_lab(b[0], b[1], b[2]);
    ((l1 - l2).powi(2) + (a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt()
}

/// How different two images are.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// The images have different dimensions; nothing else is meaningful.
    pub size_mismatch: bool,
    /// Pixels where some channel differs by more than the channel tolerance.
    pub differing_pixels: u64,
    /// `differing_pixels` over all pixels.
    pub fraction: f64,
    /// The largest difference in any channel of any pixel (alpha included).
    pub max_channel_diff: u8,
    /// Mean delta E over all pixels (colour only; 0.0 for identical images).
    pub mean_delta_e: f64,
}

/// What counts as the same (7.4: a small tolerance plus a perceptual metric).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// A channel may differ by this much without the pixel counting as different.
    pub channel: u8,
    /// This fraction of pixels may differ.
    pub max_fraction: f64,
    /// The mean delta E may be this large.
    pub max_mean_delta_e: f64,
}

impl Tolerance {
    /// Exactly equal. Right for flat vector UI drawn without anti-aliasing differences.
    pub const EXACT: Tolerance = Tolerance {
        channel: 0,
        max_fraction: 0.0,
        max_mean_delta_e: 0.0,
    };
    /// A small allowance for anti-aliasing noise: channels within 2, at most 0.1% of pixels outside
    /// that, mean delta E under 0.05.
    pub const SMALL: Tolerance = Tolerance {
        channel: 2,
        max_fraction: 0.001,
        max_mean_delta_e: 0.05,
    };
}

impl Comparison {
    /// Whether the difference is inside `tolerance`.
    pub fn within(&self, tolerance: &Tolerance) -> bool {
        !self.size_mismatch
            && self.fraction <= tolerance.max_fraction
            && self.mean_delta_e <= tolerance.max_mean_delta_e
    }
}

/// Compare two images. `channel_tolerance` decides which pixels count as differing.
pub fn compare(actual: &Image, golden: &Image, channel_tolerance: u8) -> Comparison {
    if actual.width != golden.width || actual.height != golden.height {
        return Comparison {
            size_mismatch: true,
            differing_pixels: 0,
            fraction: 1.0,
            max_channel_diff: 255,
            mean_delta_e: 0.0,
        };
    }
    let pixels = u64::from(actual.width) * u64::from(actual.height);
    let mut differing = 0u64;
    let mut max_diff = 0u8;
    let mut delta_sum = 0.0f64;
    for i in 0..pixels as usize {
        let a = &actual.rgba[i * 4..i * 4 + 4];
        let g = &golden.rgba[i * 4..i * 4 + 4];
        if a == g {
            continue;
        }
        let mut worst = 0u8;
        for (x, y) in a.iter().zip(g.iter()) {
            worst = worst.max(x.abs_diff(*y));
        }
        max_diff = max_diff.max(worst);
        if worst > channel_tolerance {
            differing += 1;
        }
        delta_sum += delta_e([a[0], a[1], a[2]], [g[0], g[1], g[2]]);
    }
    let fraction = if pixels == 0 {
        0.0
    } else {
        differing as f64 / pixels as f64
    };
    let mean = if pixels == 0 {
        0.0
    } else {
        delta_sum / pixels as f64
    };
    Comparison {
        size_mismatch: false,
        differing_pixels: differing,
        fraction,
        max_channel_diff: max_diff,
        mean_delta_e: mean,
    }
}

/// A picture of the difference: pixels that differ are red, the rest are the golden dimmed.
pub fn diff_image(actual: &Image, golden: &Image) -> Image {
    let w = actual.width.max(golden.width);
    let h = actual.height.max(golden.height);
    let mut out = Image::new(w, h, [255, 0, 255, 255]);
    for y in 0..h {
        for x in 0..w {
            if x < actual.width && y < actual.height && x < golden.width && y < golden.height {
                let (a, g) = (actual.get(x, y), golden.get(x, y));
                if a == g {
                    out.set(x, y, [g[0] / 3 + 85, g[1] / 3 + 85, g[2] / 3 + 85, 255]);
                } else {
                    out.set(x, y, [255, 0, 0, 255]);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The update workflow.

/// What a golden check did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoldenOutcome {
    /// The image matched the golden.
    Matched,
    /// The golden was (re)written. It needs human review before it is committed.
    Updated(PathBuf),
    /// There was no golden (or the file was not a readable PNG), so the image was written as the new golden. It needs
    /// human review before it is committed.
    Created(PathBuf),
}

/// A directory of goldens and the rules for checking against it.
#[derive(Clone, Debug)]
pub struct GoldenStore {
    dir: PathBuf,
    failures: PathBuf,
    update: bool,
    create_missing: bool,
}

impl GoldenStore {
    /// Goldens in `dir`. Update mode is on when `REGOLITH_UPDATE_GOLDENS=1`. A golden that is missing, or that is
    /// not a readable PNG, is created from the image under test, unless the `CI` variable is set (there a missing
    /// golden is a failure). A golden that is readable but different is always a failure and is never overwritten:
    /// only update mode replaces it. Failure artifacts (the actual image and a diff) go to
    /// `<dir>/../golden-failures/`, which git ignores.
    pub fn new(dir: &Path) -> GoldenStore {
        let update = std::env::var(UPDATE_ENV).is_ok_and(|v| v == "1");
        GoldenStore::with_mode(dir, &dir.join("..").join("golden-failures"), update)
            .creating_missing(std::env::var_os("CI").is_none())
    }

    /// Goldens in `dir`, failure artifacts in `failures`, with update mode chosen explicitly.
    pub fn with_mode(dir: &Path, failures: &Path, update: bool) -> GoldenStore {
        GoldenStore {
            dir: dir.to_path_buf(),
            failures: failures.to_path_buf(),
            update,
            create_missing: false,
        }
    }

    /// Whether a missing (or unreadable) golden is created from the image under test instead of failing.
    pub fn creating_missing(mut self, on: bool) -> GoldenStore {
        self.create_missing = on;
        self
    }

    fn write(&self, path: &Path, image: &Image) -> Result<PathBuf, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(path);
        std::fs::write(path, encode_png(image)).map_err(|e| e.to_string())?;
        Ok(path.to_path_buf())
    }

    fn safe_name(name: &str) -> Result<(), String> {
        let ok = !name.is_empty()
            && !name.starts_with('/')
            && name
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != "..")
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'));
        if ok {
            Ok(())
        } else {
            Err(format!(
                "golden name {name:?} must be relative and use only letters, digits, - _ . and /"
            ))
        }
    }

    /// Check `actual` against the golden called `name` (no extension). In update mode, write it.
    pub fn check(
        &self,
        name: &str,
        actual: &Image,
        tolerance: &Tolerance,
    ) -> Result<GoldenOutcome, String> {
        GoldenStore::safe_name(name)?;
        let path = self.dir.join(format!("{name}.png"));
        if self.update {
            return self.write(&path, actual).map(GoldenOutcome::Updated);
        }
        let golden = match std::fs::read(&path) {
            Ok(bytes) => match decode_png(&bytes) {
                Ok(golden) => golden,
                // A file that is not a readable PNG is a reference for nothing: it is replaced.
                Err(_) if self.create_missing => {
                    return self.write(&path, actual).map(GoldenOutcome::Created);
                }
                Err(e) => return Err(format!("golden {}: {e}", path.display())),
            },
            Err(_) if self.create_missing => {
                return self.write(&path, actual).map(GoldenOutcome::Created);
            }
            Err(e) => {
                return Err(format!(
                    "golden {} is missing ({e}). Create it with {UPDATE_ENV}=1, then review the image before committing it",
                    path.display()
                ));
            }
        };
        let comparison = compare(actual, &golden, tolerance.channel);
        if comparison.within(tolerance) {
            return Ok(GoldenOutcome::Matched);
        }
        let actual_path = self.failures.join(format!("{name}.actual.png"));
        let diff_path = self.failures.join(format!("{name}.diff.png"));
        if let Some(parent) = actual_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&actual_path, encode_png(actual));
        let _ = std::fs::write(&diff_path, encode_png(&diff_image(actual, &golden)));
        Err(format!(
            "golden {name} differs: {} (sizes {}x{} and {}x{}); {} pixels differ ({:.4}%), largest channel difference {}, mean delta E {:.4}. Wrote {} and {}. If the change is intended, regenerate with {UPDATE_ENV}=1 and review the new golden",
            if comparison.size_mismatch {
                "different dimensions"
            } else {
                "outside tolerance"
            },
            actual.width,
            actual.height,
            golden.width,
            golden.height,
            comparison.differing_pixels,
            comparison.fraction * 100.0,
            comparison.max_channel_diff,
            comparison.mean_delta_e,
            actual_path.display(),
            diff_path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;
    use crate::tempdir::TempDir;

    fn checker(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h, [10, 20, 30, 255]);
        for y in 0..h {
            for x in 0..w {
                if (x / 5 + y / 5) % 2 == 1 {
                    img.set(x, y, [(x * 7 % 256) as u8, (y * 5 % 256) as u8, 128, 255]);
                }
            }
        }
        img
    }

    #[test]
    fn deflate_round_trips_every_kind_of_input() {
        let mut rng = Rng::new(7);
        let noise: Vec<u8> = (0..5000).map(|_| (rng.next_u64() & 0xFF) as u8).collect();
        let all_symbols: Vec<u8> = (0..=255u8).cycle().take(768).collect();
        let cases: Vec<(&str, Vec<u8>, usize, usize)> = vec![
            ("empty", Vec::new(), 4, 100),
            ("one byte", vec![0], 4, 100),
            ("flat rows", vec![0; 201 * 60], 4, 201),
            ("noise", noise, 4, 41),
            ("long run", vec![b'A'; 100_000], 4, 41),
            ("all symbols", all_symbols, 4, 256),
        ];
        for (name, data, near, far) in cases {
            let z = zlib_compress(&data, near, far);
            assert_eq!(zlib_decompress(&z).expect(name), data, "{name}");
        }
    }

    #[test]
    fn compression_makes_flat_images_small() {
        let img = Image::new(100, 100, [30, 30, 30, 255]);
        let png = encode_png(&img);
        assert!(
            png.len() < 600,
            "a flat 100x100 RGBA image should be tiny, got {} bytes",
            png.len()
        );
    }

    #[test]
    fn real_zlib_streams_are_read() {
        // Byte vectors made with Python's zlib: fixed-Huffman blocks (arbitrary match distances and
        // lengths, which the encoder never produces) and a stored block. Each was also decoded by the
        // Python prototype of this decoder before being written here.
        let fixed: [u8; 16] = [
            0x78, 0x01, 0xCB, 0x48, 0xCD, 0xC9, 0xC9, 0x57, 0xC8, 0x40, 0x27, 0x01, 0x68, 0x03,
            0x08, 0xB1,
        ];
        let fixed_mixed: [u8; 38] = [
            0x78, 0x01, 0x63, 0x60, 0x60, 0xF8, 0xCF, 0x30, 0x98, 0x31, 0x23, 0x13, 0x33, 0x0B,
            0x2B, 0x1B, 0x3B, 0x07, 0x27, 0x17, 0x37, 0x0F, 0x2F, 0x1F, 0xBF, 0x80, 0xA0, 0x90,
            0x30, 0xC3, 0x20, 0x77, 0x33, 0x00, 0x1B, 0x91, 0x50, 0x6F,
        ];
        let stored: [u8; 14] = [
            0x78, 0x01, 0x01, 0x03, 0x00, 0xFC, 0xFF, 0x61, 0x62, 0x63, 0x02, 0x4D, 0x01, 0x27,
        ];
        assert_eq!(
            zlib_decompress(&fixed).expect("fixed"),
            b"hello hello hello hello".to_vec()
        );
        let mut expected = [0u8, 0, 0, 255].repeat(40);
        expected.extend(0..20u8);
        expected.extend([0u8, 0, 0, 255].repeat(40));
        assert_eq!(
            zlib_decompress(&fixed_mixed).expect("fixed mixed"),
            expected
        );
        assert_eq!(zlib_decompress(&stored).expect("stored"), b"abc".to_vec());
    }

    #[test]
    fn damaged_streams_are_refused() {
        let mut z = zlib_compress(b"hello hello hello hello", 4, 8);
        let last = z.len() - 1;
        z[last] ^= 1;
        assert!(
            zlib_decompress(&z).is_err(),
            "a bad Adler-32 must be refused"
        );
        assert!(zlib_decompress(&[0x78]).is_err());
        assert!(zlib_decompress(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]).is_err());
    }

    #[test]
    fn png_round_trips_pixel_for_pixel() {
        for img in [
            Image::new(1, 1, [1, 2, 3, 4]),
            checker(37, 29),
            Image::new(64, 8, [255, 255, 255, 0]),
        ] {
            let png = encode_png(&img);
            assert_eq!(decode_png(&png).expect("decode"), img);
        }
    }

    #[test]
    fn png_reader_refuses_damage_and_other_formats() {
        let mut png = encode_png(&checker(8, 8));
        let mid = png.len() / 2;
        png[mid] ^= 0xFF;
        assert!(decode_png(&png).is_err());
        assert!(decode_png(b"not a png").is_err());
        let gray = crate::images::encode_png_gray(4, 4, |x, _| x as u8);
        assert!(
            decode_png(&gray).is_err(),
            "8-bit grayscale is not what the harness writes"
        );
    }

    #[test]
    fn colour_difference_matches_reference_values() {
        let (l, a, b) = srgb_to_lab(255, 0, 0);
        assert!(
            (l - 53.2408).abs() < 0.01 && (a - 80.0925).abs() < 0.01 && (b - 67.2032).abs() < 0.01,
            "red is {l} {a} {b}"
        );
        assert!((delta_e([255, 255, 255], [0, 0, 0]) - 100.0).abs() < 0.01);
        assert_eq!(delta_e([12, 34, 56], [12, 34, 56]), 0.0);
        let small = delta_e([128, 128, 128], [129, 129, 129]);
        assert!(
            small > 0.3 && small < 0.5,
            "one grey level is a small step: {small}"
        );
    }

    #[test]
    fn identical_images_compare_equal_at_zero_tolerance() {
        let img = checker(40, 30);
        let c = compare(&img, &img, 0);
        assert!(c.within(&Tolerance::EXACT));
        assert_eq!(
            (c.differing_pixels, c.max_channel_diff, c.mean_delta_e),
            (0, 0, 0.0)
        );
    }

    #[test]
    fn one_changed_pixel_is_found_and_the_tolerance_decides_whether_it_matters() {
        let golden = Image::new(100, 100, [200, 200, 200, 255]);
        let mut actual = golden.clone();
        actual.set(10, 10, [201, 200, 200, 255]);
        let c = compare(&actual, &golden, 0);
        assert_eq!((c.differing_pixels, c.max_channel_diff), (1, 1));
        assert!(!c.within(&Tolerance::EXACT));
        assert!(
            c.within(&Tolerance::SMALL),
            "a one-level change in one pixel is inside the small tolerance"
        );
        actual.fill_rect(0, 0, 50, 50, [0, 0, 0, 255]);
        assert!(
            !compare(&actual, &golden, 2).within(&Tolerance::SMALL),
            "a large black square is not noise"
        );
    }

    #[test]
    fn different_sizes_never_match() {
        let c = compare(
            &Image::new(10, 10, [0; 4]),
            &Image::new(10, 11, [0; 4]),
            255,
        );
        assert!(
            c.size_mismatch
                && !c.within(&Tolerance {
                    channel: 255,
                    max_fraction: 1.0,
                    max_mean_delta_e: 1000.0
                })
        );
    }

    #[test]
    fn drawing_primitives_clip_to_the_image() {
        let mut img = Image::new(10, 10, [0, 0, 0, 255]);
        img.fill_rect(8, 8, 100, 100, [9, 9, 9, 255]);
        assert_eq!(img.get(9, 9), [9, 9, 9, 255]);
        img.stroke_rect(0, 0, 10, 10, [1, 1, 1, 255]);
        assert_eq!(
            (img.get(0, 0), img.get(9, 0), img.get(0, 9), img.get(5, 5)),
            (
                [1, 1, 1, 255],
                [1, 1, 1, 255],
                [1, 1, 1, 255],
                [0, 0, 0, 255]
            )
        );
        img.hline(5, 5, 100, [7, 7, 7, 255]);
        assert_eq!(img.get(9, 5), [7, 7, 7, 255]);
    }

    #[test]
    fn the_update_workflow_creates_compares_and_reports() {
        let dir = TempDir::new("golden").expect("temp dir");
        let goldens = dir.path().join("goldens");
        let failures = dir.path().join("failures");
        let img = checker(60, 40);

        let strict = GoldenStore::with_mode(&goldens, &failures, false);
        let missing = strict
            .check("widgets/table", &img, &Tolerance::EXACT)
            .expect_err("no golden yet");
        assert!(
            missing.contains("missing") && missing.contains(UPDATE_ENV),
            "{missing}"
        );

        let updating = GoldenStore::with_mode(&goldens, &failures, true);
        let outcome = updating
            .check("widgets/table", &img, &Tolerance::EXACT)
            .expect("update");
        assert_eq!(
            outcome,
            GoldenOutcome::Updated(goldens.join("widgets/table.png"))
        );

        assert_eq!(
            strict.check("widgets/table", &img, &Tolerance::EXACT),
            Ok(GoldenOutcome::Matched)
        );

        let mut changed = img.clone();
        changed.fill_rect(0, 0, 20, 20, [255, 0, 0, 255]);
        let report = strict
            .check("widgets/table", &changed, &Tolerance::EXACT)
            .expect_err("mismatch");
        assert!(
            report.contains("differs") && report.contains("pixels differ"),
            "{report}"
        );
        let actual = decode_png(
            &std::fs::read(failures.join("widgets/table.actual.png")).expect("actual written"),
        )
        .expect("decode");
        assert_eq!(actual, changed);
        let diff = decode_png(
            &std::fs::read(failures.join("widgets/table.diff.png")).expect("diff written"),
        )
        .expect("decode");
        assert_eq!(
            diff.get(0, 0),
            [255, 0, 0, 255],
            "changed pixels are red in the diff"
        );
    }

    #[test]
    fn a_missing_golden_is_created_but_a_different_one_is_never_overwritten() {
        let dir = TempDir::new("golden-create").expect("temp dir");
        let goldens = dir.path().join("goldens");
        let failures = dir.path().join("failures");
        let img = checker(60, 40);
        let store = GoldenStore::with_mode(&goldens, &failures, false).creating_missing(true);
        let path = goldens.join("a/b.png");

        assert_eq!(
            store.check("a/b", &img, &Tolerance::EXACT),
            Ok(GoldenOutcome::Created(path.clone()))
        );
        assert_eq!(
            store.check("a/b", &img, &Tolerance::EXACT),
            Ok(GoldenOutcome::Matched)
        );

        let mut changed = img.clone();
        changed.fill_rect(0, 0, 20, 20, [255, 0, 0, 255]);
        let before = std::fs::read(&path).expect("read the golden");
        let report = store
            .check("a/b", &changed, &Tolerance::EXACT)
            .expect_err("a different image is a failure, not a new golden");
        assert!(report.contains("differs"), "{report}");
        assert_eq!(
            std::fs::read(&path).expect("read the golden"),
            before,
            "the golden is untouched"
        );
    }

    #[test]
    fn a_damaged_golden_is_replaced_only_where_creation_is_on() {
        let dir = TempDir::new("golden-damaged").expect("temp dir");
        let goldens = dir.path().join("goldens");
        let failures = dir.path().join("failures");
        let img = checker(30, 20);
        std::fs::create_dir_all(&goldens).expect("dir");
        std::fs::write(goldens.join("x.png"), b"not a png").expect("write");

        let strict = GoldenStore::with_mode(&goldens, &failures, false);
        assert!(strict.check("x", &img, &Tolerance::EXACT).is_err());
        assert_eq!(
            std::fs::read(goldens.join("x.png")).expect("read"),
            b"not a png",
            "a store that does not create leaves the file alone"
        );

        let creating = strict.clone().creating_missing(true);
        assert_eq!(
            creating.check("x", &img, &Tolerance::EXACT),
            Ok(GoldenOutcome::Created(goldens.join("x.png")))
        );
        assert_eq!(
            strict.check("x", &img, &Tolerance::EXACT),
            Ok(GoldenOutcome::Matched)
        );
    }

    #[test]
    fn golden_names_cannot_escape_the_directory() {
        let dir = TempDir::new("golden-names").expect("temp dir");
        let store = GoldenStore::with_mode(dir.path(), dir.path(), true);
        for bad in ["", "/abs", "../up", "a/../b", "a//b", "has space", "a\\b"] {
            assert!(
                store
                    .check(bad, &Image::new(1, 1, [0; 4]), &Tolerance::EXACT)
                    .is_err(),
                "{bad:?}"
            );
        }
    }
}
