//! The picture a diagram is shown as (REQ-DGM-1, D31, D57).
//!
//! A diagram is kept as SVG (vector content). When it is shown, its SVG is rasterized in memory at the size it is
//! shown at, and the picture is dropped when it leaves the view. Nothing is written to disk: no bitmap cache of a
//! diagram exists (REQ-DGM-1). D57 allows a bitmap in memory while it is on screen.

use regolith_markdown_media::{Raster, rasterize_svg};

use crate::contract::Rendered;

/// The largest side a picture is made at, in pixels. A larger request is refused rather than allocated. `[A]`.
pub const MAX_SIDE: f32 = 8192.0;

/// The pixel size of a picture of `rendered` at `scale` (1.0 is the diagram's own size): each side times the
/// scale, rounded up, at least one pixel. `None` for a scale that is not positive and finite, a diagram with no
/// size, or a picture too large to make.
pub fn display_size(rendered: &Rendered, scale: f32) -> Option<(u32, u32)> {
    if !scale.is_finite()
        || scale <= 0.0
        || rendered.width.is_nan()
        || rendered.width <= 0.0
        || rendered.height.is_nan()
        || rendered.height <= 0.0
    {
        return None;
    }
    let w = (rendered.width * scale).ceil();
    let h = (rendered.height * scale).ceil();
    if w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    Some((w.max(1.0) as u32, h.max(1.0) as u32))
}

/// Rasterize a diagram at `scale`, in memory. The caller keeps the picture while it is on screen and drops it
/// after.
pub fn rasterize_for_display(rendered: &Rendered, scale: f32) -> Result<Raster, String> {
    let (w, h) = display_size(rendered, scale)
        .ok_or_else(|| "the diagram has no usable size at this scale".to_string())?;
    rasterize_svg(rendered.svg.as_bytes(), w, h)
        .map_err(|e| format!("the diagram did not rasterize: {e:?}"))
}
