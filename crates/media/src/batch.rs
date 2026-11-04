//! Batch conversion and compression (REQ-IMG-2, D88). A run does exactly the steps of its plan, so its
//! results are the plan's dry-run list. Pure: the caller reads the bytes of each file and writes the results.

use std::io::Cursor;

use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, RgbaImage};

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
    Raster::new(width, height, rgba.into_raw()).ok_or_else(|| MediaError::Decode("bad frame".into()))
}

fn decode(bytes: &[u8]) -> Result<Raster, MediaError> {
    match sniff(bytes) {
        Some(RasterFormat::Png) => crate::png::decode(bytes),
        Some(RasterFormat::Jpeg) => decode_jpeg(bytes),
        _ => Err(MediaError::Unsupported("a batch run reads only PNG and JPEG".into())),
    }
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
        other => Err(MediaError::Unsupported(format!("{other:?} output is not built yet"))),
    }
}

/// One step of the batch on the bytes of one file.
fn convert_step(op: &BatchOp, bytes: &[u8]) -> Result<Vec<u8>, MediaError> {
    match *op {
        BatchOp::Convert(target) => encode(&decode(bytes)?, target, CONVERT_QUALITY),
        BatchOp::Compress { quality } => match sniff(bytes) {
            // A JPEG is re-encoded at the new quality with its orientation applied and its metadata gone.
            Some(RasterFormat::Jpeg) => normalize_jpeg(bytes, quality),
            // PNG is lossless: the quality does not apply, the file is simply encoded again.
            Some(RasterFormat::Png) => encode(&decode(bytes)?, RasterFormat::Png, quality),
            _ => Err(MediaError::Unsupported("a batch run reads only PNG and JPEG".into())),
        },
    }
}

/// Runs a plan (REQ-IMG-2). `read` gives a file's bytes, or `None` when it cannot be read. Only the plan's
/// steps are run, in order, so the results are exactly the plan's dry-run list: the same paths, the same
/// new names, and nothing for the files the plan skipped.
pub fn run_batch(plan: &BatchPlan, op: &BatchOp, read: impl Fn(&str) -> Option<Vec<u8>>) -> BatchRun {
    let mut run = BatchRun::default();
    for BatchStep { path, new_path } in &plan.steps {
        let Some(bytes) = read(path) else {
            run.failed.push((path.clone(), "the file could not be read".to_string()));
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
