//! F5: twenty images (PNG, JPEG, WebP, AVIF, SVG) from 200 px to 4000 px on the long edge, plus a
//! provider that delivers their sizes late, with delays from 50 ms to 2 s (section 5.12).
//!
//! What is generated here: PNG (our own encoder, stored deflate blocks, so no dependency) and SVG.
//! What is not: JPEG, WebP and AVIF. They need real encoders, which means a new dependency, and the
//! AVIF decoder is still to be chosen (D38). The manifest lists them so nothing downstream changes
//! when they arrive; `render` returns `None` for them. See D44 in the decision log.

use crate::hash::{adler32, crc32};
use crate::rng::Rng;

/// Number of images in F5.
pub const IMAGE_COUNT: usize = 20;

/// Image formats in F5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// Portable Network Graphics.
    Png,
    /// JPEG.
    Jpeg,
    /// WebP.
    Webp,
    /// AVIF (decode supported by D38).
    Avif,
    /// Scalable Vector Graphics.
    Svg,
}

impl ImageFormat {
    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Avif => "avif",
            ImageFormat::Svg => "svg",
        }
    }

    /// Whether this crate can write files of the format today (see the module comment).
    pub fn is_generated(self) -> bool {
        matches!(self, ImageFormat::Png | ImageFormat::Svg)
    }
}

/// Long edge in pixels per image: geometric steps from 200 to 4000, rounded to 10.
pub const LONG_EDGES: [u32; IMAGE_COUNT] = [
    200, 230, 270, 320, 380, 440, 520, 600, 710, 830, 970, 1130, 1330, 1550, 1820, 2130, 2490,
    2920, 3420, 4000,
];

/// Format per image. Fixed, so file names never depend on the seed. PNG appears only where the long
/// edge is at most 1550 px, because our PNG encoder does not compress.
pub const FORMATS: [ImageFormat; IMAGE_COUNT] = [
    ImageFormat::Png,
    ImageFormat::Svg,
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::Webp,
    ImageFormat::Png,
    ImageFormat::Svg,
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::Avif,
    ImageFormat::Png,
    ImageFormat::Webp,
    ImageFormat::Svg,
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::Webp,
    ImageFormat::Jpeg,
    ImageFormat::Svg,
    ImageFormat::Avif,
    ImageFormat::Jpeg,
];

/// File name of image `index` (0-based): `f5-01.png`, `f5-02.svg`, and so on.
pub fn image_file_name(index: usize) -> String {
    format!("f5-{:02}.{}", index + 1, FORMATS[index].extension())
}

/// All twenty file names, in index order.
pub fn all_file_names() -> Vec<String> {
    (0..IMAGE_COUNT).map(image_file_name).collect()
}

/// One row of the F5 manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageEntry {
    /// 0-based position.
    pub index: usize,
    /// File name, for example `f5-04.png`.
    pub file_name: String,
    /// Format.
    pub format: ImageFormat,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Virtual time after which a late provider reports the size (50 to 2000 ms).
    pub delay_ms: u32,
}

/// The F5 manifest for a seed. The seed chooses aspect ratios and which image is delayed by how
/// much; formats, long edges and names are fixed.
pub fn manifest(seed: u64) -> Vec<ImageEntry> {
    let mut aspect_rng = Rng::derive(seed, "f5-aspect");
    let mut delays: Vec<u32> = (0..IMAGE_COUNT)
        .map(|i| 50 + (i as u32 * 1950) / (IMAGE_COUNT as u32 - 1))
        .collect();
    Rng::derive(seed, "f5-delay").shuffle(&mut delays);
    // Short edge as a fraction of the long edge.
    const RATIOS: [(u32, u32); 4] = [(1, 1), (3, 4), (2, 3), (9, 16)];
    let mut entries = Vec::with_capacity(IMAGE_COUNT);
    for index in 0..IMAGE_COUNT {
        let (num, den) = *aspect_rng.pick(&RATIOS);
        let portrait = aspect_rng.chance(1, 2);
        let long = LONG_EDGES[index];
        let short = long * num / den;
        let (width, height) = if portrait {
            (short, long)
        } else {
            (long, short)
        };
        entries.push(ImageEntry {
            index,
            file_name: image_file_name(index),
            format: FORMATS[index],
            width,
            height,
            delay_ms: delays[index],
        });
    }
    entries
}

/// The manifest as tab-separated text, one image per line, for humans and for digests.
pub fn manifest_text(seed: u64) -> String {
    let mut s = String::from("index\tfile\tformat\twidth\theight\tdelay_ms\tgenerated\n");
    for e in manifest(seed) {
        s.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            e.index + 1,
            e.file_name,
            e.format.extension(),
            e.width,
            e.height,
            e.delay_ms,
            if e.format.is_generated() { "yes" } else { "no" }
        ));
    }
    s
}

/// A size provider that answers late, in virtual time. No sleeping, so tests never flake: the test
/// decides what "now" is (AC-ED-9, E9).
#[derive(Clone, Debug)]
pub struct LateSizeProvider {
    entries: Vec<ImageEntry>,
}

impl LateSizeProvider {
    /// Provider for the manifest of `seed`.
    pub fn new(seed: u64) -> Self {
        LateSizeProvider {
            entries: manifest(seed),
        }
    }

    /// The size of image `index` if `elapsed_ms` of virtual time is enough for it to be known.
    pub fn size_at(&self, index: usize, elapsed_ms: u32) -> Option<(u32, u32)> {
        let e = self.entries.get(index)?;
        if elapsed_ms >= e.delay_ms {
            Some((e.width, e.height))
        } else {
            None
        }
    }

    /// Arrival order: `(delay_ms, index)` sorted by delay, then index.
    pub fn arrivals(&self) -> Vec<(u32, usize)> {
        let mut v: Vec<(u32, usize)> = self.entries.iter().map(|e| (e.delay_ms, e.index)).collect();
        v.sort_unstable();
        v
    }
}

// ---------------------------------------------------------------------------------------------
// PNG: 8-bit grayscale, filter 0, zlib stored blocks.

pub(crate) const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

pub(crate) fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = vec![0x78, 0x01];
    if raw.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let mut chunks = raw.chunks(65_535).peekable();
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            out.push(u8::from(last));
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

/// Encode an 8-bit grayscale PNG. `pixel(x, y)` gives the value at each position.
pub fn encode_png_gray(width: u32, height: u32, pixel: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut raw: Vec<u8> = Vec::with_capacity((height as usize) * (width as usize + 1));
    for y in 0..height {
        raw.push(0); // filter type 0 (None)
        for x in 0..width {
            raw.push(pixel(x, y));
        }
    }
    let mut ihdr: Vec<u8> = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // depth 8, grayscale, deflate, filter 0, no interlace
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&PNG_SIGNATURE);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// What `inspect_png` learned about a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngInfo {
    /// Width from the IHDR chunk.
    pub width: u32,
    /// Height from the IHDR chunk.
    pub height: u32,
    /// Length of the decompressed scanline data.
    pub raw_len: usize,
}

/// Check a PNG written by `encode_png_gray`: signature, every chunk CRC, the IHDR, the stored-block
/// zlib stream, its Adler-32 and the decompressed length. It does not decode other PNG variants.
pub fn inspect_png(bytes: &[u8]) -> Result<PngInfo, String> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("bad PNG signature".to_string());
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
            return Err("truncated chunk".to_string());
        }
        let data = &bytes[pos + 8..end];
        let stored_crc =
            u32::from_be_bytes([bytes[end], bytes[end + 1], bytes[end + 2], bytes[end + 3]]);
        if crc32(&bytes[pos + 4..end]) != stored_crc {
            return Err(format!(
                "bad CRC in chunk {}",
                String::from_utf8_lossy(kind)
            ));
        }
        if kind == b"IHDR" {
            if data.len() != 13 {
                return Err("IHDR is not 13 bytes".to_string());
            }
            let w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            let h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            if data[8..13] != [8, 0, 0, 0, 0] {
                return Err("unsupported IHDR (expected 8-bit grayscale)".to_string());
            }
            size = Some((w, h));
        } else if kind == b"IDAT" {
            idat.extend_from_slice(data);
        } else if kind == b"IEND" {
            saw_end = true;
        }
        pos = end + 4;
    }
    if !saw_end {
        return Err("missing IEND".to_string());
    }
    let (width, height) = size.ok_or_else(|| "missing IHDR".to_string())?;
    if idat.len() < 6
        || idat[0] != 0x78
        || (u32::from(idat[0]) * 256 + u32::from(idat[1])) % 31 != 0
    {
        return Err("bad zlib header".to_string());
    }
    let mut raw: Vec<u8> = Vec::new();
    let mut p = 2usize;
    loop {
        if p + 5 > idat.len() {
            return Err("truncated deflate block".to_string());
        }
        let header = idat[p];
        if (header >> 1) & 3 != 0 {
            return Err("expected a stored deflate block".to_string());
        }
        let len = u16::from_le_bytes([idat[p + 1], idat[p + 2]]);
        let nlen = u16::from_le_bytes([idat[p + 3], idat[p + 4]]);
        if len != !nlen {
            return Err("stored block LEN and NLEN disagree".to_string());
        }
        let start = p + 5;
        let stop = start + usize::from(len);
        if stop + 4 > idat.len() {
            return Err("stored block runs past the data".to_string());
        }
        raw.extend_from_slice(&idat[start..stop]);
        p = stop;
        if header & 1 == 1 {
            break;
        }
    }
    if idat.len() != p + 4 {
        return Err("unexpected bytes after the final block".to_string());
    }
    let adler = u32::from_be_bytes([idat[p], idat[p + 1], idat[p + 2], idat[p + 3]]);
    if adler != adler32(&raw) {
        return Err("bad Adler-32".to_string());
    }
    if raw.len() != (height as usize) * (width as usize + 1) {
        return Err("scanline data has the wrong length".to_string());
    }
    Ok(PngInfo {
        width,
        height,
        raw_len: raw.len(),
    })
}

fn svg_text(seed: u64, entry: &ImageEntry) -> String {
    let mut rng = Rng::derive(seed, &format!("f5-svg-{}", entry.index));
    let (w, h) = (entry.width, entry.height);
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n"
    );
    let background = rng.below(0x0100_0000);
    s.push_str(&format!(
        "  <rect width=\"{w}\" height=\"{h}\" fill=\"#{background:06x}\"/>\n"
    ));
    let shapes = rng.range_inclusive(6, 12);
    for _ in 0..shapes {
        let cx = rng.below(u64::from(w));
        let cy = rng.below(u64::from(h));
        let r = 1 + rng.below(u64::from(w.min(h)) / 4);
        let color = rng.below(0x0100_0000);
        s.push_str(&format!(
            "  <circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"#{color:06x}\"/>\n"
        ));
    }
    s.push_str("</svg>\n");
    s
}

/// Bytes of one F5 file, or `None` when the format cannot be generated yet (JPEG, WebP, AVIF).
pub fn render(seed: u64, entry: &ImageEntry) -> Option<Vec<u8>> {
    match entry.format {
        ImageFormat::Png => {
            let (w, h) = (entry.width, entry.height);
            let stripe = (entry.index as u32 % 7) + 40;
            Some(encode_png_gray(w, h, move |x, y| {
                let base = x * 160 / w + y * 95 / h; // at most 254
                if y % stripe < 2 { 255 } else { base as u8 }
            }))
        }
        ImageFormat::Svg => Some(svg_text(seed, entry).into_bytes()),
        ImageFormat::Jpeg | ImageFormat::Webp | ImageFormat::Avif => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DEFAULT_SEED;

    #[test]
    fn there_are_twenty_images_spanning_200_to_4000_px() {
        let m = manifest(DEFAULT_SEED);
        assert_eq!(m.len(), 20);
        let longest = m.iter().map(|e| e.width.max(e.height)).max().unwrap_or(0);
        let shortest_long = m.iter().map(|e| e.width.max(e.height)).min().unwrap_or(0);
        assert_eq!(longest, 4000);
        assert_eq!(shortest_long, 200);
    }

    #[test]
    fn every_required_format_appears() {
        let m = manifest(DEFAULT_SEED);
        for f in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Webp,
            ImageFormat::Avif,
            ImageFormat::Svg,
        ] {
            assert!(m.iter().any(|e| e.format == f), "missing format {f:?}");
        }
    }

    #[test]
    fn file_names_do_not_depend_on_the_seed() {
        let a: Vec<String> = manifest(1).into_iter().map(|e| e.file_name).collect();
        let b: Vec<String> = manifest(2).into_iter().map(|e| e.file_name).collect();
        assert_eq!(a, b);
        assert_eq!(a, all_file_names());
        assert_eq!(a[0], "f5-01.png");
        assert_eq!(a[19], "f5-20.jpg");
    }

    #[test]
    fn manifest_is_reproducible_and_seed_dependent() {
        assert_eq!(manifest(5), manifest(5));
        assert_ne!(manifest(5), manifest(6));
    }

    #[test]
    fn delays_run_from_50_ms_to_2_seconds() {
        let m = manifest(DEFAULT_SEED);
        let min = m.iter().map(|e| e.delay_ms).min().unwrap_or(0);
        let max = m.iter().map(|e| e.delay_ms).max().unwrap_or(0);
        assert_eq!(min, 50);
        assert_eq!(max, 2000);
        let mut sorted: Vec<u32> = m.iter().map(|e| e.delay_ms).collect();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 20, "each image should have its own delay");
    }

    #[test]
    fn png_images_are_only_used_where_uncompressed_files_stay_small() {
        for e in manifest(DEFAULT_SEED) {
            if e.format == ImageFormat::Png {
                assert!(
                    e.width.max(e.height) <= 1550,
                    "{} is too large for stored PNG",
                    e.file_name
                );
            }
        }
    }

    #[test]
    fn late_provider_reports_sizes_only_after_the_delay() {
        let p = LateSizeProvider::new(DEFAULT_SEED);
        let m = manifest(DEFAULT_SEED);
        for e in &m {
            assert_eq!(p.size_at(e.index, e.delay_ms - 1), None);
            assert_eq!(p.size_at(e.index, e.delay_ms), Some((e.width, e.height)));
        }
        assert_eq!(p.size_at(99, 10_000), None);
        let arrivals = p.arrivals();
        assert_eq!(arrivals.len(), 20);
        assert!(arrivals.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn png_encoder_output_passes_inspection() {
        let bytes = encode_png_gray(37, 11, |x, y| (x * 3 + y) as u8);
        let info = inspect_png(&bytes).expect("valid png");
        assert_eq!((info.width, info.height), (37, 11));
        assert_eq!(info.raw_len, 11 * 38);
    }

    #[test]
    fn png_larger_than_one_stored_block_passes_inspection() {
        // 300 x 300 gives 90,300 bytes of scanlines, which needs two stored blocks.
        let bytes = encode_png_gray(300, 300, |x, y| (x ^ y) as u8);
        let info = inspect_png(&bytes).expect("valid png");
        assert_eq!(info.raw_len, 300 * 301);
    }

    #[test]
    fn inspection_rejects_damage() {
        let mut bytes = encode_png_gray(8, 8, |x, _| x as u8);
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        assert!(inspect_png(&bytes).is_err());
        assert!(inspect_png(&[0u8; 4]).is_err());
    }

    #[test]
    fn generated_formats_render_and_the_rest_report_none() {
        for e in manifest(DEFAULT_SEED) {
            let out = render(DEFAULT_SEED, &e);
            assert_eq!(out.is_some(), e.format.is_generated(), "{}", e.file_name);
            if let (Some(bytes), ImageFormat::Png) = (&out, e.format) {
                let info = inspect_png(bytes).expect("valid png");
                assert_eq!((info.width, info.height), (e.width, e.height));
            }
            if let (Some(bytes), ImageFormat::Svg) = (&out, e.format) {
                let text = String::from_utf8(bytes.clone()).expect("utf-8 svg");
                assert!(text.starts_with("<svg "));
                assert!(text.contains(&format!("width=\"{}\"", e.width)));
                assert!(text.trim_end().ends_with("</svg>"));
            }
        }
    }

    #[test]
    fn rendering_is_reproducible() {
        let m = manifest(DEFAULT_SEED);
        for e in m.iter().filter(|e| e.format.is_generated()).take(4) {
            assert_eq!(render(DEFAULT_SEED, e), render(DEFAULT_SEED, e));
        }
    }
}
