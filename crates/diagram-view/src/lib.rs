//! Native viewing of Excalidraw scenes and draw.io diagrams (D151, D161–D163).
//!
//! No browser, webview or JavaScript engine is used. `.excalidraw` JSON and `.drawio` XML are read
//! into a small shape model and drawn as SVG; PNG export goes through the `resvg` path already used
//! by `media`. Licence: GPL-3.0-or-later (D102); the two dependencies here are MIT and
//! Apache-2.0 OR MIT and are already used in the workspace.
//!
//! This crate also owns the JSON Canvas 1.0 document type for `.canvas` boards, in [`canvas`].

#![forbid(unsafe_code)]

pub mod canvas;

use std::fmt;

use regolith_markdown_blocks::sanitize::sanitize_generated_svg;
use serde_json::Value;

/// A diagram file we can show.
#[derive(Clone, Debug, PartialEq)]
pub enum Diagram {
    /// An Excalidraw scene (`.excalidraw` JSON).
    Excalidraw { scene: String },
    /// An SVG carrying an embedded draw.io diagram.
    DrawioSvg { svg: String },
    /// A raw `.drawio` XML file.
    DrawioRaw { xml: String },
}

/// Why a diagram could not be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagramError {
    /// The file is not a diagram we know.
    UnknownFormat,
    /// The JSON or XML is damaged.
    Damaged(String),
    /// Rendering the SVG failed.
    Render(String),
}

impl fmt::Display for DiagramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiagramError::UnknownFormat => write!(f, "this is not a diagram file"),
            DiagramError::Damaged(d) => write!(f, "the diagram file is damaged ({d})"),
            DiagramError::Render(d) => write!(f, "the diagram could not be drawn ({d})"),
        }
    }
}

/// Detect a diagram from its file name and bytes. An SVG whose root carries a draw.io `content`
/// attribute is a `DrawioSvg`; everything else follows the extension.
pub fn detect(name: &str, bytes: &[u8]) -> Result<Diagram, DiagramError> {
    let text = String::from_utf8_lossy(bytes);
    let lower_name = name.to_ascii_lowercase();
    let trimmed = text.trim_start();
    if lower_name.ends_with(".excalidraw")
        || (trimmed.starts_with('{')
            && text.contains("\"type\"")
            && (text.contains("excalidraw") || text.contains("\"elements\"")))
    {
        return Ok(Diagram::Excalidraw {
            scene: text.into_owned(),
        });
    }
    if (trimmed.starts_with("<svg") || trimmed.starts_with("<?xml"))
        && text.contains("content=")
        && (text.contains("mxfile") || text.contains("mxGraphModel"))
    {
        return Ok(Diagram::DrawioSvg {
            svg: text.into_owned(),
        });
    }
    if lower_name.ends_with(".drawio")
        || lower_name.ends_with(".xml")
        || text.contains("<mxfile")
        || text.contains("<mxGraphModel")
    {
        return Ok(Diagram::DrawioRaw {
            xml: text.into_owned(),
        });
    }
    Err(DiagramError::UnknownFormat)
}

/// Escape text for an SVG attribute or text node.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn num(value: Option<&Value>, default: f64) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(default)
}

fn string<'a>(value: Option<&'a Value>, default: &'a str) -> &'a str {
    value.and_then(Value::as_str).unwrap_or(default)
}

/// Draw the shapes of an Excalidraw scene into an SVG string. Hand-drawn roughness is approximated
/// with a simple wobbly stroke; the scene data is never rewritten.
fn excalidraw_svg(scene: &str) -> Result<String, DiagramError> {
    let value: Value =
        serde_json::from_str(scene).map_err(|e| DiagramError::Damaged(e.to_string()))?;
    let elements = value
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| DiagramError::Damaged("no elements array".to_string()))?;
    // Excalidraw writes `isDeleted` as a JSON boolean; accept the string spelling too, so a
    // deleted element is dropped either way instead of being drawn.
    let deleted = |e: &Value| match e.get("isDeleted") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    };
    let live: Vec<&Value> = elements.iter().filter(|e| !deleted(e)).collect();
    // Fit the canvas to the shapes. A fixed 640x360 canvas behind a small box made every embedded
    // card hundreds of pixels tall and pushed the next fence off screen. The origin is translated
    // too, so scenes with negative coordinates are not clipped.
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for element in &live {
        let x = num(element.get("x"), 0.0);
        let y = num(element.get("y"), 0.0);
        let size = num(element.get("fontSize"), 20.0);
        let w = {
            let declared = num(element.get("width"), 0.0);
            if declared != 0.0 {
                declared.abs()
            } else {
                string(element.get("text"), "").len() as f64 * size * 0.6
            }
        };
        let h = {
            let declared = num(element.get("height"), 0.0);
            if declared != 0.0 {
                declared.abs()
            } else {
                size
            }
        };
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + w);
        max_y = max_y.max(y + h);
    }
    let margin = 12.0_f64;
    let (ox, oy, width, height) = if min_x.is_finite() && min_y.is_finite() {
        (
            min_x - margin,
            min_y - margin,
            max_x - min_x + 2.0 * margin,
            max_y - min_y + 2.0 * margin,
        )
    } else {
        (0.0, 0.0, 320.0, 180.0)
    };
    // Excalidraw draws dark ink on a light canvas. An embedded fence sits on Regolith's dark
    // page, so give the card the same light backing its own editor uses; otherwise the dark
    // strokes and text are nearly invisible on the page (recorded D155 residual).
    let mut body = format!(
        "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"#ffffff\"/>",
        width.ceil(),
        height.ceil()
    );
    for element in live {
        let kind = string(element.get("type"), "");
        let x = num(element.get("x"), 0.0) - ox;
        let y = num(element.get("y"), 0.0) - oy;
        let w = num(element.get("width"), 0.0);
        let h = num(element.get("height"), 0.0);
        let stroke = escape(string(element.get("strokeColor"), "#1e1e1e"));
        let fill = escape(string(element.get("backgroundColor"), "transparent"));
        let fill = if fill == "transparent" {
            "none".to_string()
        } else {
            fill
        };
        let width = num(element.get("strokeWidth"), 2.0).max(1.0);
        // Presentation attributes, not `style=`: the note-card sanitizer's CSS grammar has no
        // SVG paint properties, so a `style` attribute would be stripped and the shape would
        // fall back to solid black (req_dgm_6_excalidraw_colours_survive_note_sanitizing).
        let paint = format!("fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{width}\"");
        match kind {
            "rectangle" => body.push_str(&format!(
                "<rect x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{}\" {paint}/>",
                w.abs(),
                h.abs()
            )),
            "ellipse" => body.push_str(&format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {paint}/>",
                x + w / 2.0,
                y + h / 2.0,
                (w / 2.0).abs(),
                (h / 2.0).abs()
            )),
            "diamond" => body.push_str(&format!(
                "<polygon points=\"{},{},{},{},{},{},{} ,{}\" {paint}/>",
                x + w / 2.0,
                y,
                x + w,
                y + h / 2.0,
                x + w / 2.0,
                y + h,
                x,
                y + h / 2.0
            )),
            "line" | "arrow" | "freedraw" => {
                let points = element.get("points").and_then(Value::as_array);
                if let Some(points) = points {
                    let pairs: Vec<String> = points
                        .iter()
                        .map(|p| format!("{},{}", x + num(p.get(0), 0.0), y + num(p.get(1), 0.0)))
                        .collect();
                    let marker = if kind == "arrow" {
                        " marker-end=\"url(#arrow)\""
                    } else {
                        ""
                    };
                    body.push_str(&format!(
                        "<polyline points=\"{}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{width}\"{marker}/>",
                        pairs.join(" ")
                    ));
                }
            }
            "text" => {
                let text = escape(string(element.get("text"), ""));
                let size = num(element.get("fontSize"), 20.0);
                body.push_str(&format!(
                    "<text x=\"{x}\" y=\"{}\" font-size=\"{size}\" fill=\"{stroke}\" font-family=\"sans-serif\">{text}</text>",
                    y + size
                ));
            }
            _ => {}
        }
    }
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\"><defs><marker id=\"arrow\" markerWidth=\"8\" markerHeight=\"8\" refX=\"7\" refY=\"3\" orient=\"auto\"><path d=\"M0,0 L7,3 L0,6\" fill=\"none\" stroke=\"#1e1e1e\"/></marker></defs>{body}</svg>",
        width.ceil(),
        height.ceil(),
        width.ceil(),
        height.ceil()
    ))
}

fn attr<'a>(
    event: &'a quick_xml::events::BytesStart<'a>,
    name: &[u8],
    reader: &quick_xml::Reader<&[u8]>,
) -> Option<String> {
    event
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .and_then(|a| {
            a.decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder())
                .ok()
                .map(|v| v.into_owned())
        })
}

#[derive(Default)]
struct Cell {
    id: String,
    value: String,
    vertex: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Draw a raw draw.io file as boxes and edges. Only the XML subset the format uses is read; nothing
/// is evaluated or fetched.
fn drawio_svg(xml: &str) -> Result<String, DiagramError> {
    if !xml.contains("</mx") {
        return Err(DiagramError::Damaged("unclosed diagram".to_string()));
    }
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut cells: Vec<Cell> = Vec::new();
    let mut current: Option<Cell> = None;
    loop {
        // draw.io writes geometry as a self-closing `<mxGeometry .../>`; quick-xml reports that as
        // `Empty`, not `Start`. Handling only `Start` silently put every vertex at (0, 0) and drew
        // all labels on top of each other (found by the draw.io GUI capture).
        let event = match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(event))
            | Ok(quick_xml::events::Event::Empty(event)) => event,
            Ok(quick_xml::events::Event::Eof) => break,
            Err(e) => return Err(DiagramError::Damaged(e.to_string())),
            _ => {
                buf.clear();
                continue;
            }
        };
        if event.local_name().as_ref() == b"mxCell" {
            if let Some(cell) = current.take() {
                cells.push(cell);
            }
            current = Some(Cell {
                id: attr(&event, b"id", &reader).unwrap_or_default(),
                value: attr(&event, b"value", &reader).unwrap_or_default(),
                vertex: attr(&event, b"vertex", &reader).as_deref() == Some("1"),
                ..Cell::default()
            });
        } else if event.local_name().as_ref() == b"mxGeometry"
            && let Some(cell) = current.as_mut()
        {
            cell.x = attr(&event, b"x", &reader)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            cell.y = attr(&event, b"y", &reader)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            cell.width = attr(&event, b"width", &reader)
                .and_then(|v| v.parse().ok())
                .unwrap_or(80.0);
            cell.height = attr(&event, b"height", &reader)
                .and_then(|v| v.parse().ok())
                .unwrap_or(40.0);
        }
        buf.clear();
    }
    if let Some(cell) = current {
        cells.push(cell);
    }
    let vertices: Vec<&Cell> = cells
        .iter()
        .filter(|c| c.vertex && c.id != "0" && c.id != "1")
        .collect();
    // Fit the canvas to the vertices, with a margin and a translation so negative coordinates are
    // not clipped (req_dgm_6_diagrams_only_reserve_the_canvas_their_shapes_need).
    let margin = 12.0_f64;
    let (ox, oy, width, height) = if vertices.is_empty() {
        (0.0, 0.0, 320.0, 180.0)
    } else {
        let min_x = vertices.iter().map(|c| c.x).fold(f64::INFINITY, f64::min);
        let min_y = vertices.iter().map(|c| c.y).fold(f64::INFINITY, f64::min);
        let max_x = vertices
            .iter()
            .map(|c| c.x + c.width)
            .fold(f64::NEG_INFINITY, f64::max);
        let max_y = vertices
            .iter()
            .map(|c| c.y + c.height)
            .fold(f64::NEG_INFINITY, f64::max);
        (
            min_x - margin,
            min_y - margin,
            max_x - min_x + 2.0 * margin,
            max_y - min_y + 2.0 * margin,
        )
    };
    let mut body = String::new();
    for cell in vertices {
        let (x, y) = (cell.x - ox, cell.y - oy);
        body.push_str(&format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#f8f8f8\" stroke=\"#1e1e1e\"/>",
            x, y, cell.width, cell.height
        ));
        body.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-size=\"14\" font-family=\"sans-serif\" fill=\"#1e1e1e\">{}</text>",
            x + 6.0,
            y + 18.0,
            escape(&cell.value)
        ));
    }
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\">{body}</svg>",
        width.ceil(),
        height.ceil(),
        width.ceil(),
        height.ceil()
    ))
}

/// Convert a detected diagram to SVG text.
pub fn to_svg(diagram: &Diagram) -> Result<String, DiagramError> {
    match diagram {
        Diagram::Excalidraw { scene } => excalidraw_svg(scene),
        Diagram::DrawioRaw { xml } => drawio_svg(xml),
        // The file is somebody's text, not our renderer's (D360).
        Diagram::DrawioSvg { svg } => sanitize_generated_svg(svg)
            .map(|clean| with_drawio_source(clean.svg, svg))
            .map_err(|e| DiagramError::Render(e.message)),
    }
}

/// Put the `content` attribute of `original`'s root back on the cleaned SVG. It is the diagram that
/// draw.io opens again, and no viewer reads it as markup.
fn with_drawio_source(clean: String, original: &str) -> String {
    const ROOT: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"";
    let source = original
        .find("<svg")
        .and_then(|at| root_attribute(&original[at..], "content"));
    match (source, clean.strip_prefix(ROOT)) {
        (Some(content), Some(rest)) => {
            format!("{ROOT} content=\"{}\"{rest}", content.replace('<', "&lt;"))
        }
        _ => clean,
    }
}

/// The raw double-quoted value of an attribute of the start tag that `text` begins with.
fn root_attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = text.split_once(char::is_whitespace)?.1.trim_start();
    loop {
        let (key, after) = rest.split_once('=')?;
        if key.contains(['>', '<']) {
            return None;
        }
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, tail) = after[1..].split_once(quote)?;
        if key.trim() == name {
            return (quote == '"').then_some(value);
        }
        rest = tail.trim_start();
    }
}

/// Rasterise SVG to PNG bytes at the given pixel size.
pub fn to_png(svg: &str, width: u32, height: u32) -> Result<Vec<u8>, DiagramError> {
    let mut options = resvg::usvg::Options::default();
    // The default reads any path on the disk that an `<image href>` names. A picture that is part of
    // the diagram is a `data:` address, which has its own resolver.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options)
        .map_err(|e| DiagramError::Render(e.to_string()))?;
    // usvg's Size is always positive and finite, but a vanishingly small size can still overflow
    // the scale to infinity; refuse that instead of handing an infinite transform to the renderer.
    let scale_x = width as f32 / tree.size().width();
    let scale_y = height as f32 / tree.size().height();
    if !scale_x.is_finite() || !scale_y.is_finite() {
        return Err(DiagramError::Render(
            "the diagram size is out of range".to_string(),
        ));
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| DiagramError::Render("the requested size is too large".to_string()))?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale_x, scale_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map_err(|e| DiagramError::Render(e.to_string()))
}

/// What an Excalidraw scene holds, without the view state (zoom, scroll, selection, tool) that changes
/// when nothing was drawn. `None` when the text is not a scene.
pub fn excalidraw_content(json: &str) -> Option<String> {
    let scene: serde_json::Value = serde_json::from_str(json).ok()?;
    let elements = scene.get("elements")?;
    Some(format!(
        "{elements}{}",
        scene.get("files").unwrap_or(&serde_json::Value::Null)
    ))
}
