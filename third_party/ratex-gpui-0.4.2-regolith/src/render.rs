//! What the editor shows of a formula. Regolith: the host draws it (see REGOLITH.md), so that a formula in the
//! editor and in a note come from the same code and no font of the computer is looked up.

use gpui::{Hsla, RenderImage};
use std::rc::Rc;
use std::sync::Arc;

/// Logical padding (px) the host leaves around the formula on every side. The view offsets caret and slot
/// geometry by this much.
pub const PAD: f32 = 8.0;

/// A rasterized formula plus its logical (pre-DPR) size in px, padding included.
pub struct Rendered {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

/// Draws LaTeX in display style: source, px per em, device-pixel ratio and color. `None` when it cannot be drawn.
pub type Draw = Rc<dyn Fn(&str, f32, f32, Hsla) -> Option<Rendered>>;
