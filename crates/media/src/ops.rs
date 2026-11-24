//! Detection, naming, links, planning and pixel operations (REQ-IMG, REQ-DRAW).

use std::collections::{BTreeSet, HashSet};

use crate::contract::{
    Axis, BatchItem, BatchOp, BatchPlan, BatchStep, ImageClass, IngestOptions, Ingested, LinkStyle,
    MediaError, MediaKind, NameContext, Raster, RasterFormat, Rect, StoragePolicy,
};
use crate::png;

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The text of the root element's start tag, when the document is an SVG.
fn svg_root_tag(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(64 * 1024)];
    let text = String::from_utf8_lossy(head);
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if rest.starts_with("<?") {
            rest = rest[rest.find("?>")? + 2..].trim_start();
        } else if rest.starts_with("<!--") {
            rest = rest[rest.find("-->")? + 3..].trim_start();
        } else if rest.starts_with("<!") {
            rest = rest[rest.find('>')? + 1..].trim_start();
        } else {
            break;
        }
    }
    if !rest.starts_with("<svg")
        || !rest[4..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
    {
        return None;
    }
    // The tag ends at the first `>` outside a quoted attribute value.
    let mut quote: Option<char> = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(rest[..=i].to_string()),
            _ => {}
        }
    }
    Some(rest.to_string())
}

fn is_drawio(root: &str) -> bool {
    let bytes = root.as_bytes();
    let mut from = 0;
    while let Some(i) = root[from..].find("content") {
        let at = from + i;
        from = at + 7;
        if at == 0 || !bytes[at - 1].is_ascii_whitespace() {
            continue;
        }
        let after = root[at + 7..].trim_start();
        let Some(after) = after.strip_prefix('=') else {
            continue;
        };
        let after = after.trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        let Some(end) = after[1..].find(q) else {
            continue;
        };
        if unescape_xml(&after[1..1 + end]).contains("<mxfile") {
            return true;
        }
    }
    false
}

pub(crate) fn detect(file_name: &str, bytes: &[u8]) -> MediaKind {
    let b = bytes;
    let raster = |f| MediaKind::Raster(f);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return raster(RasterFormat::Png);
    }
    if crate::jxl::is_jxl(b) {
        return raster(RasterFormat::JpegXl);
    }
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return raster(RasterFormat::Jpeg);
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return raster(RasterFormat::Gif);
    }
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        return raster(RasterFormat::Tiff);
    }
    if b.len() >= 14 && b.starts_with(b"BM") {
        return raster(RasterFormat::Bmp);
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        return raster(RasterFormat::WebP);
    }
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        let brand = &b[8..12];
        return if brand == b"avif" || brand == b"avis" {
            raster(RasterFormat::Avif)
        } else {
            MediaKind::Unknown
        };
    }
    if b.starts_with(b"%PDF-") {
        return MediaKind::Pdf;
    }
    if let Some(root) = svg_root_tag(b) {
        return if is_drawio(&root) {
            MediaKind::DrawioSvg
        } else {
            MediaKind::Svg
        };
    }
    match ext_of(file_name).as_str() {
        "drawio" => MediaKind::DrawioRaw,
        "pdf" => MediaKind::Pdf,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "opus" => MediaKind::Audio,
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v" => MediaKind::Video,
        _ => MediaKind::Unknown,
    }
}

pub(crate) fn target(width: u32, height: u32, max_long_edge: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max_long_edge || long == 0 {
        return (width, height);
    }
    let scale = |side: u32| -> u32 {
        ((u64::from(side) * u64::from(max_long_edge) + u64::from(long) / 2) / u64::from(long))
            .max(1) as u32
    };
    if width >= height {
        (max_long_edge, scale(height))
    } else {
        (scale(width), max_long_edge)
    }
}

pub(crate) fn classify(raster: &Raster) -> ImageClass {
    let mut colors: HashSet<[u8; 4]> = HashSet::new();
    for p in raster.rgba.as_chunks::<4>().0 {
        colors.insert([p[0], p[1], p[2], p[3]]);
        if colors.len() > 256 {
            return ImageClass::Photo;
        }
    }
    ImageClass::Flat
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

pub(crate) fn expand(template: &str, ctx: &NameContext<'_>) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = &rest[open + 1..open + close];
        let value: Option<String> = match name {
            "note" => Some(sanitize(ctx.note)),
            "note-slug" => Some(slug(ctx.note)),
            "original" => Some(sanitize(ctx.original)),
            "ext" => Some(ctx.ext.to_string()),
            "hash" => Some(ctx.hash.to_string()),
            "hash8" => Some(ctx.hash.chars().take(8).collect()),
            "n" => Some(ctx.n.to_string()),
            "date" => Some((ctx.format_date)("YYYY-MM-DD")),
            other => other.strip_prefix("date:").map(|f| (ctx.format_date)(f)),
        };
        match value {
            Some(v) => out.push_str(&v),
            None => out.push_str(&rest[open..=open + close]),
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn attachment(policy: &StoragePolicy, note_path: &str, file_name: &str) -> String {
    let (dir, stem) = match note_path.rsplit_once('/') {
        Some((d, f)) => (d, f),
        None => ("", note_path),
    };
    let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
    let join = |parts: &[&str]| -> String {
        parts
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("/")
    };
    match policy {
        StoragePolicy::VaultFolder(f) => join(&[f.trim_matches('/'), file_name]),
        StoragePolicy::NextToNote => join(&[dir, file_name]),
        StoragePolicy::PerNoteSubfolder => join(&[dir, stem, file_name]),
        StoragePolicy::NoteSubfolder(s) => join(&[dir, s.trim_matches('/'), file_name]),
    }
}

pub(crate) fn link(style: LinkStyle, target: &str, alt: &str, width: Option<u32>) -> String {
    match style {
        LinkStyle::Wikilink => match width {
            Some(w) => format!("![[{target}|{w}]]"),
            None => format!("![[{target}]]"),
        },
        LinkStyle::Markdown => {
            let encoded = target
                .replace(' ', "%20")
                .replace('(', "%28")
                .replace(')', "%29");
            let text = match width {
                Some(w) => format!("{alt}|{w}"),
                None => alt.to_string(),
            };
            format!("![{text}]({encoded})")
        }
    }
}

fn is_size(part: &str) -> bool {
    let p = part.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match p.split_once('x') {
        Some((a, b)) => digits(a) && digits(b),
        None => digits(p),
    }
}

fn with_width(parts: &mut Vec<String>, width: u32) {
    if parts.last().is_some_and(|p| is_size(p)) && parts.len() > 1 {
        parts.pop();
    }
    parts.push(width.to_string());
}

pub(crate) fn set_width(link: &str, width: u32) -> Option<String> {
    if let Some(inner) = link.strip_prefix("![[").and_then(|l| l.strip_suffix("]]")) {
        let mut parts: Vec<String> = inner.split('|').map(str::to_string).collect();
        with_width(&mut parts, width);
        return Some(format!("![[{}]]", parts.join("|")));
    }
    let body = link.strip_prefix("![")?;
    let close = body.find("](")?;
    let alt = &body[..close];
    let dest = body[close + 2..].strip_suffix(')')?;
    let mut parts: Vec<String> = alt.split('|').map(str::to_string).collect();
    if parts.last().is_some_and(|p| is_size(p)) && parts.len() > 1 {
        parts.pop();
    }
    parts.push(width.to_string());
    let alt_text = if alt.is_empty() {
        format!("|{width}")
    } else {
        parts.join("|")
    };
    Some(format!("![{alt_text}]({dest})"))
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub(crate) fn duplicate<'a>(existing: &'a [(String, String)], hash: &str) -> Option<&'a str> {
    existing
        .iter()
        .find(|(_, h)| h == hash)
        .map(|(p, _)| p.as_str())
}

/// Width and height from a file header, for formats that are not decoded here.
fn header_size(format: RasterFormat, b: &[u8]) -> Option<(u32, u32)> {
    match format {
        RasterFormat::Png => png::header_size(b),
        RasterFormat::Gif if b.len() >= 10 => Some((
            u32::from(u16::from_le_bytes([b[6], b[7]])),
            u32::from(u16::from_le_bytes([b[8], b[9]])),
        )),
        RasterFormat::Bmp if b.len() >= 26 => Some((
            u32::from_le_bytes([b[18], b[19], b[20], b[21]]),
            i32::from_le_bytes([b[22], b[23], b[24], b[25]]).unsigned_abs(),
        )),
        RasterFormat::Jpeg => {
            let mut i = 2;
            while i + 9 < b.len() {
                if b[i] != 0xFF {
                    i += 1;
                    continue;
                }
                let marker = b[i + 1];
                if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    return Some((
                        u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]])),
                        u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]])),
                    ));
                }
                if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                    i += 2;
                } else {
                    i += 2 + usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
                }
            }
            None
        }
        RasterFormat::WebP if b.len() >= 30 => match &b[12..16] {
            b"VP8 " => Some((
                u32::from(u16::from_le_bytes([b[26], b[27]]) & 0x3FFF),
                u32::from(u16::from_le_bytes([b[28], b[29]]) & 0x3FFF),
            )),
            b"VP8L" => {
                let v = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
                Some(((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1))
            }
            b"VP8X" => Some((
                (u32::from_le_bytes([b[24], b[25], b[26], 0])) + 1,
                (u32::from_le_bytes([b[27], b[28], b[29], 0])) + 1,
            )),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn ingest(bytes: &[u8], options: &IngestOptions) -> Result<Ingested, MediaError> {
    let kind = detect("", bytes);
    let hash = hash(bytes);
    match kind {
        MediaKind::Svg | MediaKind::DrawioSvg => Ok(Ingested {
            kind,
            bytes: bytes.to_vec(),
            width: 0,
            height: 0,
            format: None,
            hash,
            resized: false,
            stripped_location: false,
            orientation_applied: false,
        }),
        MediaKind::Raster(RasterFormat::Png) => {
            let raster = png::decode(bytes)?;
            let (tw, th) = target(raster.width, raster.height, options.max_long_edge);
            let resized = (tw, th) != (raster.width, raster.height);
            if !resized {
                return Ok(Ingested {
                    kind,
                    bytes: bytes.to_vec(),
                    width: raster.width,
                    height: raster.height,
                    format: Some(RasterFormat::Png),
                    hash,
                    resized: false,
                    stripped_location: false,
                    orientation_applied: false,
                });
            }
            // Flat images stay lossless; there is no lossy encoder yet, so photographs do too `[A]`.
            let small = resize(&raster, tw, th);
            Ok(Ingested {
                kind,
                bytes: png::encode(&small),
                width: tw,
                height: th,
                format: Some(RasterFormat::Png),
                hash,
                resized: true,
                stripped_location: false,
                orientation_applied: false,
            })
        }
        MediaKind::Raster(RasterFormat::Jpeg) => {
            // D148: a photograph is read as JPEG but written as JPEG XL, at the configured quality.
            // Re-encoding also applies the EXIF orientation and drops the location metadata.
            let raster = crate::photo::decode_jpeg_raster(bytes)?;
            let (tw, th) = target(raster.width, raster.height, options.max_long_edge);
            let resized = (tw, th) != (raster.width, raster.height);
            let small = if resized {
                resize(&raster, tw, th)
            } else {
                raster
            };
            Ok(Ingested {
                kind,
                bytes: crate::jxl::encode_jpegxl(&small, options.lossy_quality)?,
                width: tw,
                height: th,
                format: Some(RasterFormat::JpegXl),
                hash,
                resized,
                stripped_location: true,
                orientation_applied: crate::photo::jpeg_has_orientation(bytes),
            })
        }
        MediaKind::Raster(RasterFormat::JpegXl) => {
            // Already the output format: keep the bytes when no resize is needed, and re-encode
            // losslessly when it is.
            let raster = crate::jxl::decode_jpegxl(bytes)?;
            let (tw, th) = target(raster.width, raster.height, options.max_long_edge);
            let resized = (tw, th) != (raster.width, raster.height);
            let out = if resized {
                crate::jxl::encode_jpegxl(&resize(&raster, tw, th), crate::jxl::LOSSLESS_QUALITY)?
            } else {
                bytes.to_vec()
            };
            Ok(Ingested {
                kind,
                bytes: out,
                width: tw,
                height: th,
                format: Some(RasterFormat::JpegXl),
                hash,
                resized,
                stripped_location: false,
                orientation_applied: false,
            })
        }
        MediaKind::Raster(
            format @ (RasterFormat::Gif | RasterFormat::Bmp | RasterFormat::WebP),
        ) => {
            // No decoder for these in the ingest path: the bytes are kept as they are and the size is
            // read from the header. They are not photographs the app writes.
            let (width, height) = header_size(format, bytes)
                .ok_or_else(|| MediaError::Decode("damaged image header".to_string()))?;
            Ok(Ingested {
                kind,
                bytes: bytes.to_vec(),
                width,
                height,
                format: Some(format),
                hash,
                resized: false,
                stripped_location: false,
                orientation_applied: false,
            })
        }
        MediaKind::Raster(other) => Err(MediaError::Unsupported(format!(
            "{} images are not supported yet",
            other.extension()
        ))),
        _ => Err(MediaError::Unsupported(
            "this kind of file is not an image".to_string(),
        )),
    }
}

pub(crate) fn plan(items: &[BatchItem], existing: &[String], op: &BatchOp) -> BatchPlan {
    let mut taken: BTreeSet<String> = existing.iter().cloned().collect();
    let mut plan = BatchPlan::default();
    for item in items {
        let path = item.path.as_str();
        let ext = ext_of(path);
        let format = match ext.as_str() {
            "png" => Some(RasterFormat::Png),
            "jpg" | "jpeg" => Some(RasterFormat::Jpeg),
            "webp" => Some(RasterFormat::WebP),
            "gif" => Some(RasterFormat::Gif),
            "tif" | "tiff" => Some(RasterFormat::Tiff),
            "bmp" => Some(RasterFormat::Bmp),
            "avif" => Some(RasterFormat::Avif),
            _ => None,
        };
        let Some(format) = format else {
            let reason = if ext == "svg" {
                "SVG is a vector image"
            } else {
                "not an image"
            };
            plan.skipped.push((path.to_string(), reason.to_string()));
            continue;
        };
        match op {
            BatchOp::Compress { .. } => {
                // D148: a photograph is compressed into JPEG XL, so its name has to change with the
                // bytes. A file that is already JPEG XL keeps its name; other lossless formats are
                // re-encoded in place.
                let new_path = if matches!(format, RasterFormat::Jpeg) {
                    let stem = &path[..path.len() - ext.len() - 1];
                    let mut candidate = format!("{stem}.jxl");
                    let mut n = 1;
                    while taken.contains(&candidate) {
                        candidate = format!("{stem}-{n}.jxl");
                        n += 1;
                    }
                    taken.insert(candidate.clone());
                    Some(candidate)
                } else {
                    None
                };
                plan.steps.push(BatchStep {
                    path: path.to_string(),
                    new_path,
                })
            }
            BatchOp::Convert(target) if *target == format => plan
                .skipped
                .push((path.to_string(), format!("already {}", target.extension()))),
            BatchOp::Convert(target) => {
                let stem = &path[..path.len() - ext.len() - 1];
                let mut candidate = format!("{stem}.{}", target.extension());
                let mut n = 1;
                while taken.contains(&candidate) {
                    candidate = format!("{stem}-{n}.{}", target.extension());
                    n += 1;
                }
                taken.insert(candidate.clone());
                plan.steps.push(BatchStep {
                    path: path.to_string(),
                    new_path: Some(candidate),
                });
            }
        }
    }
    plan
}

pub(crate) fn crop(raster: &Raster, rect: Rect) -> Result<Raster, MediaError> {
    let in_x = u64::from(rect.x) + u64::from(rect.width) <= u64::from(raster.width);
    let in_y = u64::from(rect.y) + u64::from(rect.height) <= u64::from(raster.height);
    if rect.width == 0 || rect.height == 0 || !in_x || !in_y {
        return Err(MediaError::OutOfBounds);
    }
    Ok(Raster::from_fn(rect.width, rect.height, |x, y| {
        raster.pixel(rect.x + x, rect.y + y)
    }))
}

pub(crate) fn rotate(raster: &Raster, quarter_turns: u32) -> Raster {
    let (w, h) = (raster.width, raster.height);
    match quarter_turns % 4 {
        0 => raster.clone(),
        1 => Raster::from_fn(h, w, |x, y| raster.pixel(y, h - 1 - x)),
        2 => Raster::from_fn(w, h, |x, y| raster.pixel(w - 1 - x, h - 1 - y)),
        _ => Raster::from_fn(h, w, |x, y| raster.pixel(w - 1 - y, x)),
    }
}

pub(crate) fn flip(raster: &Raster, axis: Axis) -> Raster {
    let (w, h) = (raster.width, raster.height);
    match axis {
        Axis::Horizontal => Raster::from_fn(w, h, |x, y| raster.pixel(w - 1 - x, y)),
        Axis::Vertical => Raster::from_fn(w, h, |x, y| raster.pixel(x, h - 1 - y)),
    }
}

/// Resize by averaging the source pixels under each target pixel.
pub(crate) fn resize(raster: &Raster, width: u32, height: u32) -> Raster {
    let (dw, dh) = (width.max(1), height.max(1));
    let (sw, sh) = (u64::from(raster.width), u64::from(raster.height));
    Raster::from_fn(dw, dh, |x, y| {
        let x0 = (u64::from(x) * sw / u64::from(dw)).min(sw - 1);
        let x1 = ((u64::from(x) + 1) * sw)
            .div_ceil(u64::from(dw))
            .clamp(x0 + 1, sw);
        let y0 = (u64::from(y) * sh / u64::from(dh)).min(sh - 1);
        let y1 = ((u64::from(y) + 1) * sh)
            .div_ceil(u64::from(dh))
            .clamp(y0 + 1, sh);
        let mut sum = [0u64; 4];
        let mut n = 0u64;
        for yy in y0..y1 {
            for xx in x0..x1 {
                let p = raster.pixel(xx as u32, yy as u32);
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += u64::from(v);
                }
                n += 1;
            }
        }
        [
            ((sum[0] + n / 2) / n) as u8,
            ((sum[1] + n / 2) / n) as u8,
            ((sum[2] + n / 2) / n) as u8,
            ((sum[3] + n / 2) / n) as u8,
        ]
    })
}

pub(crate) fn fixed_aspect(width: u32, height: u32, rw: u32, rh: u32) -> Rect {
    if rw == 0 || rh == 0 {
        return Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
    }
    let (w, h) = (u64::from(width), u64::from(height));
    let (cw, ch) = if w * u64::from(rh) >= h * u64::from(rw) {
        (h * u64::from(rw) / u64::from(rh), h)
    } else {
        (w, w * u64::from(rh) / u64::from(rw))
    };
    Rect {
        x: ((w - cw) / 2) as u32,
        y: ((h - ch) / 2) as u32,
        width: cw as u32,
        height: ch as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_slugs() {
        assert_eq!(target(4000, 3000, 2560), (2560, 1920));
        assert_eq!(target(5000, 1, 2560), (2560, 1));
        assert_eq!(slug("  Hello, World!! 2026 "), "hello-world-2026");
    }

    #[test]
    fn width_goes_into_link_text() {
        assert_eq!(
            set_width("![[a.webp|my alt]]", 300).as_deref(),
            Some("![[a.webp|my alt|300]]")
        );
        assert_eq!(
            set_width("![](p.png)", 300).as_deref(),
            Some("![|300](p.png)")
        );
        assert_eq!(set_width("[x](y.png)", 300), None);
    }

    #[test]
    fn aspect_rectangles_are_centred() {
        assert_eq!(
            fixed_aspect(1000, 600, 1, 1),
            Rect {
                x: 200,
                y: 0,
                width: 600,
                height: 600
            }
        );
    }
}
