//! JPEG XL output and decoding (D148). JPEG XL is the only format the app writes for photographs,
//! both lossy and lossless; the ordinary JPEG encoder is gone. JPEG *input* is still decoded by
//! [`crate::photo`], so existing photographs keep opening.
//!
//! With the `jpegxl` feature the calls below use libjxl through `jpegxl-rs`. Without it they return
//! [`MediaError::Unsupported`] rather than silently writing a different format: no file is ever
//! written in a format that was not encoded (D98, D148).

use crate::contract::{MediaError, Raster};

/// The quality that asks libjxl for a lossless encode: distance 0 on its 1-to-100 scale.
pub const LOSSLESS_QUALITY: u8 = 100;

/// Map Regolith's 1-to-100 quality onto libjxl's distance: 100 is lossless, 90 is visually lossless,
/// 1 is the smallest and roughest.
#[cfg_attr(
    not(feature = "jpegxl"),
    allow(
        dead_code,
        reason = "only the vendored encoder uses the quality mapping"
    )
)]
fn distance(quality: u8) -> f32 {
    ((100 - quality.clamp(1, 100)) as f32 / 10.0).clamp(0.0, 15.0)
}

/// Whether `bytes` begin with a bare JPEG XL codestream (`FF 0A`) or an ISO base-media-file container
/// whose second box is `JXL `.
pub fn is_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0x0A]) || (bytes.len() >= 8 && bytes[4..8] == *b"JXL ")
}

/// Encode RGBA pixels as JPEG XL (D148). `quality == 100` is lossless; lower values are lossy, with
/// the same 1-to-100 scale the old JPEG path used. No metadata is carried into the output, so a
/// photograph's location goes away with its EXIF block.
pub fn encode_jpegxl(raster: &Raster, quality: u8) -> Result<Vec<u8>, MediaError> {
    #[cfg(feature = "jpegxl")]
    {
        let distance = distance(quality);
        let lossless = distance == 0.0;
        let mut encoder = jpegxl_rs::encoder_builder()
            .has_alpha(true)
            .lossless(lossless)
            .quality(distance)
            // libjxl rejects a lossless frame unless its original colour profile is kept:
            // "Set uses_original_profile=true for lossless encoding" (lib/jxl/encode.cc).
            .uses_original_profile(lossless)
            .build()
            .map_err(|e| MediaError::Encode(format!("JPEG XL encoder: {e}")))?;
        // `encode` assumes three RGB channels, but a Raster is always RGBA. Give the frame four
        // channels explicitly, or libjxl rejects the buffer ("the encoder API is used in an incorrect way").
        let frame = jpegxl_rs::encode::EncoderFrame::new(&raster.rgba).num_channels(4);
        encoder
            .encode_frame::<u8>(&frame, raster.width, raster.height)
            .map_err(|e| MediaError::Encode(format!("JPEG XL encoding: {e}")))
    }
    #[cfg(not(feature = "jpegxl"))]
    {
        let _ = (raster, quality);
        Err(MediaError::Unsupported(
            "JPEG XL output is not in this build; it needs the jpegxl feature (DECISIONS D98, D148)".into(),
        ))
    }
}

/// The size in the header, without decoding a pixel.
#[cfg(feature = "jpegxl")]
fn declared_size(
    decoder: &mut jpegxl_rs::decode::JxlDecoder<'_, '_>,
    bytes: &[u8],
) -> Result<(u32, u32), MediaError> {
    use jpegxl_rs::decode::{Event, Events};
    let failed = |e| MediaError::Decode(format!("JPEG XL header: {e}"));
    let mut session = decoder.session(Events::BASIC_INFO).map_err(failed)?;
    let mut input = bytes;
    loop {
        match session.process(&mut input).map_err(failed)? {
            Event::BasicInfo(info) => return Ok((info.xsize, info.ysize)),
            Event::NeedMoreInput | Event::Success => {
                return Err(MediaError::Decode("damaged JPEG XL header".into()));
            }
            _ => {}
        }
    }
}

/// Decode JPEG XL bytes to an 8-bit RGBA raster. Used to check lossless round trips and to re-encode
/// an existing `.jxl` in a batch. Without the `jpegxl` feature it says so and writes nothing.
pub fn decode_jpegxl(bytes: &[u8]) -> Result<Raster, MediaError> {
    #[cfg(feature = "jpegxl")]
    {
        let mut decoder = jpegxl_rs::decoder_builder()
            .build()
            .map_err(|e| MediaError::Decode(format!("JPEG XL decoder: {e}")))?;
        // A few bytes can declare a picture that needs all memory (C13): read the size first.
        let (width, height) = declared_size(&mut decoder, bytes)?;
        if u64::from(width) * u64::from(height) > crate::png::MAX_PIXELS {
            return Err(MediaError::Decode(format!(
                "image dimensions {width}x{height} exceed the pixel limit"
            )));
        }
        let (meta, pixels) = decoder
            .decode_with::<u8>(bytes)
            .map_err(|e| MediaError::Decode(format!("JPEG XL decoding: {e}")))?;
        let (w, h) = (meta.width as usize, meta.height as usize);
        let count = (w * h).max(1);
        let channels = pixels.len() / count;
        if w == 0 || h == 0 || !matches!(channels, 3 | 4) {
            return Err(MediaError::Decode("damaged JPEG XL frame".into()));
        }
        let mut rgba = Vec::with_capacity(w * h * 4);
        for pixel in pixels.chunks_exact(channels) {
            rgba.extend_from_slice(&pixel[..3]);
            rgba.push(if channels == 4 { pixel[3] } else { 255 });
        }
        Raster::new(meta.width, meta.height, rgba)
            .ok_or_else(|| MediaError::Decode("damaged JPEG XL frame".into()))
    }
    #[cfg(not(feature = "jpegxl"))]
    {
        let _ = bytes;
        Err(MediaError::Unsupported(
            "JPEG XL decoding is not in this build; it needs the jpegxl feature (DECISIONS D98, D148)".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_need_a_real_jxl_header() {
        assert!(is_jxl(&[0xFF, 0x0A, 0, 0]));
        assert!(is_jxl(&[0, 0, 0, 12, b'J', b'X', b'L', b' ']));
        assert!(!is_jxl(&[0xFF, 0xD8]));
        assert!(!is_jxl(b"JXL "));
    }

    #[cfg(feature = "jpegxl")]
    #[test]
    fn a_header_that_declares_a_huge_picture_is_refused_before_decoding() {
        // A bare codestream: the size header of 2^30 x 2^30 pixels. Bits, lowest first: small = 0,
        // height selector 3 (30 bits), height - 1, ratio 0, width selector 3, width - 1.
        let mut bits: Vec<bool> = vec![false, true, true];
        bits.extend([true; 30]);
        bits.extend([false, false, false, true, true]);
        bits.extend([true; 30]);
        bits.resize(bits.len() + 200, false);
        bits[68] = true; // all other image metadata has its default
        let mut huge = vec![0xFF, 0x0A];
        huge.extend(bits.chunks(8).map(|byte| {
            byte.iter()
                .enumerate()
                .fold(0u8, |sum, (i, bit)| sum | (u8::from(*bit) << i))
        }));
        let error = decode_jpegxl(&huge).expect_err("refused");
        assert!(format!("{error:?}").contains("1073741824x"), "{error:?}");
        let picture = Raster::new(2, 1, vec![9; 8]).expect("raster");
        let small = encode_jpegxl(&picture, LOSSLESS_QUALITY).expect("encoded");
        assert_eq!(decode_jpegxl(&small).expect("decoded").width, 2);
    }

    #[test]
    fn lossless_quality_is_distance_zero() {
        assert_eq!(distance(LOSSLESS_QUALITY), 0.0);
        assert_eq!(distance(90), 1.0);
        assert_eq!(distance(1), 9.9);
    }
}
