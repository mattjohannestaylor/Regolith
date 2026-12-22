//! Batch conversion and compression (REQ-IMG-2, D88). A run does exactly the steps of its plan, so its
//! results are the plan's dry-run list. Pure: the caller reads the bytes of each file and writes the results.

use std::io::Cursor;

use image::ExtendedColorType;
use image::codecs::webp::{WebPDecoder, WebPEncoder};

use crate::contract::{BatchOp, BatchPlan, BatchStep, MediaError, Raster, RasterFormat};
use crate::jxl;
use crate::photo::{decode_jpeg_raster, normalize_photo};

/// The quality used when a batch converts a photograph `[A]`. On JPEG XL's distance scale 90 is
/// visually lossless (D148).
const CONVERT_QUALITY: u8 = 90;

/// What one step produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchOutput {
    /// The file that was read.
    pub path: String,
    /// The path to write to: the step's new path, or the same path when the name does not change.
    pub write_to: String,
    /// The encoded file.
    pub bytes: Vec<u8>,
}

/// The result of a run: what was produced, and the steps that failed with the reason.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BatchRun {
    /// Produced, in the plan's order.
    pub done: Vec<BatchOutput>,
    /// Failed: the path and the reason.
    pub failed: Vec<(String, String)>,
}

/// The format of the bytes, from their first bytes. `None` for anything a batch cannot read.
fn sniff(bytes: &[u8]) -> Option<RasterFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(RasterFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        Some(RasterFormat::Jpeg)
    } else if jxl::is_jxl(bytes) {
        Some(RasterFormat::JpegXl)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(RasterFormat::WebP)
    } else {
        None
    }
}

/// A WebP (lossless or lossy, as the `image` crate reads it) as pixels. Crate-visible so the
/// thumbnail producer can dispatch to it beside the other decoders (REQ-IMG-5).
pub(crate) fn decode_webp(bytes: &[u8]) -> Result<Raster, MediaError> {
    let decoder =
        WebPDecoder::new(Cursor::new(bytes)).map_err(|e| MediaError::Decode(e.to_string()))?;
    let image = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Raster::new(width, height, rgba.into_raw())
        .ok_or_else(|| MediaError::Decode("bad frame".into()))
}

fn decode(bytes: &[u8]) -> Result<Raster, MediaError> {
    match sniff(bytes) {
        Some(RasterFormat::Png) => crate::png::decode(bytes),
        Some(RasterFormat::Jpeg) => decode_jpeg_raster(bytes),
        Some(RasterFormat::WebP) => decode_webp(bytes),
        Some(RasterFormat::JpegXl) => jxl::decode_jpegxl(bytes),
        _ => Err(MediaError::Unsupported(
            "a batch run reads only PNG, JPEG, WebP and JPEG XL".into(),
        )),
    }
}

/// Lossless WebP (VP8L). The `image` crate's encoder has no lossy mode (D89), so the quality does not apply.
fn encode_webp_lossless(raster: &Raster) -> Result<Vec<u8>, MediaError> {
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .encode(
            &raster.rgba,
            raster.width,
            raster.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| MediaError::Encode(e.to_string()))?;
    Ok(out)
}

fn encode(raster: &Raster, target: RasterFormat, quality: u8) -> Result<Vec<u8>, MediaError> {
    match target {
        RasterFormat::Png => Ok(crate::png::encode(raster)),
        // D148: ordinary JPEG output is removed. The bytes of an existing JPEG still decode above.
        RasterFormat::Jpeg => Err(MediaError::Unsupported(
            "JPEG output was removed by D148; use JPEG XL instead".into(),
        )),
        RasterFormat::WebP => encode_webp_lossless(raster),
        RasterFormat::JpegXl => jxl::encode_jpegxl(raster, quality),
        other => Err(MediaError::Unsupported(format!(
            "{other:?} output is not built yet"
        ))),
    }
}

/// A PNG, JPEG, WebP or JPEG XL file as pixels, by its content and not its name.
pub fn decode_picture(bytes: &[u8]) -> Result<Raster, MediaError> {
    match sniff(bytes) {
        Some(_) => decode(bytes),
        None => Err(MediaError::Unsupported(
            "only PNG, JPEG, WebP and JPEG XL pictures can be edited".into(),
        )),
    }
}

/// `raster` in the format of `original`, so a file replaced under its old name still holds what the name says.
/// JPEG is refused: it is not written at all (D148).
pub fn encode_like(original: &[u8], raster: &Raster) -> Result<Vec<u8>, MediaError> {
    match sniff(original) {
        Some(RasterFormat::Jpeg) => Err(MediaError::Unsupported(
            "JPEG files are not written; save a copy instead".into(),
        )),
        Some(format) => encode(raster, format, CONVERT_QUALITY),
        None => Err(MediaError::Unsupported(
            "the file is no longer a picture".into(),
        )),
    }
}

/// One step of the batch on the bytes of one file.
fn convert_step(op: &BatchOp, bytes: &[u8]) -> Result<Vec<u8>, MediaError> {
    match *op {
        BatchOp::Convert(target) => encode(&decode(bytes)?, target, CONVERT_QUALITY),
        BatchOp::Compress { quality } => match sniff(bytes) {
            // D148: a photograph is re-encoded to JPEG XL at the new quality, with its orientation
            // applied and its metadata gone. The plan renames the file to `.jxl` so the name is honest.
            Some(RasterFormat::Jpeg) => normalize_photo(bytes, quality),
            Some(RasterFormat::JpegXl) => jxl::encode_jpegxl(&jxl::decode_jpegxl(bytes)?, quality),
            // PNG and WebP here are lossless: the quality does not apply, the file is encoded again.
            Some(RasterFormat::Png) => encode(&decode(bytes)?, RasterFormat::Png, quality),
            Some(RasterFormat::WebP) => encode(&decode(bytes)?, RasterFormat::WebP, quality),
            _ => Err(MediaError::Unsupported(
                "a batch run reads only PNG, JPEG, WebP and JPEG XL".into(),
            )),
        },
    }
}

/// Runs a plan (REQ-IMG-2). `read` gives a file's bytes, or `None` when it cannot be read. Only the plan's
/// steps are run, in order, so the results are exactly the plan's dry-run list: the same paths, the same
/// new names, and nothing for the files the plan skipped.
pub fn run_batch(
    plan: &BatchPlan,
    op: &BatchOp,
    read: impl Fn(&str) -> Option<Vec<u8>>,
) -> BatchRun {
    let mut run = BatchRun::default();
    for BatchStep { path, new_path } in &plan.steps {
        let Some(bytes) = read(path) else {
            run.failed
                .push((path.clone(), "the file could not be read".to_string()));
            continue;
        };
        match convert_step(op, &bytes) {
            Ok(out) => run.done.push(BatchOutput {
                path: path.clone(),
                write_to: new_path.clone().unwrap_or_else(|| path.clone()),
                bytes: out,
            }),
            Err(e) => run.failed.push((path.clone(), format!("{e:?}"))),
        }
    }
    run
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(feature = "jpegxl"))]
    fn jpeg_xl_output_is_refused_without_the_jpegxl_feature() {
        // D98: no file is written in a format that was not encoded, so the conversion says why it stopped.
        let raster = Raster {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        };
        assert!(matches!(
            encode(&raster, RasterFormat::JpegXl, 90),
            Err(MediaError::Unsupported(_))
        ));
    }

    #[test]
    #[cfg(feature = "jpegxl")]
    fn jpeg_xl_output_is_a_jpeg_xl_codestream_or_container() {
        // A bare codestream starts with FF 0A; the ISO container starts with its signature box.
        let raster = Raster {
            width: 2,
            height: 2,
            rgba: [255, 0, 0, 255].repeat(4),
        };
        let bytes = encode(&raster, RasterFormat::JpegXl, 90).expect("encodes");
        let codestream = bytes.starts_with(&[0xFF, 0x0A]);
        let container = bytes.starts_with(&[0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ']);
        assert!(codestream || container, "not a JPEG XL file");
    }

    #[test]
    fn a_replaced_picture_keeps_its_format() {
        let raster = Raster {
            width: 1,
            height: 1,
            rgba: vec![9, 8, 7, 255],
        };
        for original in [
            crate::png::encode(&raster),
            encode_webp_lossless(&raster).expect("encodes"),
        ] {
            let out = encode_like(&original, &raster).expect("encodes");
            assert_eq!(sniff(&out), sniff(&original));
            assert_eq!(decode_picture(&out).expect("decodes").rgba, raster.rgba);
        }
        assert!(encode_like(&[0xFF, 0xD8, 0xFF], &raster).is_err());
        assert!(encode_like(b"text", &raster).is_err());
        assert!(decode_picture(b"text").is_err());
    }

    #[test]
    fn jpeg_xl_has_its_extension() {
        assert_eq!(RasterFormat::JpegXl.extension(), "jxl");
    }

    #[test]
    fn jpeg_output_is_refused_even_with_the_feature_on() {
        // D148: the JPEG encoder is gone, so asking for JPEG output is a clear error rather than a
        // silent fall-back. JPEG input still decodes (see decode_jpeg_raster).
        let raster = Raster {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        };
        assert!(matches!(
            encode(&raster, RasterFormat::Jpeg, 90),
            Err(MediaError::Unsupported(_))
        ));
    }
}
