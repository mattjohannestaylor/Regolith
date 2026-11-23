//! Batch conversion and compression (REQ-IMG-2, D88). A run does exactly the steps of its plan, so its
//! results are the plan's dry-run list. Pure: the caller reads the bytes of each file and writes the results.

use std::io::Cursor;

use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, RgbaImage};

use crate::contract::{BatchOp, BatchPlan, BatchStep, MediaError, Raster, RasterFormat};
use crate::photo::normalize_jpeg;

/// The JPEG quality used when a batch converts to JPEG `[A]`.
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
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(RasterFormat::WebP)
    } else {
        None
    }
}

/// A JPEG as pixels, with its EXIF orientation applied, the same way `normalize_jpeg` reads it.
fn decode_jpeg(bytes: &[u8]) -> Result<Raster, MediaError> {
    let mut decoder =
        JpegDecoder::new(Cursor::new(bytes)).map_err(|e| MediaError::Decode(e.to_string()))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image =
        DynamicImage::from_decoder(decoder).map_err(|e| MediaError::Decode(e.to_string()))?;
    image.apply_orientation(orientation);
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Raster::new(width, height, rgba.into_raw())
        .ok_or_else(|| MediaError::Decode("bad frame".into()))
}

/// A WebP (lossless or lossy, as the `image` crate reads it) as pixels.
fn decode_webp(bytes: &[u8]) -> Result<Raster, MediaError> {
    let decoder =
        WebPDecoder::new(Cursor::new(bytes)).map_err(|e| MediaError::Decode(e.to_string()))?;
    let image =
        DynamicImage::from_decoder(decoder).map_err(|e| MediaError::Decode(e.to_string()))?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Raster::new(width, height, rgba.into_raw())
        .ok_or_else(|| MediaError::Decode("bad frame".into()))
}

fn decode(bytes: &[u8]) -> Result<Raster, MediaError> {
    match sniff(bytes) {
        Some(RasterFormat::Png) => crate::png::decode(bytes),
        Some(RasterFormat::Jpeg) => decode_jpeg(bytes),
        Some(RasterFormat::WebP) => decode_webp(bytes),
        _ => Err(MediaError::Unsupported(
            "a batch run reads only PNG, JPEG and WebP".into(),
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

fn encode_jpeg(raster: &Raster, quality: u8) -> Result<Vec<u8>, MediaError> {
    let rgba = RgbaImage::from_raw(raster.width, raster.height, raster.rgba.clone())
        .ok_or_else(|| MediaError::Encode("bad pixel buffer".into()))?;
    // JPEG has no alpha; transparent pixels come out as their colour, not as a background.
    let rgb = DynamicImage::ImageRgba8(rgba).to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .map_err(|e| MediaError::Encode(e.to_string()))?;
    Ok(out)
}

fn encode(raster: &Raster, target: RasterFormat, quality: u8) -> Result<Vec<u8>, MediaError> {
    match target {
        RasterFormat::Png => Ok(crate::png::encode(raster)),
        RasterFormat::Jpeg => encode_jpeg(raster, quality),
        RasterFormat::WebP => encode_webp_lossless(raster),
        RasterFormat::JpegXl => encode_jpegxl(raster, quality),
        other => Err(MediaError::Unsupported(format!(
            "{other:?} output is not built yet"
        ))),
    }
}

/// JPEG XL, the conversion target that is smaller than JPEG at the same visual quality (D98). With the `jpegxl`
/// feature it encodes with libjxl through `jpegxl-rs`. Without it, a conversion to JPEG XL says so and writes nothing,
/// so no file is ever written in a format that was not encoded.
#[cfg(feature = "jpegxl")]
fn encode_jpegxl(raster: &Raster, quality: u8) -> Result<Vec<u8>, MediaError> {
    // libjxl measures quality as a distance: 0 is lossless, 1 is visually lossless, and larger is smaller and rougher.
    // The 1-100 quality maps onto it with the same scale the JPEG path uses, so 90 is near visually lossless.
    let distance = ((100.0 - f32::from(quality.clamp(1, 100))) / 10.0).clamp(0.0, 15.0);
    let mut encoder = jpegxl_rs::encoder_builder()
        .has_alpha(true)
        .lossless(distance == 0.0)
        .quality(distance)
        .build()
        .map_err(|e| MediaError::Encode(format!("JPEG XL encoder: {e}")))?;
    // `encode` assumes three RGB channels, but a Raster is always RGBA. Give the frame four channels
    // explicitly, or libjxl rejects the buffer ("the encoder API is used in an incorrect way").
    let frame = jpegxl_rs::encode::EncoderFrame::new(&raster.rgba).num_channels(4);
    let encoded = encoder
        .encode_frame::<u8>(&frame, raster.width, raster.height)
        .map_err(|e| MediaError::Encode(format!("JPEG XL encoding: {e}")))?;
    Ok(encoded)
}

#[cfg(not(feature = "jpegxl"))]
fn encode_jpegxl(_raster: &Raster, _quality: u8) -> Result<Vec<u8>, MediaError> {
    Err(MediaError::Unsupported(
        "JPEG XL output is not in this build; it needs the jpegxl feature (DECISIONS D98)".into(),
    ))
}

/// One step of the batch on the bytes of one file.
fn convert_step(op: &BatchOp, bytes: &[u8]) -> Result<Vec<u8>, MediaError> {
    match *op {
        BatchOp::Convert(target) => encode(&decode(bytes)?, target, CONVERT_QUALITY),
        BatchOp::Compress { quality } => match sniff(bytes) {
            // A JPEG is re-encoded at the new quality with its orientation applied and its metadata gone.
            Some(RasterFormat::Jpeg) => normalize_jpeg(bytes, quality),
            // PNG is lossless: the quality does not apply, the file is simply encoded again.
            // PNG and WebP here are lossless too: the quality does not apply, the file is encoded again.
            Some(RasterFormat::Png) => encode(&decode(bytes)?, RasterFormat::Png, quality),
            Some(RasterFormat::WebP) => encode(&decode(bytes)?, RasterFormat::WebP, quality),
            _ => Err(MediaError::Unsupported(
                "a batch run reads only PNG, JPEG and WebP".into(),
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
    fn jpeg_xl_has_its_extension() {
        assert_eq!(RasterFormat::JpegXl.extension(), "jxl");
    }
}
