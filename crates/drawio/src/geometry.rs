//! Geometry helpers: affine transforms, resize handles, marquee and connection points.
//!
//! All functions return finite values and clamp/refuse invalid sizes; raw XML text is never
//! rewritten by geometry reads.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use crate::model::{Point, Rect};
use crate::shape::{ShapeKind, perimeter_point, port_point};

/// A 2D affine transform matching SVG's matrix(a b c d e f).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub fn identity() -> Self {
        Affine {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    pub fn translate(x: f64, y: f64) -> Self {
        Affine {
            e: x,
            f: y,
            ..Affine::identity()
        }
    }

    pub fn rotate(degrees: f64) -> Self {
        let radians = degrees.to_radians();
        let (sin, cos) = radians.sin_cos();
        Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    pub fn scale(sx: f64, sy: f64) -> Self {
        Affine {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `self` followed by `other`.
    pub fn then(&self, other: &Affine) -> Affine {
        Affine {
            a: other.a * self.a + other.c * self.b,
            b: other.b * self.a + other.d * self.b,
            c: other.a * self.c + other.c * self.d,
            d: other.b * self.c + other.d * self.d,
            e: other.a * self.e + other.c * self.f + other.e,
            f: other.b * self.e + other.d * self.f + other.f,
        }
    }

    pub fn apply(&self, point: Point) -> Point {
        (
            self.a * point.0 + self.c * point.1 + self.e,
            self.b * point.0 + self.d * point.1 + self.f,
        )
    }

    /// Rotation about a pivot plus optional horizontal/vertical flip.
    pub fn around(rotation: f64, flip_h: bool, flip_v: bool, pivot: Point) -> Self {
        Affine::translate(-pivot.0, -pivot.1)
            .then(&Affine::rotate(rotation))
            .then(&Affine::scale(
                if flip_h { -1.0 } else { 1.0 },
                if flip_v { -1.0 } else { 1.0 },
            ))
            .then(&Affine::translate(pivot.0, pivot.1))
    }
}

/// The eight resize handles of a selection box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl ResizeHandle {
    pub fn point(self, rect: Rect, size: f64) -> Point {
        let half = size / 2.0;
        match self {
            ResizeHandle::TopLeft => (rect.x - half, rect.y - half),
            ResizeHandle::Top => (rect.x + rect.width / 2.0, rect.y - half),
            ResizeHandle::TopRight => (rect.right() + half, rect.y - half),
            ResizeHandle::Right => (rect.right() + half, rect.y + rect.height / 2.0),
            ResizeHandle::BottomRight => (rect.right() + half, rect.bottom() + half),
            ResizeHandle::Bottom => (rect.x + rect.width / 2.0, rect.bottom() + half),
            ResizeHandle::BottomLeft => (rect.x - half, rect.bottom() + half),
            ResizeHandle::Left => (rect.x - half, rect.y + rect.height / 2.0),
        }
    }

    pub fn hit(self, rect: Rect, point: Point, size: f64) -> bool {
        let center = self.point(rect, size);
        (center.0 - point.0).abs() <= size && (center.1 - point.1).abs() <= size
    }
}

/// Find the resize handle at `point`, if any.
pub fn hit_resize_handle(rect: Rect, point: Point, size: f64) -> Option<ResizeHandle> {
    [
        ResizeHandle::TopLeft,
        ResizeHandle::Top,
        ResizeHandle::TopRight,
        ResizeHandle::Right,
        ResizeHandle::BottomRight,
        ResizeHandle::Bottom,
        ResizeHandle::BottomLeft,
        ResizeHandle::Left,
    ]
    .into_iter()
    .find(|handle| handle.hit(rect, point, size))
}

/// Resize a rectangle by dragging one handle, refusing sizes below `min_size`.
pub fn resize_rect(
    original: Rect,
    handle: ResizeHandle,
    pointer: Point,
    min_size: f64,
) -> Option<Rect> {
    if !pointer.0.is_finite() || !pointer.1.is_finite() {
        return None;
    }
    let min = min_size.max(1.0);
    let mut left = original.x;
    let mut top = original.y;
    let mut right = original.right();
    let mut bottom = original.bottom();
    match handle {
        ResizeHandle::TopLeft => {
            left = pointer.0.min(right - min);
            top = pointer.1.min(bottom - min);
        }
        ResizeHandle::Top => {
            top = pointer.1.min(bottom - min);
        }
        ResizeHandle::TopRight => {
            right = pointer.0.max(left + min);
            top = pointer.1.min(bottom - min);
        }
        ResizeHandle::Right => {
            right = pointer.0.max(left + min);
        }
        ResizeHandle::BottomRight => {
            right = pointer.0.max(left + min);
            bottom = pointer.1.max(top + min);
        }
        ResizeHandle::Bottom => {
            bottom = pointer.1.max(top + min);
        }
        ResizeHandle::BottomLeft => {
            left = pointer.0.min(right - min);
            bottom = pointer.1.max(top + min);
        }
        ResizeHandle::Left => {
            left = pointer.0.min(right - min);
        }
    }
    Some(Rect::new(
        left,
        top,
        (right - left).max(min),
        (bottom - top).max(min),
    ))
}

/// True when a point is within `tolerance` of a segment.
pub fn point_near_segment(a: Point, b: Point, point: Point, tolerance: f64) -> bool {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f64::EPSILON {
        0.0
    } else {
        (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let px = a.0 + dx * t;
    let py = a.1 + dy * t;
    (px - point.0).hypot(py - point.1) <= tolerance
}

/// Connection handle positions (four side handles) for a vertex.
pub fn connection_handles(rect: Rect, size: f64) -> [(Point, (f64, f64)); 4] {
    let off = size;
    [
        ((rect.x - off, rect.y + rect.height / 2.0), (0.0, 0.5)),
        ((rect.right() + off, rect.y + rect.height / 2.0), (1.0, 0.5)),
        ((rect.x + rect.width / 2.0, rect.y - off), (0.5, 0.0)),
        ((rect.x + rect.width / 2.0, rect.bottom() + off), (0.5, 1.0)),
    ]
}

/// Hit-test a connection handle on any visible shape, returning the target cell id and port.
pub fn hit_connection_handle(
    doc: &crate::model::DrawioDocument,
    page: usize,
    point: Point,
    size: f64,
) -> Option<(String, (f64, f64))> {
    let page = doc.page(page)?;
    let graph = page.graph.as_ref()?;
    for cell in graph.cells().collect::<Vec<_>>().into_iter().rev() {
        if !cell.is_vertex() {
            continue;
        }
        if let Some(rect) = crate::model::absolute_rect_of(graph, cell.id()) {
            for (handle_point, port) in connection_handles(rect, size) {
                if (handle_point.0 - point.0).hypot(handle_point.1 - point.1) <= size {
                    return Some((cell.id().to_string(), port));
                }
            }
        }
    }
    None
}

/// Perimeter point for a resolved shape towards a point.
pub fn perimeter_towards(kind: &ShapeKind, rect: Rect, towards: Point) -> Point {
    perimeter_point(kind, rect, towards)
}

/// Fixed port point for a resolved shape.
pub fn port_at(kind: &ShapeKind, rect: Rect, fx: f64, fy: f64, dx: f64, dy: f64) -> Point {
    port_point(kind, rect, fx, fy, dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_rotation_and_translation_apply_in_order() {
        let transform = Affine::translate(10.0, 0.0).then(&Affine::rotate(90.0));
        let p = transform.apply((1.0, 0.0));
        assert!((p.0 - 0.0).abs() < 1e-9);
        assert!((p.1 - 11.0).abs() < 1e-9);
    }

    #[test]
    fn resize_refuses_inversion_and_respects_minimum_size() {
        let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
        let resized = resize_rect(rect, ResizeHandle::BottomRight, (-20.0, -10.0), 10.0).unwrap();
        assert_eq!((resized.width, resized.height), (10.0, 10.0));
        assert!(resize_rect(rect, ResizeHandle::Left, (f64::NAN, 0.0), 10.0).is_none());
    }
}
