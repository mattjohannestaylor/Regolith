//! Native shape registry, paths, connection points and safe inline images.
//!
//! Only the core shapes listed in the palette get exact geometry. Unknown shapes (including
//! `mxgraph.*` stencils and custom stencils) fall back to a labelled box and never have their
//! `shape=` token rewritten.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use base64::Engine as _;

use crate::limits::MAX_IMAGE_BYTES;
use crate::model::{Point, Rect};
use crate::style::StyleString;

/// A shape in the native palette (no external assets).
#[derive(Clone, Copy, Debug)]
pub struct PaletteShape {
    pub name: &'static str,
    pub label: &'static str,
    pub style: &'static str,
}

/// The native shape palette offered by the editor.
pub const PALETTE: &[PaletteShape] = &[
    PaletteShape {
        name: "rectangle",
        label: "Rectangle",
        style: "rounded=0;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "rounded",
        label: "Rounded rectangle",
        style: "rounded=1;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "text",
        label: "Text",
        style: "text;html=1;align=center;verticalAlign=middle;",
    },
    PaletteShape {
        name: "ellipse",
        label: "Ellipse",
        style: "ellipse;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "doubleEllipse",
        label: "Double ellipse",
        style: "ellipse;shape=doubleEllipse;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "rhombus",
        label: "Rhombus",
        style: "rhombus;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "triangle",
        label: "Triangle",
        style: "triangle;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "hexagon",
        label: "Hexagon",
        style: "hexagon;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "parallelogram",
        label: "Parallelogram",
        style: "parallelogram;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "trapezoid",
        label: "Trapezoid",
        style: "trapezoid;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "cylinder",
        label: "Cylinder",
        style: "shape=cylinder3;whiteSpace=wrap;html=1;boundedLbl=1;",
    },
    PaletteShape {
        name: "cloud",
        label: "Cloud",
        style: "ellipse;shape=cloud;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "document",
        label: "Document",
        style: "shape=document;whiteSpace=wrap;html=1;boundedLbl=1;",
    },
    PaletteShape {
        name: "note",
        label: "Note",
        style: "shape=note;whiteSpace=wrap;html=1;backgroundOutline=1;size=16;",
    },
    PaletteShape {
        name: "folder",
        label: "Folder",
        style: "shape=folder;whiteSpace=wrap;html=1;tabWidth=60;tabHeight=20;",
    },
    PaletteShape {
        name: "card",
        label: "Card",
        style: "shape=card;whiteSpace=wrap;html=1;",
    },
    PaletteShape {
        name: "step",
        label: "Step",
        style: "shape=step;perimeter=stepPerimeter;whiteSpace=wrap;html=1;fixedSize=1;",
    },
    PaletteShape {
        name: "process",
        label: "Process",
        style: "shape=process;whiteSpace=wrap;html=1;backgroundOutline=1;",
    },
    PaletteShape {
        name: "callout",
        label: "Callout",
        style: "shape=callout;whiteSpace=wrap;html=1;perimeter=calloutPerimeter;",
    },
    PaletteShape {
        name: "actor",
        label: "Actor",
        style: "shape=umlActor;verticalLabelPosition=bottom;verticalAlign=top;html=1;",
    },
    PaletteShape {
        name: "swimlane",
        label: "Swimlane",
        style: "swimlane;whiteSpace=wrap;html=1;startSize=23;",
    },
    PaletteShape {
        name: "image",
        label: "Image placeholder",
        style: "shape=image;image=data:image/svg+xml,<svg xmlns=%22http://www.w3.org/2000/svg%22 width=%22100%22 height=%2260%22><rect width=%22100%22 height=%2260%22 fill=%22%23eeeeee%22 stroke=%22%23888888%22/></svg>;",
    },
];

/// The resolved shape of a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rectangle,
    RoundedRectangle,
    Text,
    Ellipse,
    DoubleEllipse,
    Rhombus,
    Triangle,
    Hexagon,
    Parallelogram,
    Trapezoid,
    Cylinder,
    Cloud,
    Document,
    Note,
    Folder,
    Card,
    Step,
    Process,
    Callout,
    Actor,
    Swimlane,
    Image,
    Group,
    EdgeLabel,
    Unknown(String),
}

/// Resolve the shape name from a style string.
pub fn resolve_shape(style: &StyleString) -> ShapeKind {
    let token = style.shape_name();
    match token {
        None => {
            if style.is_on("rounded") {
                ShapeKind::RoundedRectangle
            } else {
                ShapeKind::Rectangle
            }
        }
        Some(name) => match name {
            "text" | "label" => ShapeKind::Text,
            "ellipse" => {
                if style.get("shape") == Some("doubleEllipse") {
                    ShapeKind::DoubleEllipse
                } else if style.get("shape") == Some("cloud") {
                    ShapeKind::Cloud
                } else {
                    ShapeKind::Ellipse
                }
            }
            "doubleEllipse" => ShapeKind::DoubleEllipse,
            "rhombus" => ShapeKind::Rhombus,
            "triangle" => ShapeKind::Triangle,
            "hexagon" => ShapeKind::Hexagon,
            "parallelogram" => ShapeKind::Parallelogram,
            "trapezoid" => ShapeKind::Trapezoid,
            "cylinder" | "cylinder3" | "datastore" => ShapeKind::Cylinder,
            "cloud" => ShapeKind::Cloud,
            "document" => ShapeKind::Document,
            "note" => ShapeKind::Note,
            "folder" => ShapeKind::Folder,
            "card" => ShapeKind::Card,
            "step" => ShapeKind::Step,
            "process" => ShapeKind::Process,
            "callout" => ShapeKind::Callout,
            "actor" | "umlActor" => ShapeKind::Actor,
            "swimlane" | "pool" | "lane" => ShapeKind::Swimlane,
            "image" => ShapeKind::Image,
            "group" => ShapeKind::Group,
            "edgeLabel" => ShapeKind::EdgeLabel,
            "rectangle" => ShapeKind::Rectangle,
            other => ShapeKind::Unknown(other.to_string()),
        },
    }
}

/// True when the style names a shape draw.io provides but we draw as a fallback.
pub fn is_unknown_shape(style: &StyleString) -> bool {
    matches!(resolve_shape(style), ShapeKind::Unknown(_))
}

/// True for `rounded=1` rectangles.
pub fn is_rounded(style: &StyleString) -> bool {
    style.is_on("rounded")
}

/// The rectangle corner radius for a rounded shape.
pub fn corner_radius(rect: Rect, style: &StyleString) -> f64 {
    let percent = style.number("arcSize", 15.0).clamp(0.0, 50.0) / 100.0;
    (rect.width.min(rect.height) * percent).max(0.0)
}

/// Point on the perimeter of a shape in the direction of `towards`.
pub fn perimeter_point(kind: &ShapeKind, rect: Rect, towards: Point) -> Point {
    match kind {
        ShapeKind::Ellipse | ShapeKind::DoubleEllipse | ShapeKind::Cloud => {
            let (cx, cy) = rect.centre();
            let dx = towards.0 - cx;
            let dy = towards.1 - cy;
            if dx == 0.0 && dy == 0.0 {
                return (cx, cy);
            }
            let rx = (rect.width / 2.0).max(0.001);
            let ry = (rect.height / 2.0).max(0.001);
            let t = 1.0 / ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
            (cx + dx * t, cy + dy * t)
        }
        ShapeKind::Rhombus => {
            let (cx, cy) = rect.centre();
            let dx = towards.0 - cx;
            let dy = towards.1 - cy;
            if dx == 0.0 && dy == 0.0 {
                return (cx, cy);
            }
            let rx = (rect.width / 2.0).max(0.001);
            let ry = (rect.height / 2.0).max(0.001);
            let t = 1.0 / ((dx / rx).abs() + (dy / ry).abs());
            (cx + dx * t, cy + dy * t)
        }
        ShapeKind::Triangle => rect_perimeter(rect, towards),
        _ => rect_perimeter(rect, towards),
    }
}

fn rect_perimeter(rect: Rect, towards: Point) -> Point {
    let (cx, cy) = rect.centre();
    let dx = towards.0 - cx;
    let dy = towards.1 - cy;
    if dx == 0.0 && dy == 0.0 {
        return (cx, cy);
    }
    let sx = if dx == 0.0 {
        f64::INFINITY
    } else {
        (rect.width / 2.0) / dx.abs()
    };
    let sy = if dy == 0.0 {
        f64::INFINITY
    } else {
        (rect.height / 2.0) / dy.abs()
    };
    let s = sx.min(sy).min(1.0);
    (cx + dx * s, cy + dy * s)
}

/// The point at style port fractions `(fx, fy)` on a shape's bounding box, clamped to `[0, 1]`.
pub fn port_point(kind: &ShapeKind, rect: Rect, fx: f64, fy: f64, dx: f64, dy: f64) -> Point {
    let fx = fx.clamp(0.0, 1.0);
    let fy = fy.clamp(0.0, 1.0);
    let base = (
        rect.x + rect.width * fx + dx,
        rect.y + rect.height * fy + dy,
    );
    match kind {
        ShapeKind::Ellipse | ShapeKind::DoubleEllipse | ShapeKind::Cloud => {
            if (0.001..=0.999).contains(&fx) && (0.001..=0.999).contains(&fy) {
                // Project the requested bounding-box fraction onto the ellipse.
                let (cx, cy) = rect.centre();
                let nx = (base.0 - cx) / (rect.width / 2.0).max(0.001);
                let ny = (base.1 - cy) / (rect.height / 2.0).max(0.001);
                let len = (nx * nx + ny * ny).sqrt().max(0.001);
                (
                    cx + nx / len * rect.width / 2.0,
                    cy + ny / len * rect.height / 2.0,
                )
            } else {
                base
            }
        }
        _ => base,
    }
}

/// Render one shape's geometry as SVG elements using presentation attributes in `paint`.
/// Returns `None` for shapes that have no outline of their own (text, group, label).
pub fn shape_markup(
    kind: &ShapeKind,
    rect: Rect,
    style: &StyleString,
    paint: &str,
) -> Option<String> {
    let (x, y, w, h) = (rect.x, rect.y, rect.width.max(0.0), rect.height.max(0.0));
    let n = |v: f64| fmt(v);
    let polygon = |points: &[(f64, f64)]| -> String {
        let pts: Vec<String> = points
            .iter()
            .map(|(fx, fy)| format!("{},{}", n(x + w * fx), n(y + h * fy)))
            .collect();
        format!("<polygon points=\"{}\" {paint}/>", pts.join(" "))
    };
    let markup = match kind {
        ShapeKind::Rectangle => {
            if is_rounded(style) {
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>",
                    n(x),
                    n(y),
                    n(w),
                    n(h),
                    n(corner_radius(rect, style)),
                    n(corner_radius(rect, style))
                )
            } else {
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {paint}/>",
                    n(x),
                    n(y),
                    n(w),
                    n(h)
                )
            }
        }
        ShapeKind::RoundedRectangle => {
            let r = corner_radius(rect, style);
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>",
                n(x),
                n(y),
                n(w),
                n(h),
                n(r),
                n(r)
            )
        }
        ShapeKind::Ellipse | ShapeKind::Cloud => format!(
            "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>",
            n(x + w / 2.0),
            n(y + h / 2.0),
            n(w / 2.0),
            n(h / 2.0)
        ),
        ShapeKind::DoubleEllipse => {
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/><ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>",
                n(cx),
                n(cy),
                n(w / 2.0),
                n(h / 2.0),
                n(cx),
                n(cy),
                n((w / 2.0 - 3.0).max(0.0)),
                n((h / 2.0 - 3.0).max(0.0)),
                style
                    .get("strokeColor")
                    .filter(|s| *s != "none")
                    .unwrap_or("#000000")
            )
        }
        ShapeKind::Rhombus => polygon(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
        ShapeKind::Triangle => polygon(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ShapeKind::Hexagon => polygon(&[
            (0.18, 0.0),
            (0.82, 0.0),
            (1.0, 0.5),
            (0.82, 1.0),
            (0.18, 1.0),
            (0.0, 0.5),
        ]),
        ShapeKind::Parallelogram => {
            let slant = (w * 0.2).min(h.max(1.0));
            format!(
                "<polygon points=\"{},{} {},{} {},{} {},{}\" {paint}/>",
                n(x + slant),
                n(y),
                n(x + w),
                n(y),
                n(x + w - slant),
                n(y + h),
                n(x),
                n(y + h)
            )
        }
        ShapeKind::Trapezoid => polygon(&[(0.2, 0.0), (0.8, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ShapeKind::Cylinder => {
            let cap = (h * 0.12).min(15.0);
            let (r, b) = (x + w, y + h - cap);
            let (rx, top) = (w / 2.0, y + cap);
            format!(
                "<path d=\"M{} {} A{} {} 0 0 1 {} {} L{} {} A{} {} 0 0 1 {} {} Z M{} {} A{} {} 0 0 0 {} {}\" {paint}/>",
                n(x),
                n(top),
                n(rx),
                n(cap),
                n(r),
                n(top),
                n(r),
                n(b),
                n(rx),
                n(cap),
                n(x),
                n(b),
                n(x),
                n(top),
                n(rx),
                n(cap),
                n(r),
                n(top)
            )
        }
        ShapeKind::Document => {
            let wave = (h * 0.12).min(14.0);
            format!(
                "<path d=\"M{} {} H{} V{} C{} {} {} {} {} {} C{} {} {} {} {} {} V{} Z\" {paint}/>",
                n(x),
                n(y),
                n(x + w),
                n(y + h - wave),
                n(x + w * 0.75),
                n(y + h - wave * 0.1),
                n(x + w * 0.25),
                n(y + h - wave * 1.9),
                n(x),
                n(y + h - wave),
                n(x + w * 0.25),
                n(y + h),
                n(x + w * 0.75),
                n(y + h - wave * 2.0),
                n(x + w),
                n(y + h - wave),
                n(y)
            )
        }
        ShapeKind::Note => {
            let fold = style.number("size", 16.0).clamp(0.0, w.min(h));
            format!(
                "<path d=\"M{} {} H{} L{} {} V{} H{} Z\" {paint}/><path d=\"M{} {} V{} H{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>",
                n(x),
                n(y),
                n(x + w - fold),
                n(x + w),
                n(y + fold),
                n(y + h),
                n(x),
                n(x + w - fold),
                n(y),
                n(y + fold),
                n(x + w),
                style
                    .get("strokeColor")
                    .filter(|s| *s != "none")
                    .unwrap_or("#000000")
            )
        }
        ShapeKind::Folder => {
            let tab_w = style.number("tabWidth", 60.0).clamp(0.0, w);
            let tab_h = style.number("tabHeight", 20.0).clamp(0.0, h);
            format!(
                "<path d=\"M{} {} H{} V{} H{} V{} H{} Z\" {paint}/>",
                n(x),
                n(y),
                n(x + tab_w),
                n(y + tab_h),
                n(x + w),
                n(y + h),
                n(x)
            )
        }
        ShapeKind::Card => {
            let cut = (h * 0.18).min(w * 0.5).min(20.0);
            format!(
                "<path d=\"M{} {} H{} L{} {} V{} H{} Z\" {paint}/>",
                n(x),
                n(y),
                n(x + w - cut),
                n(x + w),
                n(y + cut),
                n(y + h),
                n(x)
            )
        }
        ShapeKind::Step => {
            let cut = (w * 0.14).min(h * 0.5).min(20.0);
            format!(
                "<path d=\"M{} {} H{} L{} {} L{} {} H{} L{} {} Z\" {paint}/>",
                n(x),
                n(y),
                n(x + w - cut),
                n(x + w),
                n(y + h / 2.0),
                n(x + w - cut),
                n(y + h),
                n(x),
                n(x + cut),
                n(y + h / 2.0)
            )
        }
        ShapeKind::Process => {
            let inset = (w * 0.1).min(12.0);
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {paint}/><path d=\"M{} {} V{} M{} {} V{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>",
                n(x),
                n(y),
                n(w),
                n(h),
                n(x + inset),
                n(y),
                n(y + h),
                n(x + w - inset),
                n(y),
                n(y + h),
                style
                    .get("strokeColor")
                    .filter(|s| *s != "none")
                    .unwrap_or("#000000")
            )
        }
        ShapeKind::Callout => {
            let tail = (h * 0.2).min(16.0);
            let right = x + w;
            let bottom = y + h - tail * 2.0;
            format!(
                "<path d=\"M{} {} H{} V{} L{} {} L{} {} L{} {} H{} Z\" {paint}/>",
                n(x),
                n(y),
                n(right),
                n(bottom),
                n(x + w * 0.2),
                n(y + h),
                n(x + w * 0.15),
                n(y + h - tail * 2.0),
                n(x + w * 0.3),
                n(bottom),
                n(x)
            )
        }
        ShapeKind::Actor => {
            let head_r = (h * 0.16).min(w * 0.25).max(1.0);
            let cx = x + w / 2.0;
            let below = style.get("verticalLabelPosition") == Some("bottom");
            let top = if below { y + 2.0 } else { y + h * 0.08 };
            let height = if below { h * 0.88 } else { h * 0.92 };
            let head_cy = top + head_r;
            let neck = head_cy + head_r;
            let hip = top + height * 0.72;
            let foot = top + height;
            let arm = top + height * 0.28;
            let stroke = style
                .get("strokeColor")
                .filter(|s| *s != "none")
                .unwrap_or("#000000");
            format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"1.5\"/><path d=\"M{} {} V{} M{} {} H{} M{} {} L{} {} M{} {} L{} {}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"1.5\"/>",
                n(cx),
                n(head_cy),
                n(head_r),
                n(cx),
                n(neck),
                n(hip),
                n(x + w * 0.18),
                n(arm),
                n(x + w * 0.82),
                n(cx),
                n(hip),
                n(x + w * 0.25),
                n(foot),
                n(cx),
                n(hip),
                n(x + w * 0.75),
                n(foot)
            )
        }
        ShapeKind::Swimlane => {
            let head = style.number("startSize", 23.0).clamp(0.0, h);
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {paint}/><path d=\"M{} {} H{} M{} {} H{} V{}\" fill=\"none\" stroke=\"{}\"/>",
                n(x),
                n(y),
                n(w),
                n(h),
                n(x),
                n(y + head),
                n(x + w),
                n(x),
                n(y + head),
                n(x + w),
                n(y + h),
                style
                    .get("strokeColor")
                    .filter(|s| *s != "none")
                    .unwrap_or("#000000")
            )
        }
        ShapeKind::Image => {
            // The renderer inserts a safe data-URI image when available; otherwise a placeholder.
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#999999\" stroke-dasharray=\"4 4\"/>",
                n(x),
                n(y),
                n(w),
                n(h)
            )
        }
        ShapeKind::Text | ShapeKind::Group | ShapeKind::EdgeLabel => return None,
        ShapeKind::Unknown(_) => {
            // Fallback box; the original style token is never touched.
            let r = if is_rounded(style) {
                corner_radius(rect, style)
            } else {
                0.0
            };
            if r > 0.0 {
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>",
                    n(x),
                    n(y),
                    n(w),
                    n(h),
                    n(r),
                    n(r)
                )
            } else {
                format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {paint}/>",
                    n(x),
                    n(y),
                    n(w),
                    n(h)
                )
            }
        }
    };
    Some(markup)
}

/// A validated inline `data:` image: `(mime, full href)`.
pub fn safe_image_href(style: &StyleString) -> Option<String> {
    if resolve_shape(style) != ShapeKind::Image {
        return None;
    }
    let raw = style.get("image")?.trim();
    let rest = raw.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let meta_lower = meta.to_ascii_lowercase();
    let mime = meta_lower
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let allowed = matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/svg+xml"
    );
    if !allowed {
        return None;
    }
    if meta_lower.contains("base64") {
        let compact: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if compact.is_empty() || compact.len() > MAX_IMAGE_BYTES * 2 {
            return None;
        }
        if !compact
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
        {
            return None;
        }
        if mime == "image/svg+xml" {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(compact.as_bytes())
                .ok()?;
            if bytes.len() > MAX_IMAGE_BYTES {
                return None;
            }
            let svg = std::str::from_utf8(&bytes).ok()?;
            if !safe_svg_data(svg) {
                return None;
            }
        } else if compact.len() > MAX_IMAGE_BYTES * 2 {
            return None;
        }
        Some(format!("data:{mime};base64,{compact}"))
    } else {
        // Unencoded data URL must be percent-encoded and small.
        if payload.len() > MAX_IMAGE_BYTES || payload.contains('<') || payload.contains('>') {
            return None;
        }
        Some(format!("data:{mime},{payload}"))
    }
}

fn safe_svg_data(svg: &str) -> bool {
    let lower = svg.to_ascii_lowercase();
    if svg.len() > MAX_IMAGE_BYTES {
        return false;
    }
    let forbidden = [
        "<script",
        "<foreignobject",
        "javascript:",
        "onload=",
        "onclick=",
        "onerror=",
        "<iframe",
        "<object",
        "<embed",
        "href=\"http",
        "href='http",
        "xlink:href=\"http",
        "xlink:href='http",
        "file:",
        "url(",
    ];
    if forbidden.iter().any(|needle| lower.contains(needle)) {
        return false;
    }
    // Nested images could point at external files.
    if lower.contains("<image") {
        return false;
    }
    true
}

/// The default style string for a palette shape name.
pub fn default_style(name: &str) -> Option<&'static str> {
    PALETTE.iter().find(|p| p.name == name).map(|p| p.style)
}

/// Format a coordinate compactly with at most two decimals.
pub fn fmt(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let value = if value.abs() < 0.000_5 { 0.0 } else { value };
    let mut text = format!("{value:.2}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" { "0".to_string() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_core_and_unknown_shapes_without_rewriting() {
        let ellipse = StyleString::parse("ellipse;fillColor=#fff;");
        assert_eq!(resolve_shape(&ellipse), ShapeKind::Ellipse);
        let stencil = StyleString::parse("shape=mxgraph.aws4.lambda;fillColor=#fff;");
        assert!(matches!(resolve_shape(&stencil), ShapeKind::Unknown(_)));
        assert_eq!(stencil.shape_name(), Some("mxgraph.aws4.lambda"));
        let cloud = StyleString::parse("ellipse;shape=cloud;");
        assert_eq!(resolve_shape(&cloud), ShapeKind::Cloud);
        let rounded = StyleString::parse("rounded=1;arcSize=20;");
        assert_eq!(resolve_shape(&rounded), ShapeKind::RoundedRectangle);
        let bare = StyleString::parse("rhombus;");
        assert_eq!(resolve_shape(&bare), ShapeKind::Rhombus);
    }

    #[test]
    fn safe_images_accept_data_uris_and_refuse_external_urls() {
        let png = StyleString::parse("shape=image;image=data:image/png;base64,iVBORw0KGgo=;");
        assert!(
            safe_image_href(&png)
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        let external = StyleString::parse("shape=image;image=https://example.com/a.png;");
        assert!(safe_image_href(&external).is_none());
        let hostile = StyleString::parse(
            "shape=image;image=data:image/svg+xml;base64,PHN2Zz48c2NyaXB0Png8L3NjcmlwdD48L3N2Zz4=;",
        );
        assert!(safe_image_href(&hostile).is_none());
    }

    #[test]
    fn perimeter_points_lie_on_the_shape() {
        let rect = Rect::new(0.0, 0.0, 100.0, 40.0);
        let p = perimeter_point(&ShapeKind::Ellipse, rect, (200.0, 20.0));
        assert!((p.0 - 100.0).abs() < 0.01);
        assert!((p.1 - 20.0).abs() < 0.01);
        let p = perimeter_point(&ShapeKind::Rhombus, rect, (100.0, 40.0));
        assert!((p.0 - 75.0).abs() < 0.01 && (p.1 - 30.0).abs() < 0.01);
    }

    #[test]
    fn unknown_shape_renders_a_box_and_keeps_its_token() {
        let style = StyleString::parse("shape=mxgraph.cisco.router;rounded=0;");
        let kind = resolve_shape(&style);
        let markup = shape_markup(
            &kind,
            Rect::new(0.0, 0.0, 40.0, 20.0),
            &style,
            "fill=\"#fff\"",
        )
        .unwrap();
        assert!(markup.contains("<rect"));
        assert_eq!(style.shape_name(), Some("mxgraph.cisco.router"));
    }
}
