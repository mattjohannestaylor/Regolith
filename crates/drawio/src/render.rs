//! Page-to-SVG rendering: native shapes, groups, layers, edges, labels and safe HTML labels.
//!
//! Output uses presentation attributes (no `style=` paint), escapes every text and attribute,
//! never reads a file or the network, and is safe for the blocks SVG sanitizer.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::collections::HashMap;

use crate::error::{DrawioError, Result};
use crate::html::{Align, HtmlLabel, TextStyle};
use crate::limits::{MAX_DEPTH, MAX_LABEL_BYTES, MAX_SVG_BYTES};
use crate::model::{Cell, DrawioDocument, GraphModel, Point, Rect, absolute_rect_of};
use crate::routing::{label_anchor, route_edge};
use crate::shape::{ShapeKind, fmt, resolve_shape, safe_image_href, shape_markup};
use crate::style::StyleString;
use crate::xml::escape_attr as escape;

/// Result of rendering one page.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRender {
    pub svg: String,
    pub warnings: Vec<String>,
    pub unsupported_shapes: usize,
    pub width: f64,
    pub height: f64,
    pub page_index: usize,
}

/// Render one page of a document to SVG with warnings for fallback shapes.
pub fn render_page(doc: &DrawioDocument, page_index: usize) -> Result<PageRender> {
    let page = doc
        .page(page_index)
        .ok_or_else(|| DrawioError::InvalidEdit(format!("page {page_index} does not exist")))?;
    let Some(graph) = &page.graph else {
        let svg = empty_page_svg(page.alt().or_else(|| page.view_box()), &[]);
        return Ok(PageRender {
            svg,
            warnings: Vec::new(),
            unsupported_shapes: 0,
            width: 320.0,
            height: 180.0,
            page_index,
        });
    };
    let mut renderer = Renderer::new(graph);
    renderer.draw_graph();
    let background = page
        .element
        .attr("background")
        .or_else(|| graph.element.attr("background"))
        .and_then(valid_color)
        .unwrap_or_else(|| "#ffffff".to_string());
    let (width, height, offset_x, offset_y) = renderer.viewport();
    let title = page.name();
    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">",
        w = fmt(width),
        h = fmt(height)
    ));
    if !page.alt().unwrap_or("").is_empty() {
        svg.push_str("<title>");
        svg.push_str(&escape(page.alt().unwrap_or("")));
        svg.push_str("</title>");
    }
    svg.push_str(&format!(
        "<path d=\"M0 0 H{} V{} H0 Z\" fill=\"{}\"/>",
        fmt(width),
        fmt(height),
        escape(&background)
    ));
    if !renderer.defs.is_empty() {
        svg.push_str("<defs>");
        svg.push_str(&renderer.defs);
        svg.push_str("</defs>");
    }
    svg.push_str("<g transform=\"translate(");
    svg.push_str(&fmt(-offset_x));
    svg.push(' ');
    svg.push_str(&fmt(-offset_y));
    svg.push_str(")\">");
    svg.push_str(&renderer.body);
    svg.push_str(&renderer.labels);
    svg.push_str("</g></svg>");
    if svg.len() > MAX_SVG_BYTES {
        return Err(DrawioError::Render(format!(
            "the rendered page is larger than {MAX_SVG_BYTES} bytes"
        )));
    }
    let _ = title;
    Ok(PageRender {
        svg,
        warnings: renderer.warnings,
        unsupported_shapes: renderer.unsupported_shapes,
        width,
        height,
        page_index,
    })
}

/// Convenience wrapper returning only the SVG string.
pub fn render_page_svg(doc: &DrawioDocument, page_index: usize) -> Result<String> {
    Ok(render_page(doc, page_index)?.svg)
}

fn empty_page_svg(alt: Option<&str>, _warnings: &[String]) -> String {
    let title = alt
        .map(|t| format!("<title>{}</title>", escape(t)))
        .unwrap_or_default();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 320 180\" width=\"320\" height=\"180\">{title}<path d=\"M0 0 H320 V180 H0 Z\" fill=\"#ffffff\"/></svg>"
    )
}

struct Renderer<'a> {
    graph: &'a GraphModel,
    body: String,
    labels: String,
    defs: String,
    warnings: Vec<String>,
    unsupported_shapes: usize,
    extent: Option<Rect>,
    gradient_index: usize,
    id_index: usize,
}

impl<'a> Renderer<'a> {
    fn new(graph: &'a GraphModel) -> Self {
        Renderer {
            graph,
            body: String::new(),
            labels: String::new(),
            defs: String::new(),
            warnings: Vec::new(),
            unsupported_shapes: 0,
            extent: None,
            gradient_index: 0,
            id_index: 0,
        }
    }

    fn add_extent(&mut self, rect: Rect) {
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            return;
        }
        let rect = Rect::new(rect.x, rect.y, rect.width.max(0.0), rect.height.max(0.0));
        self.extent = Some(match self.extent {
            Some(current) => current.union(&rect),
            None => rect,
        });
    }

    fn add_point(&mut self, p: Point) {
        if p.0.is_finite() && p.1.is_finite() {
            self.add_extent(Rect::new(p.0, p.1, 0.0, 0.0));
        }
    }

    fn viewport(&self) -> (f64, f64, f64, f64) {
        const MARGIN: f64 = 12.0;
        match self.extent {
            Some(rect) if rect.width.is_finite() && rect.height.is_finite() => {
                let x = rect.x - MARGIN;
                let y = rect.y - MARGIN;
                let width = (rect.width + 2.0 * MARGIN).ceil().max(1.0);
                let height = (rect.height + 2.0 * MARGIN).ceil().max(1.0);
                if width <= 100_000.0 && height <= 100_000.0 {
                    (width, height, x, y)
                } else {
                    (320.0, 180.0, 0.0, 0.0)
                }
            }
            _ => (320.0, 180.0, 0.0, 0.0),
        }
    }

    fn hidden(&self, cell: &Cell) -> bool {
        let mut current = Some(cell);
        for _ in 0..MAX_DEPTH {
            let Some(c) = current else {
                return false;
            };
            let style = c.style();
            if style.get("visible") == Some("0") {
                return true;
            }
            let parent_id = c.parent();
            if parent_id.is_empty() {
                return false;
            }
            let Some(parent) = self.graph.cell(parent_id) else {
                return false;
            };
            // A folded/collapsed ancestor hides its children.
            if parent.attr("collapsed") == Some("1") {
                return true;
            }
            current = Some(parent);
        }
        false
    }

    fn draw_graph(&mut self) {
        let mut deferred_labels: Vec<(Cell, Cell)> = Vec::new();
        for node in &self.graph.nodes {
            let crate::model::RootNode::Cell(cell) = node else {
                continue;
            };
            if self.hidden(cell) {
                continue;
            }
            if cell.is_edge() {
                self.draw_edge(cell);
                continue;
            }
            if !cell.is_vertex() {
                continue;
            }
            if let Some(parent) = self.graph.cell(cell.parent())
                && parent.is_edge()
            {
                deferred_labels.push((cell.clone(), parent.clone()));
                continue;
            }
            self.draw_vertex(cell);
        }
        // Edge labels are drawn last and on top of the lines.
        for (label, edge) in deferred_labels {
            let route = route_edge(self.graph, &edge);
            if route.points.len() < 2 {
                continue;
            }
            let geom = label.geometry();
            let at = label_anchor(&route.points, geom.x, geom.y, geom.offset);
            let style = label.style();
            self.draw_label(
                label.value(),
                &style,
                Rect::new(at.0 - 20.0, at.1 - 8.0, 40.0, 16.0),
                Some(at),
                true,
                true,
                11.0,
            );
        }
    }

    fn draw_vertex(&mut self, cell: &Cell) {
        let Some(rect) = absolute_rect_of(self.graph, cell.id()) else {
            return;
        };
        let style = cell.style();
        let shape = resolve_shape(&style);
        if matches!(&shape, ShapeKind::Unknown(_)) {
            self.unsupported_shapes += 1;
            let warning = format!(
                "shape {} is drawn as a labelled box",
                style.shape_name().unwrap_or("unknown")
            );
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        let rect = Rect::new(rect.x, rect.y, rect.width.max(0.0), rect.height.max(0.0));
        if matches!(&shape, ShapeKind::Group | ShapeKind::EdgeLabel) {
            // Groups and edge labels have no outline of their own.
            if matches!(&shape, ShapeKind::EdgeLabel) {
                return;
            }
            let value = self.display_value(cell);
            let at = self.label_position(&style, rect, 11.0);
            self.draw_label(
                &value,
                &style,
                rect,
                Some(at),
                false,
                false,
                style.number("fontSize", 12.0),
            );
            return;
        }
        let paint = self.paint(&style, &shape);
        if shape == ShapeKind::Swimlane {
            self.add_extent(rect);
        }
        let rotation = style.number("rotation", 0.0);
        let flip_h = style.is_on("flipH");
        let flip_v = style.is_on("flipV");
        let transformed = rotation.abs() > 0.01 || flip_h || flip_v;
        let group_id = if transformed {
            self.id_index += 1;
            Some(format!("s{}", self.id_index))
        } else {
            None
        };
        if let Some(id) = &group_id {
            let (cx, cy) = rect.centre();
            let mut transform = String::new();
            if rotation.abs() > 0.01 {
                transform.push_str(&format!(
                    "rotate({} {} {})",
                    fmt(rotation),
                    fmt(cx),
                    fmt(cy)
                ));
            }
            if flip_h || flip_v {
                if !transform.is_empty() {
                    transform.push(' ');
                }
                let sx = if flip_h { -1.0 } else { 1.0 };
                let sy = if flip_v { -1.0 } else { 1.0 };
                transform.push_str(&format!(
                    "translate({} {}) scale({} {}) translate({} {})",
                    fmt(cx),
                    fmt(cy),
                    fmt(sx),
                    fmt(sy),
                    fmt(-cx),
                    fmt(-cy)
                ));
            }
            self.body
                .push_str(&format!("<g id=\"{id}\" transform=\"{transform}\">"));
        }
        if shape == ShapeKind::Text {
            // Bare text has no outline.
        } else if shape == ShapeKind::Image {
            if let Some(href) = safe_image_href(&style) {
                self.body.push_str(&format!(
                    "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"{}\" preserveAspectRatio=\"none\"/>",
                    fmt(rect.x), fmt(rect.y), fmt(rect.width), fmt(rect.height), escape(&href)
                ));
                self.add_extent(rect);
            } else {
                if shape_markup(&shape, rect, &style, &paint).is_some() {
                    let markup = shape_markup(&shape, rect, &style, &paint).unwrap_or_default();
                    self.body.push_str(&markup);
                }
                self.add_extent(rect);
                self.unsupported_shapes += 1;
                let warning = "image without a safe data URI is drawn as a placeholder".to_string();
                if !self.warnings.contains(&warning) {
                    self.warnings.push(warning);
                }
            }
        } else if let Some(markup) = shape_markup(&shape, rect, &style, &paint) {
            self.body.push_str(&markup);
            self.add_extent(rect);
        }
        let value = self.display_value(cell);
        if !value.is_empty() {
            let default_size = 12.0;
            let at = self.label_position(&style, rect, default_size);
            self.draw_label(
                &value,
                &style,
                rect,
                Some(at),
                matches!(&shape, ShapeKind::Swimlane),
                false,
                style.number("fontSize", default_size),
            );
        }
        if let Some(id) = group_id {
            let _ = id;
            self.body.push_str("</g>");
        }
    }

    fn display_value(&self, cell: &Cell) -> String {
        let value = cell.value().to_string();
        let style = cell.style();
        if value.len() > MAX_LABEL_BYTES {
            return value.chars().take(MAX_LABEL_BYTES / 4).collect();
        }
        if style.is_on("placeholders") {
            substitute_placeholders(&value, self.graph, cell)
        } else {
            value
        }
    }

    fn label_position(&self, style: &StyleString, rect: Rect, size: f64) -> Point {
        let align = style.get("align").unwrap_or("center");
        let v_align = style.get("verticalAlign").unwrap_or("middle");
        let v_pos = style.get("verticalLabelPosition");
        let x = if matches!(style.shape_name(), Some("swimlane")) {
            rect.x + rect.width / 2.0
        } else {
            match align {
                "left" => rect.x + 4.0,
                "right" => rect.x + rect.width - 4.0,
                _ => rect.x + rect.width / 2.0,
            }
        };
        let y = if matches!(style.shape_name(), Some("swimlane")) {
            let head = style.number("startSize", 23.0).clamp(0.0, rect.height);
            rect.y + head / 2.0
        } else {
            match (v_pos, v_align) {
                (Some("bottom"), _) => rect.y + rect.height + 4.0 + size / 2.0,
                (Some("top"), _) => rect.y - 4.0 - size / 2.0,
                (_, "top") => rect.y + 4.0 + size / 2.0,
                (_, "bottom") => rect.y + rect.height - 4.0 - size / 2.0,
                _ => rect.y + rect.height / 2.0,
            }
        };
        (x, y)
    }

    fn paint(&mut self, style: &StyleString, shape: &ShapeKind) -> String {
        let fill = style
            .get("fillColor")
            .and_then(valid_color)
            .unwrap_or_else(|| "#ffffff".to_string());
        let stroke = style
            .get("strokeColor")
            .and_then(valid_color)
            .unwrap_or_else(|| "#000000".to_string());
        let fill = if matches!(
            &shape,
            ShapeKind::Text | ShapeKind::Group | ShapeKind::EdgeLabel
        ) {
            "none".to_string()
        } else {
            fill
        };
        let mut paint = format!("fill=\"{}\" stroke=\"{}\"", escape(&fill), escape(&stroke));
        let stroke_width = style.number("strokeWidth", 1.0).clamp(0.0, 100.0);
        paint.push_str(&format!(" stroke-width=\"{}\"", fmt(stroke_width)));
        if style.is_on("dashed") {
            let pattern = style
                .get("dashPattern")
                .filter(|p| {
                    p.chars()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_whitespace() || c == '.')
                        && !p.trim().is_empty()
                })
                .unwrap_or("3 3");
            paint.push_str(&format!(" stroke-dasharray=\"{}\"", escape(pattern.trim())));
        }
        let opacity = style.number("opacity", 100.0).clamp(0.0, 100.0) / 100.0;
        if opacity < 0.999 {
            paint.push_str(&format!(" opacity=\"{}\"", fmt(opacity)));
        }
        let fill_opacity = style.number("fillOpacity", 100.0).clamp(0.0, 100.0) / 100.0;
        if fill_opacity < 0.999 && fill != "none" {
            paint.push_str(&format!(" fill-opacity=\"{}\"", fmt(fill_opacity)));
        }
        let stroke_opacity = style.number("strokeOpacity", 100.0).clamp(0.0, 100.0) / 100.0;
        if stroke_opacity < 0.999 {
            paint.push_str(&format!(" stroke-opacity=\"{}\"", fmt(stroke_opacity)));
        }
        if let Some(gradient) = style.get("gradientColor").and_then(valid_color) {
            self.gradient_index += 1;
            let id = format!("lg{}", self.gradient_index);
            let direction = style.get("gradientDirection").unwrap_or("south");
            let (x2, y2) = match direction {
                "east" => ("1", "0"),
                "west" => ("0", "0"),
                "north" => ("0", "0"),
                "south" => ("0", "1"),
                _ => ("0", "1"),
            };
            self.defs.push_str(&format!(
                "<linearGradient id=\"{id}\" x1=\"0\" y1=\"0\" x2=\"{x2}\" y2=\"{y2}\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient>",
                escape(&fill),
                escape(&gradient)
            ));
            paint = paint.replacen(
                &format!("fill=\"{}\"", escape(&fill)),
                &format!("fill=\"url(#{id})\""),
                1,
            );
        }
        paint
    }

    fn draw_edge(&mut self, edge: &Cell) {
        let route = route_edge(self.graph, edge);
        if route.is_empty() {
            return;
        }
        let style = edge.style();
        let stroke = match style.get("strokeColor") {
            Some("none") => return,
            Some(value) => valid_color(value).unwrap_or_else(|| "#000000".to_string()),
            None => "#000000".to_string(),
        };
        let width = style.number("strokeWidth", 1.0).clamp(0.0, 100.0);
        let mut paint = format!(
            "fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"",
            escape(&stroke),
            fmt(width)
        );
        if style.is_on("dashed") {
            let pattern = style
                .get("dashPattern")
                .filter(|p| {
                    p.chars()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_whitespace())
                })
                .unwrap_or("3 3");
            paint.push_str(&format!(" stroke-dasharray=\"{}\"", escape(pattern.trim())));
        }
        let opacity = style.number("opacity", 100.0).clamp(0.0, 100.0) / 100.0;
        if opacity < 0.999 {
            paint.push_str(&format!(" opacity=\"{}\"", fmt(opacity)));
        }
        let points: Vec<Point> = if route.curved {
            curved_route(&route.points)
        } else {
            route.points.clone()
        };
        if route.rounded && points.len() > 2 {
            let d = rounded_path(&points, 8.0);
            self.body.push_str(&format!(
                "<path d=\"{d}\" {paint} stroke-linejoin=\"round\"/>"
            ));
        } else if route.curved {
            let d = smooth_path(&points);
            self.body.push_str(&format!(
                "<path d=\"{d}\" {paint} stroke-linejoin=\"round\"/>"
            ));
        } else {
            let pts: Vec<String> = points
                .iter()
                .map(|(x, y)| format!("{},{}", fmt(*x), fmt(*y)))
                .collect();
            self.body
                .push_str(&format!("<polyline points=\"{}\" {paint}/>", pts.join(" ")));
        }
        for p in &points {
            self.add_point(*p);
        }
        self.draw_arrow(edge, &style, &points, &stroke, true);
        self.draw_arrow(edge, &style, &points, &stroke, false);
        let geom = edge.geometry();
        let at = label_anchor(&route.points, 0.0, 0.0, geom.offset);
        let value = self.display_value(edge);
        if !value.is_empty() {
            self.draw_label(
                &value,
                &style,
                Rect::new(at.0 - 30.0, at.1 - 8.0, 60.0, 16.0),
                Some(at),
                true,
                true,
                11.0,
            );
        }
    }

    fn draw_arrow(
        &mut self,
        edge: &Cell,
        style: &StyleString,
        points: &[Point],
        stroke: &str,
        end: bool,
    ) {
        let key = if end { "endArrow" } else { "startArrow" };
        let default = if end { "classic" } else { "none" };
        let kind = style.get(key).unwrap_or(default);
        if kind == "none" || kind.is_empty() {
            return;
        }
        let (tip, from) = if end {
            (points[points.len() - 1], points[points.len() - 2])
        } else {
            (points[0], points[1])
        };
        let dx = tip.0 - from.0;
        let dy = tip.1 - from.1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 0.5 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let fill_key = if end { "endFill" } else { "startFill" };
        let filled = style.get(fill_key).map(|v| v != "0").unwrap_or(true);
        let size = style.number("endSize", 6.0).clamp(2.0, 30.0) + 3.0;
        let half = size * 0.45;
        let base = (tip.0 - ux * size, tip.1 - uy * size);
        let left = (base.0 - uy * half, base.1 + ux * half);
        let right = (base.0 + uy * half, base.1 - ux * half);
        let fill = if filled { stroke } else { "#ffffff" };
        match kind {
            "open" | "openAsync" => {
                self.body.push_str(&format!(
                    "<path d=\"M{},{} L{},{} L{},{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\"/>",
                    fmt(left.0), fmt(left.1), fmt(tip.0), fmt(tip.1), fmt(right.0), fmt(right.1), escape(stroke)
                ));
            }
            "oval" => {
                self.body.push_str(&format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\" stroke=\"{}\"/>",
                    fmt(tip.0 - ux * half),
                    fmt(tip.1 - uy * half),
                    fmt(half),
                    escape(fill),
                    escape(stroke)
                ));
            }
            "diamond" => {
                let back = (tip.0 - ux * size * 1.6, tip.1 - uy * size * 1.6);
                self.body.push_str(&format!(
                    "<polygon points=\"{},{} {},{}\" fill=\"{}\" stroke=\"{}\"/>",
                    fmt(tip.0),
                    fmt(tip.1),
                    fmt(back.0),
                    fmt(back.1),
                    escape(fill),
                    escape(stroke)
                ));
            }
            "block" => {
                self.body.push_str(&format!(
                    "<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\" stroke=\"{}\"/>",
                    fmt(tip.0),
                    fmt(tip.1),
                    fmt(left.0),
                    fmt(left.1),
                    fmt(right.0),
                    fmt(right.1),
                    escape(fill),
                    escape(stroke)
                ));
            }
            _ => {
                self.body.push_str(&format!(
                    "<polygon points=\"{},{} {},{} {},{} {},{}\" fill=\"{}\" stroke=\"{}\"/>",
                    fmt(tip.0),
                    fmt(tip.1),
                    fmt(left.0),
                    fmt(left.1),
                    fmt(base.0 + ux * size * 0.35),
                    fmt(base.1 + uy * size * 0.35),
                    fmt(right.0),
                    fmt(right.1),
                    escape(fill),
                    escape(stroke)
                ));
            }
        }
        let _ = edge;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_label(
        &mut self,
        raw_value: &str,
        style: &StyleString,
        box_rect: Rect,
        at: Option<Point>,
        on_line: bool,
        background: bool,
        default_size: f64,
    ) {
        let html = style.is_on("html") || looks_like_html(raw_value);
        let html_label = if html {
            Some(HtmlLabel::parse(raw_value))
        } else {
            None
        };
        let size = style.number("fontSize", default_size).clamp(1.0, 400.0);
        let color = style
            .get("fontColor")
            .and_then(valid_color)
            .unwrap_or_else(|| "#000000".to_string());
        let face = style.number("fontStyle", 0.0) as i64;
        let base_bold = face & 1 != 0;
        let base_italic = face & 2 != 0;
        let base_underline = face & 4 != 0;
        let family = style
            .get("fontFamily")
            .filter(|f| {
                !f.is_empty()
                    && f.len() <= 80
                    && f.chars().all(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | ',' | '\'')
                    })
            })
            .unwrap_or("sans-serif");
        let align = style.get("align");
        let v_align = style.get("verticalAlign");
        let (default_x, default_y) = at.unwrap_or_else(|| box_rect.centre());
        if html_label.is_none() && raw_value.trim().is_empty() {
            return;
        }
        let line_height = size * 1.2;
        let mut all_lines: Vec<RenderedLine> = Vec::new();
        if let Some(parsed) = &html_label {
            for line in &parsed.lines {
                let align = match line.align {
                    Some(Align::Left) => Some("left"),
                    Some(Align::Center) => Some("center"),
                    Some(Align::Right) => Some("right"),
                    None => align,
                };
                let mut runs = Vec::new();
                if let Some(bullet) = &line.bullet {
                    runs.push(RenderRun {
                        text: format!("{bullet} "),
                        html: TextStyle::default(),
                        bullet_indent: line.indent,
                    });
                }
                for run in &line.runs {
                    runs.push(RenderRun {
                        text: run.text.clone(),
                        html: run.style.clone(),
                        bullet_indent: 0,
                    });
                }
                if !runs.is_empty() {
                    all_lines.push(RenderedLine {
                        runs,
                        align: align.map(|s| s.to_string()),
                    });
                }
            }
        } else {
            let mut lines: Vec<String> = raw_value
                .split('\n')
                .map(|l| l.trim_end_matches('\r').to_string())
                .collect();
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if style.get("whiteSpace") == Some("wrap") && box_rect.width > 1.0 {
                lines = wrap_lines(&lines, box_rect.width - 4.0, size);
            }
            for line in lines {
                if line.is_empty() {
                    all_lines.push(RenderedLine {
                        runs: Vec::new(),
                        align: align.map(|s| s.to_string()),
                    });
                } else {
                    all_lines.push(RenderedLine {
                        runs: vec![RenderRun {
                            text: line,
                            html: TextStyle::default(),
                            bullet_indent: 0,
                        }],
                        align: align.map(|s| s.to_string()),
                    });
                }
            }
        }
        if all_lines.is_empty() {
            return;
        }
        let tallest = all_lines.len() as f64 * line_height;
        let mut middle = default_y;
        if !on_line {
            match v_align {
                Some("top") => middle = box_rect.y + 4.0 + tallest / 2.0,
                Some("bottom") => middle = box_rect.y + box_rect.height - 4.0 - tallest / 2.0,
                _ => {}
            }
        }
        let first_y = middle - line_height * (all_lines.len() as f64 - 1.0) / 2.0 + size * 0.35;
        if background && on_line {
            let wide = all_lines
                .iter()
                .map(|l| {
                    l.runs
                        .iter()
                        .map(|r| r.text.chars().count() as f64 * size * 0.55)
                        .sum::<f64>()
                })
                .fold(0.0_f64, f64::max)
                .max(size);
            let (l, t, r, b) = (
                default_x - wide / 2.0 - 2.0,
                first_y - size - 1.0,
                default_x + wide / 2.0 + 2.0,
                first_y + (all_lines.len() - 1) as f64 * line_height + 3.0,
            );
            self.labels.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#ffffff\" fill-opacity=\"0.85\" stroke=\"none\"/>",
                fmt(l), fmt(t), fmt((r - l).max(0.0)), fmt((b - t).max(0.0))
            ));
        }
        for (index, line) in all_lines.iter().enumerate() {
            let y = first_y + index as f64 * line_height;
            let (x, anchor) = match line.align.as_deref() {
                Some("left") => (box_rect.x + 4.0, "start"),
                Some("right") => (box_rect.x + box_rect.width - 4.0, "end"),
                _ => {
                    if on_line {
                        (default_x, "middle")
                    } else {
                        match align {
                            Some("left") => (box_rect.x + 4.0, "start"),
                            Some("right") => (box_rect.x + box_rect.width - 4.0, "end"),
                            _ => (box_rect.x + box_rect.width / 2.0, "middle"),
                        }
                    }
                }
            };
            if line.runs.is_empty() {
                continue;
            }
            self.labels.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" font-size=\"{}\" font-family=\"{}\" text-anchor=\"{}\" fill=\"{}\">",
                fmt(x),
                fmt(y),
                fmt(size),
                escape(family),
                anchor,
                escape(&color)
            ));
            let mut last_was_sub_sup = false;
            for run in &line.runs {
                let mut attrs = String::new();
                let bold = run.html.bold || base_bold;
                let italic = run.html.italic || base_italic;
                let underline = run.html.underline || base_underline;
                let strike = run.html.strike;
                if bold {
                    attrs.push_str(" font-weight=\"bold\"");
                }
                if italic {
                    attrs.push_str(" font-style=\"italic\"");
                }
                if underline && strike {
                    attrs.push_str(" text-decoration=\"underline line-through\"");
                } else if underline {
                    attrs.push_str(" text-decoration=\"underline\"");
                } else if strike {
                    attrs.push_str(" text-decoration=\"line-through\"");
                }
                if let Some(color) = run.html.color.as_deref().and_then(valid_color) {
                    attrs.push_str(&format!(" fill=\"{}\"", escape(&color)));
                }
                if let Some(fs) = run.html.font_size {
                    let fs = fs.clamp(1.0, 400.0);
                    attrs.push_str(&format!(" font-size=\"{}\"", fmt(fs)));
                }
                if let Some(face) = &run.html.font_family {
                    attrs.push_str(&format!(
                        " font-family=\"{}\"",
                        escape(&clean_font_family(face))
                    ));
                }
                if run.html.sub {
                    attrs.push_str(" baseline-shift=\"sub\" font-size=\"smaller\"");
                } else if run.html.sup {
                    attrs.push_str(" baseline-shift=\"super\" font-size=\"smaller\"");
                }
                if last_was_sub_sup {
                    // Keep subsequent tspans aligned to the default baseline.
                }
                if run.bullet_indent > 0 {
                    attrs.push_str(&format!(" dx=\"{}\"", fmt(run.bullet_indent as f64 * 10.0)));
                }
                if line.runs.len() == 1 && attrs.is_empty() {
                    self.labels.push_str(&escape(&run.text));
                } else {
                    self.labels
                        .push_str(&format!("<tspan{attrs}>{}</tspan>", escape(&run.text)));
                }
                last_was_sub_sup = run.html.sub || run.html.sup;
            }
            self.labels.push_str("</text>");
            let wide = line
                .runs
                .iter()
                .map(|r| r.text.chars().count() as f64 * size * 0.55)
                .sum::<f64>()
                .max(size);
            let left = match anchor {
                "start" => x,
                "end" => x - wide,
                _ => x - wide / 2.0,
            };
            self.add_extent(Rect::new(left, y - size, wide, size * 1.25));
        }
    }
}

struct RenderedLine {
    runs: Vec<RenderRun>,
    align: Option<String>,
}

struct RenderRun {
    text: String,
    html: TextStyle,
    bullet_indent: usize,
}

fn looks_like_html(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("<br")
        || lower.contains("<b>")
        || lower.contains("<i>")
        || lower.contains("<div")
        || lower.contains("<p>")
        || lower.contains("<span")
        || lower.contains("<font")
        || lower.contains("<table")
        || lower.contains("<ul")
        || lower.contains("<li")
        || lower.contains("<sub")
        || lower.contains("<sup")
}

fn wrap_lines(lines: &[String], width: f64, size: f64) -> Vec<String> {
    let most = ((width / (size * 0.55).max(0.1)) as usize).max(4);
    let mut out = Vec::new();
    for line in lines {
        if line.chars().count() <= most {
            out.push(line.clone());
            continue;
        }
        let mut now = String::new();
        for word in line.split_whitespace() {
            if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > most {
                out.push(std::mem::take(&mut now));
            }
            if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(word);
        }
        out.push(now);
    }
    out
}

fn clean_font_family(family: &str) -> String {
    family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | ','))
        .take(80)
        .collect()
}

/// Accept only safe colour literals: `#rgb`/`#rrggbb`/`#rrggbbaa`, simple names, `rgb(...)`.
fn valid_color(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 48 {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("expression") || lower.contains("javascript") {
        return None;
    }
    if let Some(hex) = value.strip_prefix('#') {
        if matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(value.to_string());
        }
        return None;
    }
    if lower.starts_with("rgb(")
        || lower.starts_with("rgba(")
        || lower.starts_with("hsl(")
        || lower.starts_with("hsla(")
    {
        if value.ends_with(')')
            && value[..value.len() - 1].chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '(' | ')' | ',' | '.' | '%' | ' ' | '#' | '-')
            })
            && !value[..value.len() - 1].contains('(')
        {
            return Some(value.to_string());
        }
        return None;
    }
    if lower.starts_with("light-dark(") && value.ends_with(')') {
        let inside = &value[11..value.len() - 1];
        if let Some((first, _)) = inside.split_once(',') {
            return valid_color(first);
        }
        return None;
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c == '-' || c == ' ')
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    {
        return Some(value.to_string());
    }
    None
}

fn substitute_placeholders(value: &str, graph: &GraphModel, cell: &Cell) -> String {
    if !value.contains('%') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(end) = value[i + 1..].find('%')
        {
            let name = &value[i + 1..i + 1 + end];
            if !name.is_empty() && !name.contains('%') {
                let replacement = placeholder_value(name, graph, cell);
                if let Some(text) = replacement {
                    out.push_str(&text);
                    i += end + 2;
                    continue;
                }
            }
        }
        let ch = value[i..].chars().next().unwrap_or('%');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn placeholder_value(name: &str, graph: &GraphModel, cell: &Cell) -> Option<String> {
    match name {
        "id" => Some(cell.id().to_string()),
        "label" | "value" => Some(cell.value().to_string()),
        "parent" => Some(cell.parent().to_string()),
        _ => {
            // Cell/ancestor attribute or `cell`/`pagenumber` style placeholders.
            let mut current = Some(cell);
            for _ in 0..MAX_DEPTH {
                let Some(c) = current else { break };
                if let Some(found) = c.attr(name) {
                    return Some(found.to_string());
                }
                if let Some(found) = c.wrapper_attr(name) {
                    return Some(found.to_string());
                }
                current = graph.cell(c.parent());
            }
            name.starts_with("pagenumber").then(String::new)
        }
    }
}

fn curved_route(points: &[Point]) -> Vec<Point> {
    crate::routing::curved_points(points, 8)
}

fn smooth_path(points: &[Point]) -> String {
    if points.len() < 2 {
        return String::new();
    }
    let mut d = format!("M{} {}", fmt(points[0].0), fmt(points[0].1));
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mx = (a.0 + b.0) / 2.0;
        let my = (a.1 + b.1) / 2.0;
        d.push_str(&format!(
            " Q{} {} {} {}",
            fmt(a.0),
            fmt(a.1),
            fmt(mx),
            fmt(my)
        ));
    }
    let last = points[points.len() - 1];
    d.push_str(&format!(" L{} {}", fmt(last.0), fmt(last.1)));
    d
}

fn rounded_path(points: &[Point], radius: f64) -> String {
    if points.len() < 2 {
        return String::new();
    }
    let mut d = format!("M{} {}", fmt(points[0].0), fmt(points[0].1));
    for i in 1..points.len() - 1 {
        let previous = points[i - 1];
        let current = points[i];
        let next = points[i + 1];
        let before = trim_towards(current, previous, radius);
        let after = trim_towards(current, next, radius);
        d.push_str(&format!(" L{} {}", fmt(before.0), fmt(before.1)));
        d.push_str(&format!(
            " Q{} {} {} {}",
            fmt(current.0),
            fmt(current.1),
            fmt(after.0),
            fmt(after.1)
        ));
    }
    let last = points[points.len() - 1];
    d.push_str(&format!(" L{} {}", fmt(last.0), fmt(last.1)));
    d
}

fn trim_towards(from: Point, to: Point, radius: f64) -> Point {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.001 {
        return from;
    }
    let r = radius.min(len / 2.0);
    (from.0 + dx / len * r, from.1 + dy / len * r)
}

/// Return the safe SVG element string for an inline data-URI image style (used by tests).
pub fn safe_image_markup(style: &StyleString, rect: Rect) -> Option<String> {
    let href = safe_image_href(style)?;
    Some(format!(
        "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"{}\"/>",
        fmt(rect.x),
        fmt(rect.y),
        fmt(rect.width),
        fmt(rect.height),
        escape(&href)
    ))
}

/// True when a style's shape has a native outline (or is a known bare shape).
pub fn is_known_shape_style(style: &StyleString) -> bool {
    !matches!(resolve_shape(style), ShapeKind::Unknown(_))
}

/// A stable hash-free id helper for tests.
pub fn shape_ids(style: &StyleString) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(name) = style.shape_name() {
        out.insert("shape".to_string(), name.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(xml: &str) -> PageRender {
        let doc = DrawioDocument::parse(xml.as_bytes()).expect("parses");
        render_page(&doc, 0).expect("renders")
    }

    #[test]
    fn renders_shapes_groups_hidden_cells_and_zorder() {
        let xml = r##"<mxfile><diagram id="p1" name="One"><mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="g" value="Group" style="swimlane;" vertex="1" parent="1"><mxGeometry x="100" y="50" width="200" height="100" as="geometry"/></mxCell>
            <mxCell id="q" value="Really?&lt;br&gt;&lt;b&gt;Yes &amp;amp; no&lt;/b&gt;" style="rhombus;html=1;fillColor=#ffcc00;strokeColor=#112233;" vertex="1" parent="g"><mxGeometry x="10" y="30" width="80" height="60" as="geometry"/></mxCell>
            <mxCell id="h" value="secret" style="visible=0" vertex="1" parent="1"><mxGeometry width="50" height="30" as="geometry"/></mxCell>
            <mxCell id="folded" vertex="1" parent="1" collapsed="1"><mxGeometry x="0" y="200" width="50" height="30" as="geometry"/></mxCell>
            <mxCell id="kid" value="hiddenkid" vertex="1" parent="folded"><mxGeometry width="10" height="10" as="geometry"/></mxCell>
        </root></mxGraphModel></diagram></mxfile>"##;
        let render = draw(xml);
        let svg = &render.svg;
        assert!(
            svg.contains("points=\"150,80 190,110 150,140 110,110\""),
            "{svg}"
        );
        assert!(svg.contains("#ffcc00"));
        assert!(svg.contains("Yes &amp; no"));
        assert!(!svg.contains("secret"));
        assert!(!svg.contains("hiddenkid"));
    }

    #[test]
    fn renders_edges_waypoints_labels_and_arrowheads() {
        let xml = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="100" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="e" value="yes" style="edgeStyle=orthogonalEdgeStyle;endArrow=classic;" edge="1" source="a" target="b" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="l" value="mid" style="edgeLabel;html=1;" vertex="1" connectable="0" parent="e"><mxGeometry x="-0.2" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell>
        </root></mxGraphModel></diagram></mxfile>"##;
        let svg = draw(xml).svg;
        assert!(svg.contains("<polyline"), "{svg}");
        assert!(svg.contains("yes"), "{svg}");
        assert!(svg.contains("mid"), "{svg}");
        assert!(svg.contains("<polygon"), "{svg}");
    }

    #[test]
    fn html_labels_render_styles_and_never_script() {
        let xml = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="&lt;b&gt;bold&lt;/b&gt; &lt;i&gt;it&lt;/i&gt;&lt;br&gt;&lt;u&gt;u&lt;/u&gt; &lt;s&gt;s&lt;/s&gt;&lt;script&gt;evil()&lt;/script&gt;&lt;span style=&quot;color:#ff0000;font-size:18px&quot;&gt;red&lt;/span&gt;&lt;ul&gt;&lt;li&gt;one&lt;/li&gt;&lt;/ul&gt;" style="html=1;fillColor=#ffffff;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="300" height="120" as="geometry"/></mxCell>
        </root></mxGraphModel></diagram></mxfile>"##;
        let svg = draw(xml).svg;
        assert!(svg.contains("font-weight=\"bold\""), "{svg}");
        assert!(svg.contains("font-style=\"italic\""), "{svg}");
        assert!(svg.contains("underline"), "{svg}");
        assert!(svg.contains("line-through"), "{svg}");
        assert!(svg.contains("#ff0000"), "{svg}");
        assert!(svg.contains("font-size=\"18\""), "{svg}");
        assert!(svg.contains("one"), "{svg}");
        assert!(!svg.contains("evil"));
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("javascript:"));
    }

    #[test]
    fn unknown_shapes_and_external_images_use_fallbacks_with_warnings() {
        let xml = r##"<mxfile><diagram id="p" name="P"><mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="Lambda" style="shape=mxgraph.aws4.lambda;fillColor=#ff9900;" vertex="1" parent="1"><mxGeometry x="0" y="0" width="80" height="50" as="geometry"/></mxCell>
            <mxCell id="b" value="Pic" style="shape=image;image=https://example.com/x.png;" vertex="1" parent="1"><mxGeometry x="100" y="0" width="80" height="50" as="geometry"/></mxCell>
            <mxCell id="c" value="Inline" style="shape=image;image=data:image/png;base64,iVBORw0KGgo=;" vertex="1" parent="1"><mxGeometry x="200" y="0" width="80" height="50" as="geometry"/></mxCell>
        </root></mxGraphModel></diagram></mxfile>"##;
        let render = draw(xml);
        assert!(render.unsupported_shapes >= 1);
        assert!(render.svg.contains("<rect"), "{}", render.svg);
        assert!(render.svg.contains("Lambda"));
        assert!(render.svg.contains("<image"), "{}", render.svg);
        assert!(!render.svg.contains("example.com"), "{}", render.svg);
        assert!(!render.warnings.is_empty());
    }

    #[test]
    fn multi_page_renders_each_page_independently() {
        let xml = r##"<mxfile><diagram id="p1" name="One"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="a" value="First" vertex="1" parent="1"><mxGeometry width="40" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram><diagram id="p2" name="Two"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="b" value="Second" vertex="1" parent="1"><mxGeometry width="40" height="40" as="geometry"/></mxCell></root></mxGraphModel></diagram></mxfile>"##;
        let doc = DrawioDocument::parse(xml.as_bytes()).unwrap();
        let first = render_page_svg(&doc, 0).unwrap();
        let second = render_page_svg(&doc, 1).unwrap();
        assert!(first.contains("First") && !first.contains("Second"));
        assert!(second.contains("Second") && !second.contains("First"));
        assert!(matches!(
            render_page_svg(&doc, 2),
            Err(DrawioError::InvalidEdit(_))
        ));
    }
}
