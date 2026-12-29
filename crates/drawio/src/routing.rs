//! Edge route calculation: terminals, fixed ports, waypoints, routers, loops and label anchors.
//!
//! Unknown `edgeStyle` values fall back to a straight line through any waypoints and are never
//! rewritten.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use crate::limits::{MAX_DEPTH, MAX_WAYPOINTS};
use crate::model::{Cell, GraphModel, Point, Rect, absolute_rect_of, parent_origin};
use crate::shape::{ShapeKind, perimeter_point, port_point, resolve_shape};
use crate::style::StyleString;

/// The calculated path of an edge in page coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeRoute {
    pub points: Vec<Point>,
    pub curved: bool,
    pub rounded: bool,
    pub self_loop: bool,
}

impl EdgeRoute {
    pub fn is_empty(&self) -> bool {
        self.points.len() < 2
    }
}

/// The router family named by `edgeStyle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Router {
    Straight,
    Orthogonal,
    Elbow,
    EntityRelation,
    Segment,
    Loop,
    SideToSide,
    TopToBottom,
    Unknown,
}

pub fn router_of(style: &StyleString) -> Router {
    match style.get("edgeStyle") {
        None | Some("") => Router::Straight,
        Some("orthogonalEdgeStyle") => Router::Orthogonal,
        Some("elbowEdgeStyle") => Router::Elbow,
        Some("entityRelationEdgeStyle") => Router::EntityRelation,
        Some("segmentEdgeStyle") => Router::Segment,
        Some("loopEdgeStyle") => Router::Loop,
        Some("sideToSideEdgeStyle") => Router::SideToSide,
        Some("topToBottomEdgeStyle") => Router::TopToBottom,
        Some(_) => Router::Unknown,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

struct Terminal {
    rect: Option<Rect>,
    shape: Option<ShapeKind>,
    free: Option<Point>,
}

/// The waypoints of an edge in page coordinates: geometry `<Array as="points">` when present,
/// otherwise draw.io's legacy style `points=[[x,y],...]`, both shifted by the edge parent origin.
pub fn edge_waypoints(graph: &GraphModel, edge: &Cell) -> Vec<Point> {
    let (ox, oy) = parent_origin(graph, edge);
    let shift = |p: Point| (p.0 + ox, p.1 + oy);
    let geom = edge.geometry();
    let mut waypoints: Vec<Point> = geom.waypoints.iter().copied().map(shift).collect();
    if waypoints.is_empty()
        && let Some(points) = parse_style_points(edge.style().get("points"))
    {
        waypoints.extend(points.into_iter().map(shift));
    }
    if waypoints.len() > MAX_WAYPOINTS {
        waypoints.truncate(MAX_WAYPOINTS);
    }
    waypoints
}

/// Calculate the path of an edge cell, preserving finite coordinates only.
pub fn route_edge(graph: &GraphModel, edge: &Cell) -> EdgeRoute {
    let style = edge.style();
    let geom = edge.geometry();
    let (ox, oy) = parent_origin(graph, edge);
    let shift = |p: Point| (p.0 + ox, p.1 + oy);
    let source_id = edge.source().unwrap_or("");
    let target_id = edge.target().unwrap_or("");

    let source_cell = if source_id.is_empty() {
        None
    } else {
        graph.cell(source_id).filter(|c| c.is_vertex())
    };
    let target_cell = if target_id.is_empty() {
        None
    } else {
        graph.cell(target_id).filter(|c| c.is_vertex())
    };
    let source_rect = source_cell.and_then(|c| absolute_rect_of(graph, c.id()));
    let target_rect = target_cell.and_then(|c| absolute_rect_of(graph, c.id()));
    let source_shape = source_cell
        .map(|c| resolve_shape(&c.style()))
        .unwrap_or(ShapeKind::Rectangle);
    let target_shape = target_cell
        .map(|c| resolve_shape(&c.style()))
        .unwrap_or(ShapeKind::Rectangle);

    let source = Terminal {
        rect: source_rect,
        shape: Some(source_shape),
        free: geom.source_point.map(shift),
    };
    let target = Terminal {
        rect: target_rect,
        shape: Some(target_shape),
        free: geom.target_point.map(shift),
    };

    // A self-loop needs both ends on the same box.
    let self_loop = !source_id.is_empty() && source_id == target_id && source_rect.is_some();
    if self_loop {
        let rect = source_rect.unwrap();
        let points = self_loop_points(rect);
        return EdgeRoute {
            points,
            curved: style.is_on("curved"),
            rounded: style.is_on("rounded"),
            self_loop: true,
        };
    }

    let exit = port(&style, "exitX", "exitY", "exitDx", "exitDy");
    let entry = port(&style, "entryX", "entryY", "entryDx", "entryDy");

    let source_point = match (&source.rect, exit) {
        (Some(rect), Some((fx, fy, dx, dy))) => {
            let kind = source.shape.clone().unwrap_or(ShapeKind::Rectangle);
            Some(port_point(&kind, *rect, fx, fy, dx, dy))
        }
        (None, _) => source.free,
        _ => None,
    };
    let target_point = match (&target.rect, entry) {
        (Some(rect), Some((fx, fy, dx, dy))) => {
            let kind = target.shape.clone().unwrap_or(ShapeKind::Rectangle);
            Some(port_point(&kind, *rect, fx, fy, dx, dy))
        }
        (None, _) => target.free,
        _ => None,
    };

    // Waypoints: geometry array plus legacy style `points=[[x,y],...]`.
    let waypoints = edge_waypoints(graph, edge);

    let router = router_of(&style);
    let (start, end, start_side, end_side) = match (source.rect, target.rect) {
        (Some(sr), Some(tr)) => {
            let (ss, es) = default_sides(sr, tr, router);
            let start = source_point.unwrap_or_else(|| {
                let kind = source.shape.clone().unwrap_or(ShapeKind::Rectangle);
                side_point(&kind, sr, ss)
            });
            let end = target_point.unwrap_or_else(|| {
                let kind = target.shape.clone().unwrap_or(ShapeKind::Rectangle);
                side_point(&kind, tr, es)
            });
            (Some(start), Some(end), Some(ss), Some(es))
        }
        _ => {
            let start = source_point
                .or_else(|| source.rect.map(|r| r.centre()))
                .or(source.free);
            let end = target_point
                .or_else(|| target.rect.map(|r| r.centre()))
                .or(target.free);
            (start, end, None, None)
        }
    };
    let (Some(start), Some(end)) = (start, end) else {
        return EdgeRoute {
            points: Vec::new(),
            curved: style.is_on("curved"),
            rounded: style.is_on("rounded"),
            self_loop: false,
        };
    };

    let mut points: Vec<Point> = Vec::new();
    points.push(start);
    if waypoints.is_empty() {
        match router {
            Router::Straight | Router::Segment | Router::Unknown | Router::Loop => {
                points.push(end);
            }
            Router::Orthogonal
            | Router::SideToSide
            | Router::TopToBottom
            | Router::Elbow
            | Router::EntityRelation => {
                let mut middle = orthogonal_route(
                    source.rect,
                    target.rect,
                    start,
                    end,
                    start_side.unwrap_or(Side::Right),
                    end_side.unwrap_or(Side::Left),
                    router,
                );
                points.append(&mut middle);
                points.push(end);
            }
        }
    } else {
        // Route through every waypoint, adding elbows for orthogonal routers when a segment is
        // diagonal.
        let orthogonal = matches!(
            router,
            Router::Orthogonal
                | Router::Elbow
                | Router::EntityRelation
                | Router::SideToSide
                | Router::TopToBottom
        );
        let mut previous = start;
        for point in waypoints {
            if orthogonal
                && (previous.0 - point.0).abs() > 0.01
                && (previous.1 - point.1).abs() > 0.01
            {
                let mid = if matches!(start_side, Some(Side::Left | Side::Right)) {
                    (point.0, previous.1)
                } else {
                    (previous.0, point.1)
                };
                points.push(mid);
            }
            points.push(point);
            previous = point;
        }
        let last = *points.last().unwrap_or(&start);
        if orthogonal && (last.0 - end.0).abs() > 0.01 && (last.1 - end.1).abs() > 0.01 {
            let mid = if matches!(end_side, Some(Side::Left | Side::Right)) {
                (end.0, last.1)
            } else {
                (last.0, end.1)
            };
            points.push(mid);
        }
        points.push(end);
    }
    let points = dedupe(points);
    let points = if points.len() <= MAX_WAYPOINTS + 2 {
        points
    } else {
        points.into_iter().take(MAX_WAYPOINTS + 2).collect()
    };
    EdgeRoute {
        points,
        curved: style.is_on("curved"),
        rounded: style.is_on("rounded"),
        self_loop: false,
    }
}

fn port(style: &StyleString, x: &str, y: &str, dx: &str, dy: &str) -> Option<(f64, f64, f64, f64)> {
    let fx = style
        .get(x)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())?;
    let fy = style
        .get(y)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())?;
    let dx = style
        .get(dx)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or(0.0);
    let dy = style
        .get(dy)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or(0.0);
    Some((fx, fy, dx, dy))
}

fn side_point(kind: &ShapeKind, rect: Rect, side: Side) -> Point {
    let (fx, fy) = match side {
        Side::Left => (0.0, 0.5),
        Side::Right => (1.0, 0.5),
        Side::Top => (0.5, 0.0),
        Side::Bottom => (0.5, 1.0),
    };
    match kind {
        ShapeKind::Ellipse | ShapeKind::DoubleEllipse | ShapeKind::Cloud | ShapeKind::Rhombus => {
            let base = (rect.x + rect.width * fx, rect.y + rect.height * fy);
            let centre = rect.centre();
            let direction = (
                (base.0 - centre.0).signum() * rect.width.max(1.0),
                (base.1 - centre.1).signum() * rect.height.max(1.0),
            );
            // Use a far point so the perimeter point is the extreme point on that side.
            let far = (base.0 + direction.0, base.1 + direction.1);
            let _ = far;
            perimeter_point(kind, rect, base)
        }
        _ => (rect.x + rect.width * fx, rect.y + rect.height * fy),
    }
}

fn default_sides(sr: Rect, tr: Rect, router: Router) -> (Side, Side) {
    match router {
        Router::SideToSide => {
            if tr.x >= sr.x {
                (Side::Right, Side::Left)
            } else {
                (Side::Left, Side::Right)
            }
        }
        Router::TopToBottom => {
            if tr.y >= sr.y {
                (Side::Bottom, Side::Top)
            } else {
                (Side::Top, Side::Bottom)
            }
        }
        _ => {
            let horizontal_gap = if tr.x >= sr.right() {
                Some((Side::Right, Side::Left))
            } else if sr.x >= tr.right() {
                Some((Side::Left, Side::Right))
            } else {
                None
            };
            let vertical_gap = if tr.y >= sr.bottom() {
                Some((Side::Bottom, Side::Top))
            } else if sr.y >= tr.bottom() {
                Some((Side::Top, Side::Bottom))
            } else {
                None
            };
            match (horizontal_gap, vertical_gap) {
                (Some(h), None) => h,
                (None, Some(v)) => v,
                (Some(h), Some(v)) => {
                    let hdist = if tr.x >= sr.right() {
                        tr.x - sr.right()
                    } else {
                        sr.x - tr.right()
                    };
                    let vdist = if tr.y >= sr.bottom() {
                        tr.y - sr.bottom()
                    } else {
                        sr.y - tr.bottom()
                    };
                    if hdist >= vdist { h } else { v }
                }
                (None, None) => {
                    let s = sr.centre();
                    let t = tr.centre();
                    let dx = t.0 - s.0;
                    let dy = t.1 - s.1;
                    if dx.abs() >= dy.abs() {
                        if dx >= 0.0 {
                            (Side::Right, Side::Left)
                        } else {
                            (Side::Left, Side::Right)
                        }
                    } else if dy >= 0.0 {
                        (Side::Bottom, Side::Top)
                    } else {
                        (Side::Top, Side::Bottom)
                    }
                }
            }
        }
    }
}

fn side_horizontal(side: Side) -> bool {
    matches!(side, Side::Left | Side::Right)
}

fn orthogonal_route(
    source: Option<Rect>,
    target: Option<Rect>,
    start: Point,
    end: Point,
    sside: Side,
    eside: Side,
    router: Router,
) -> Vec<Point> {
    // Directly aligned endpoints need no elbow.
    if (start.0 - end.0).abs() < 0.01 || (start.1 - end.1).abs() < 0.01 {
        return Vec::new();
    }
    if router == Router::Elbow {
        let bend = if side_horizontal(sside) {
            (end.0, start.1)
        } else {
            (start.0, end.1)
        };
        return vec![bend];
    }
    if router == Router::EntityRelation {
        // Entity-relationship lines leave horizontally and run straight to the target row.
        if side_horizontal(sside) {
            return vec![(end.0, start.1)];
        }
        return vec![(start.0, end.1)];
    }
    if let (Some(sr), Some(tr)) = (source, target) {
        // Horizontal gap between boxes.
        let horizontal = if tr.x >= sr.right() {
            Some((tr.x - sr.right()) / 2.0 + sr.right())
        } else if sr.x >= tr.right() {
            Some((sr.x - tr.right()) / 2.0 + tr.right())
        } else {
            None
        };
        let vertical = if tr.y >= sr.bottom() {
            Some((tr.y - sr.bottom()) / 2.0 + sr.bottom())
        } else if sr.y >= tr.bottom() {
            Some((sr.y - tr.bottom()) / 2.0 + tr.bottom())
        } else {
            None
        };
        let _ = horizontal;
        let _ = vertical;
    }
    if router == Router::SideToSide || (side_horizontal(sside) && side_horizontal(eside)) {
        let mid_x = (start.0 + end.0) / 2.0;
        return vec![(mid_x, start.1), (mid_x, end.1)];
    }
    if router == Router::TopToBottom || (!side_horizontal(sside) && !side_horizontal(eside)) {
        let mid_y = (start.1 + end.1) / 2.0;
        return vec![(start.0, mid_y), (end.0, mid_y)];
    }
    if side_horizontal(sside) {
        vec![(end.0, start.1)]
    } else {
        vec![(start.0, end.1)]
    }
}

fn self_loop_points(rect: Rect) -> Vec<Point> {
    let right = rect.x + rect.width;
    let top = rect.y;
    let span = (rect.width.max(rect.height) * 0.35).clamp(18.0, 80.0);
    vec![
        (right, rect.y + rect.height * 0.3),
        (right + span, rect.y + rect.height * 0.3),
        (right + span, top - span),
        (rect.x + rect.width * 0.65, top - span),
        (rect.x + rect.width * 0.65, top),
    ]
}

fn parse_style_points(raw: Option<&str>) -> Option<Vec<Point>> {
    let raw = raw?.trim();
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    let mut points = Vec::new();
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i] != b'[' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i + 1;
        let end = inner[start..].find(']')? + start;
        let pair = &inner[start..end];
        let (x, y) = pair.split_once(',')?;
        let x = x.trim().parse::<f64>().ok().filter(|n| n.is_finite())?;
        let y = y.trim().parse::<f64>().ok().filter(|n| n.is_finite())?;
        points.push((x, y));
        if points.len() >= MAX_WAYPOINTS {
            break;
        }
        i = end + 1;
    }
    if points.is_empty() {
        None
    } else {
        Some(points)
    }
}

fn dedupe(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for p in points {
        if !p.0.is_finite() || !p.1.is_finite() {
            continue;
        }
        if let Some(last) = out.last()
            && (last.0 - p.0).abs() < 0.05
            && (last.1 - p.1).abs() < 0.05
        {
            continue;
        }
        out.push(p);
    }
    out
}

/// The point at `part` (0..=1) of the route's length.
pub fn point_along(points: &[Point], part: f64) -> Point {
    if points.is_empty() {
        return (0.0, 0.0);
    }
    if points.len() == 1 {
        return points[0];
    }
    let length = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
    let total: f64 = points.windows(2).map(|w| length(w[0], w[1])).sum();
    let mut left = total * part.clamp(0.0, 1.0);
    for w in points.windows(2) {
        let step = length(w[0], w[1]);
        if step >= left && step > 0.0 {
            let f = left / step;
            return (
                w[0].0 + (w[1].0 - w[0].0) * f,
                w[0].1 + (w[1].1 - w[0].1) * f,
            );
        }
        left -= step;
    }
    *points.last().unwrap_or(&(0.0, 0.0))
}

/// Compute the anchor of an edge label. `x` runs from -1 (source) to 1 (target); `y` and
/// `offset` shift the label perpendicular/parallel to the path in pixels.
pub fn label_anchor(points: &[Point], x: f64, y: f64, offset: Option<Point>) -> Point {
    let part = ((x + 1.0) / 2.0).clamp(0.0, 1.0);
    let mut at = point_along(points, part);
    if let Some(offset) = offset {
        at = (at.0 + offset.0, at.1 + offset.1);
    }
    if y != 0.0 {
        if let Some(dir) = direction_at(points, part) {
            at = (at.0 - dir.1 * y, at.1 + dir.0 * y);
        } else {
            at = (at.0, at.1 + y);
        }
    }
    at
}

fn direction_at(points: &[Point], part: f64) -> Option<Point> {
    if points.len() < 2 {
        return None;
    }
    let length = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
    let total: f64 = points.windows(2).map(|w| length(w[0], w[1])).sum();
    let mut left = total * part.clamp(0.0, 1.0);
    for w in points.windows(2) {
        let step = length(w[0], w[1]);
        if step >= left && step > 0.0 {
            return Some(((w[1].0 - w[0].0) / step, (w[1].1 - w[0].1) / step));
        }
        left -= step;
    }
    let [a, b] = points[points.len() - 2..] else {
        return None;
    };
    let step = length(a, b);
    (step > 0.0).then(|| ((b.0 - a.0) / step, (b.1 - a.1) / step))
}

/// Sample a route into a smooth polyline for `curved=1`.
pub fn curved_points(points: &[Point], steps: usize) -> Vec<Point> {
    if points.len() < 3 || steps < 2 {
        return points.to_vec();
    }
    let steps = steps.clamp(2, 16);
    let mut out = Vec::new();
    out.push(points[0]);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

/// Shortest distance from a point to a polyline.
pub fn distance_to_polyline(points: &[Point], point: Point) -> f64 {
    if points.len() < 2 {
        return points
            .first()
            .map(|p| (p.0 - point.0).hypot(p.1 - point.1))
            .unwrap_or(f64::INFINITY);
    }
    let mut best = f64::INFINITY;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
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
        best = best.min((px - point.0).hypot(py - point.1));
    }
    best
}

/// Compute the anchor point for a child label cell parented to an edge.
pub fn child_label_anchor(graph: &GraphModel, label: &Cell, edge: &Cell) -> Point {
    let route = route_edge(graph, edge);
    let geom = label.geometry();
    label_anchor(&route.points, geom.x, geom.y, geom.offset)
}

#[allow(dead_code)]
fn depth_guard() -> usize {
    MAX_DEPTH
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DrawioDocument;

    fn sample() -> DrawioDocument {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="0" y="0" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="200" y="100" width="40" height="40" as="geometry"/></mxCell>
            <mxCell id="e1" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e2" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.5;entryX=0;entryY=0.5;"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="120" y="20"/><mxPoint x="120" y="140"/></Array></mxGeometry></mxCell>
            <mxCell id="e3" edge="1" source="a" target="a" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e4" edge="1" parent="1" style="edgeStyle=unknownRouter"><mxGeometry relative="1" as="geometry"><mxPoint x="10" y="10" as="sourcePoint"/><mxPoint x="80" y="60" as="targetPoint"/></mxGeometry></mxCell>
        </root></mxGraphModel>"#;
        DrawioDocument::parse(xml.as_bytes()).expect("parses")
    }

    #[test]
    fn routes_orthogonal_ports_waypoints_loops_and_unknown_routers() {
        let doc = sample();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        let e1 = route_edge(graph, graph.cell("e1").unwrap());
        assert_eq!(e1.points.first(), Some(&(40.0, 20.0)));
        assert_eq!(e1.points.last(), Some(&(200.0, 120.0)));
        assert!(e1.points.len() >= 4);
        let e2 = route_edge(graph, graph.cell("e2").unwrap());
        assert!(e2.points.contains(&(120.0, 20.0)));
        assert!(e2.points.contains(&(120.0, 140.0)));
        let e3 = route_edge(graph, graph.cell("e3").unwrap());
        assert!(e3.self_loop);
        assert!(e3.points.len() >= 4);
        let e4 = route_edge(graph, graph.cell("e4").unwrap());
        assert_eq!(e4.points, vec![(10.0, 10.0), (80.0, 60.0)]);
    }

    #[test]
    fn label_anchor_interpolates_along_the_path() {
        let points = vec![(0.0, 0.0), (100.0, 0.0)];
        assert_eq!(point_along(&points, 0.5), (50.0, 0.0));
        let at = label_anchor(&points, 0.0, 10.0, None);
        assert!((at.0 - 50.0).abs() < 0.01);
        assert!((at.1 - 10.0).abs() < 0.01);
        let at = label_anchor(&points, 1.0, 0.0, None);
        assert_eq!(at, (100.0, 0.0));
    }
}
