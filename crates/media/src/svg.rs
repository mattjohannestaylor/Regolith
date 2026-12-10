//! SVG rasterisation (REQ-DRAW-1, D88): resvg draws an SVG at the size asked for, into straight RGBA
//! pixels. The drawing is scaled to fill the frame; the caller picks the frame from the drawing's own
//! size when the aspect ratio must be kept.

use crate::contract::{MediaError, Raster};

/// Draws `svg` into a `width` by `height` raster. Returns `OutOfBounds` for an empty frame and `Decode`
/// when the bytes are not an SVG that resvg can read.
pub fn rasterize_svg(svg: &[u8], width: u32, height: u32) -> Result<Raster, MediaError> {
    if width == 0 || height == 0 {
        return Err(MediaError::OutOfBounds);
    }
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default())
        .map_err(|e| MediaError::Decode(e.to_string()))?;
    let size = tree.size();
    // usvg's Size is always positive and finite, but a vanishingly small size can still overflow
    // the scale to infinity; refuse that instead of handing an infinite transform to the renderer.
    let scale_x = width as f32 / size.width();
    let scale_y = height as f32 / size.height();
    if !scale_x.is_finite() || !scale_y.is_finite() {
        return Err(MediaError::Decode("the SVG size is out of range".into()));
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or(MediaError::OutOfBounds)?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale_x, scale_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Raster::new(width, height, demultiply(pixmap.data()))
        .ok_or_else(|| MediaError::Decode("bad frame".into()))
}

/// resvg draws premultiplied pixels; the rest of the pipeline wants straight alpha.
fn demultiply(premultiplied: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(premultiplied.len());
    for px in premultiplied.as_chunks::<4>().0 {
        let a = px[3] as u32;
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for &c in &px[..3] {
            out.push(((c as u32 * 255 + a / 2) / a).min(255) as u8);
        }
        out.push(px[3]);
    }
    out
}
