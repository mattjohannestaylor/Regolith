//! Photographs (REQ-IMG-1, D88, D148): a JPEG is still read here — with its EXIF orientation applied to
//! the pixels — but what the app writes is JPEG XL, never ordinary JPEG. Re-encoding drops the metadata,
//! so the location (GPS) goes with it.
//!
//! The JPEG segments are read here by hand: the orientation is also checked independently of the
//! decoder, and `strip_metadata` removes whole segments before bytes are handed on.

use std::io::Cursor;

use image::codecs::jpeg::JpegDecoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder};

use crate::contract::{MediaError, Raster};
use crate::jxl;

const APP1: u8 = 0xE1;
const APP13: u8 = 0xED;
const SOS: u8 = 0xDA;
const EOI: u8 = 0xD9;

/// One marker segment of a JPEG header: its bytes `start..end`, marker byte included.
struct Segment {
    start: usize,
    end: usize,
    marker: u8,
}

/// The header segments of a JPEG, up to the start of the image data. `None` if the bytes are not JPEG.
fn segments(jpeg: &[u8]) -> Option<Vec<Segment>> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 2;
    while i + 4 <= jpeg.len() {
        if jpeg[i] != 0xFF {
            return None;
        }
        let marker = jpeg[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == SOS || marker == EOI {
            break;
        }
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        if len < 2 || i + 2 + len > jpeg.len() {
            return None;
        }
        out.push(Segment {
            start: i,
            end: i + 2 + len,
            marker,
        });
        i += 2 + len;
    }
    Some(out)
}

/// The TIFF data of the EXIF block, if the JPEG has one.
fn exif_tiff(jpeg: &[u8]) -> Option<&[u8]> {
    segments(jpeg)?
        .into_iter()
        .filter(|s| s.marker == APP1)
        .find_map(|s| jpeg[s.start + 4..s.end].strip_prefix(b"Exif\0\0"))
}

fn tiff_orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = tiff.get(o..o + 2)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = tiff.get(o..o + 4)?;
        Some(if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = u32_at(4)? as usize;
    let count = u16_at(ifd)? as usize;
    for k in 0..count {
        let entry = ifd + 2 + k * 12;
        if u16_at(entry)? == 0x0112 {
            let value = u16_at(entry + 8)?;
            return (1..=8).contains(&value).then_some(value);
        }
    }
    None
}

/// The EXIF orientation of a JPEG, `1` to `8`, or `None` when there is no EXIF block or no orientation tag.
pub fn jpeg_exif_orientation(jpeg: &[u8]) -> Option<u16> {
    tiff_orientation(exif_tiff(jpeg)?)
}

/// The JPEG without its APP1 (EXIF and XMP) and APP13 (IPTC) segments. Those hold the location, the
/// camera and the rest of the metadata, so they are removed; the picture data is untouched.
pub fn strip_metadata(jpeg: &[u8]) -> Option<Vec<u8>> {
    let segs = segments(jpeg)?;
    let mut out = Vec::with_capacity(jpeg.len());
    let mut at = 0;
    for s in segs {
        if s.marker == APP1 || s.marker == APP13 {
            out.extend_from_slice(&jpeg[at..s.start]);
            at = s.end;
        }
    }
    out.extend_from_slice(&jpeg[at..]);
    Some(out)
}

/// Decode a JPEG into an RGBA raster, applying its EXIF orientation. JPEG stays an input format
/// (D148); this is the shared first step of ingest and of a batch run on an existing photograph.
pub fn decode_jpeg_raster(jpeg: &[u8]) -> Result<Raster, MediaError> {
    let mut decoder =
        JpegDecoder::new(Cursor::new(jpeg)).map_err(|e| MediaError::Decode(e.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image =
        DynamicImage::from_decoder(decoder).map_err(|e| MediaError::Decode(e.to_string()))?;
    image.apply_orientation(orientation);
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Raster::new(width, height, rgba.into_raw())
        .ok_or_else(|| MediaError::Decode("bad frame".into()))
}

/// Whether this JPEG carries an EXIF orientation tag, for `Ingested::orientation_applied`.
pub fn jpeg_has_orientation(jpeg: &[u8]) -> bool {
    jpeg_exif_orientation(jpeg).is_some()
}

/// Decode a JPEG, apply its orientation, and write it as JPEG XL at `quality` (1 to 100, where 100 is
/// lossless). The output has no metadata, so the location is gone with it (REQ-IMG-1). D148 removes
/// ordinary JPEG output: there is no longer a JPEG encoder here.
pub fn normalize_photo(jpeg: &[u8], quality: u8) -> Result<Vec<u8>, MediaError> {
    jxl::encode_jpegxl(&decode_jpeg_raster(jpeg)?, quality)
}
