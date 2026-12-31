//! The inspectable diagram returned by [`crate::parse`] (D164, `REQ-DGM-6`).

use mermaid_rs_renderer::ir::XYSeriesKind;
use mermaid_rs_renderer::{DiagramKind, Direction, Graph, Layout, NodeShape};

use crate::capability::{DiagramCapabilities, capabilities_for_source};
use crate::error::EditorError;
use crate::source;
use crate::view::{DiagramDetails, FormSpec, edge_key, node_key};

/// All 23 diagram kinds the renderer in `mermaid-rs-renderer` 0.3.1 supports (`D164(a)`).
pub const ALL_KINDS: [DiagramKind; 23] = [
    DiagramKind::Flowchart,
    DiagramKind::Class,
    DiagramKind::State,
    DiagramKind::Sequence,
    DiagramKind::Er,
    DiagramKind::Pie,
    DiagramKind::Mindmap,
    DiagramKind::Journey,
    DiagramKind::Timeline,
    DiagramKind::Gantt,
    DiagramKind::Requirement,
    DiagramKind::GitGraph,
    DiagramKind::C4,
    DiagramKind::Sankey,
    DiagramKind::Quadrant,
    DiagramKind::ZenUML,
    DiagramKind::Block,
    DiagramKind::Packet,
    DiagramKind::Kanban,
    DiagramKind::Architecture,
    DiagramKind::Radar,
    DiagramKind::Treemap,
    DiagramKind::XYChart,
];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(self, point: Point) -> bool {
        point.x >= self.x
            && point.x <= self.x + self.width
            && point.y >= self.y
            && point.y <= self.y + self.height
    }

    pub fn center(self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    /// Routed polyline in layout coordinates, in draw order.
    pub points: Vec<Point>,
    pub directed: bool,
}

/// What is under a pointer position, with the index into [`Diagram::nodes`] or [`Diagram::edges`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    None,
    Node(usize),
    Edge(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartProperty {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartEntry {
    pub label: String,
    pub value: Option<String>,
}

/// The non-graph representation used by chart-shaped diagrams, for property panels and visual
/// controls (D164(a)). Mermaid lays diagrams out itself; nodes are never dragged (D175).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartView {
    pub title: Option<String>,
    pub properties: Vec<ChartProperty>,
    pub entries: Vec<ChartEntry>,
}

#[derive(Debug, Clone)]
pub struct Diagram {
    pub source: String,
    pub kind: DiagramKind,
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub width: f32,
    pub height: f32,
    chart: ChartView,
    /// What can be edited for this kind, including source-only notices detected in the source.
    pub capabilities: DiagramCapabilities,
    /// Structured per-kind view (kept along with the renderer's graph and layout).
    pub details: DiagramDetails,
    graph: Graph,
    layout: Layout,
}

impl Diagram {
    pub(crate) fn from_parts(source: &str, graph: &Graph, layout: &Layout) -> Self {
        let nodes = layout
            .nodes
            .values()
            .filter(|node| !node.hidden)
            .map(|node| Node {
                id: node.id.clone(),
                label: node.label.lines.join("\n"),
                shape: node.shape,
                rect: Rect {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                },
            })
            .collect();
        let edges = layout
            .edges
            .iter()
            .map(|edge| Edge {
                from: edge.from.clone(),
                to: edge.to.clone(),
                label: edge.label.as_ref().map(|label| label.lines.join("\n")),
                points: edge.points.iter().map(|&(x, y)| Point { x, y }).collect(),
                directed: edge.directed,
            })
            .collect();
        let chart = chart_view(source, graph);
        let capabilities = capabilities_for_source(graph.kind, source);
        let details = crate::kinds::build_details(source, graph, layout);
        Self {
            source: source.to_string(),
            kind: graph.kind,
            direction: graph.direction,
            nodes,
            edges,
            width: layout.width,
            height: layout.height,
            chart,
            capabilities,
            details,
            graph: graph.clone(),
            layout: layout.clone(),
        }
    }

    /// The renderer's parsed graph IR retained for verification and structured views.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The renderer's layout retained for geometry introspection.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The capability description for this parsed diagram.
    pub fn capabilities(&self) -> &DiagramCapabilities {
        &self.capabilities
    }

    /// The structured per-kind view.
    pub fn details(&self) -> &DiagramDetails {
        &self.details
    }

    /// The selection key scheme: Flowchart nodes keep their node id for compatibility with
    /// existing callers; edges use `edge:<index>`; other kinds use their structured keys.
    pub fn selection_key_for_node(&self, id: &str) -> String {
        if self.kind == DiagramKind::Flowchart {
            node_key(&Node {
                id: id.to_string(),
                label: String::new(),
                shape: NodeShape::Rectangle,
                rect: Rect::default(),
            })
        } else {
            id.to_string()
        }
    }

    pub fn selection_key_for_edge(&self, index: usize) -> String {
        edge_key(index)
    }

    /// A generic form description for the current selection, if the kind has one.
    pub fn selection_form(&self, key: &str) -> Option<FormSpec> {
        crate::kinds::selection_form(self, key)
    }

    /// Convert submitted form values into a typed edit without mutating source. Validation lives
    /// in the model so the UI and tests share it.
    pub fn form_edit(
        &self,
        key: &str,
        values: &[(String, String)],
    ) -> Result<crate::Edit, EditorError> {
        crate::kinds::form_edit(self, key, values)
    }

    /// Apply submitted form values through the edit pipeline.
    pub fn apply_form(
        &self,
        key: &str,
        values: &[(String, String)],
    ) -> Result<crate::ApplyResult, EditorError> {
        let edit = self.form_edit(key, values)?;
        crate::apply_edit(&self.source, &edit)
    }

    /// Default `Add item` edit for the active kind (used by the capability-aware toolbar).
    pub fn default_add_edit(&self, selected: Option<&str>) -> Option<crate::Edit> {
        crate::kinds::default_add_edit(self, selected)
    }

    /// Default `Add relationship` edit for the active kind.
    pub fn default_add_relation_edit(&self, selected: Option<&str>) -> Option<crate::Edit> {
        crate::kinds::default_add_relation_edit(self, selected)
    }

    /// The `Add node connected from …` edit for the active kind and source node (the toolbar's
    /// selected-node action and the canvas socket drag-to-spawn). Returns `None` when the kind has
    /// no relation-capable node editing or the source is not a node of this diagram.
    pub fn default_connected_add_edit(&self, from: Option<&str>) -> Option<crate::Edit> {
        crate::kinds::default_connected_add_edit(self, from)
    }

    /// Default delete edit for the selected key, when the kind supports it.
    pub fn default_delete_edit(&self, selected: &str) -> Option<crate::Edit> {
        crate::kinds::default_delete_edit(self, selected)
    }

    /// Whether a selection key still exists in this parsed diagram.
    pub fn has_selection_key(&self, key: &str) -> bool {
        self.node(key).is_some()
            || self.details.has_key(key)
            || key.starts_with("edge:")
            || key == "title"
            || key == "x-axis"
            || key == "y-axis"
            || key.starts_with("quadrant:")
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn edge(&self, from: &str, to: &str) -> Option<&Edge> {
        self.edges
            .iter()
            .find(|edge| edge.from == from && edge.to == to)
    }

    /// The topmost node rectangle containing the point, if any.
    pub fn node_at(&self, x: f32, y: f32) -> Option<&Node> {
        let point = Point { x, y };
        self.nodes
            .iter()
            .rev()
            .find(|node| node.rect.contains(point))
    }

    /// Index of the nearest edge whose routed polyline passes within `tolerance` pixels.
    pub fn edge_at_tolerance(&self, x: f32, y: f32, tolerance: f32) -> Option<usize> {
        let point = Point { x, y };
        let tolerance = if tolerance.is_finite() && tolerance >= 0.0 {
            tolerance
        } else {
            6.0
        };
        let mut best: Option<(usize, f64)> = None;
        for (index, edge) in self.edges.iter().enumerate() {
            for pair in edge.points.windows(2) {
                let distance = distance_to_segment(point, pair[0], pair[1]) as f64;
                if distance <= tolerance as f64
                    && best.is_none_or(|(_, previous)| distance < previous)
                {
                    best = Some((index, distance));
                }
            }
        }
        best.map(|(index, _)| index)
    }

    pub fn edge_at(&self, x: f32, y: f32) -> Option<usize> {
        self.edge_at_tolerance(x, y, 6.0)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Hit {
        if let Some(index) = self
            .nodes
            .iter()
            .rposition(|node| node.rect.contains(Point { x, y }))
        {
            Hit::Node(index)
        } else if let Some(index) = self.edge_at(x, y) {
            Hit::Edge(index)
        } else {
            Hit::None
        }
    }

    pub fn chart(&self) -> &ChartView {
        &self.chart
    }

    pub fn chart_properties(&self) -> &[ChartProperty] {
        &self.chart.properties
    }

    /// Whether the renderer produced node boxes and routed edges that can be selected for this kind.
    pub fn supports_visual_nodes(&self) -> bool {
        supports_visual_nodes(self.kind)
    }

    /// Whether targeted source edits of nodes and edges are implemented for this kind (D164(a)).
    pub fn supports_source_node_edits(&self) -> bool {
        supports_source_node_edits(self.kind)
    }
}

/// Graph-shaped kinds: the UI may draw boxes and hit-test routed edges. Mermaid spaces them itself (D175).
pub fn supports_visual_nodes(kind: DiagramKind) -> bool {
    matches!(
        kind,
        DiagramKind::Flowchart
            | DiagramKind::Class
            | DiagramKind::State
            | DiagramKind::Sequence
            | DiagramKind::Er
            | DiagramKind::Mindmap
            | DiagramKind::Requirement
            | DiagramKind::GitGraph
            | DiagramKind::C4
            | DiagramKind::Sankey
            | DiagramKind::Block
            | DiagramKind::Packet
            | DiagramKind::Kanban
            | DiagramKind::Architecture
    )
}

/// The first slice of source editing is flowchart/graph syntax; other kinds have their own
/// syntax and must get their own edit representation before being enabled (an open decision).
pub fn supports_source_node_edits(kind: DiagramKind) -> bool {
    matches!(
        kind,
        DiagramKind::Flowchart
            | DiagramKind::Class
            | DiagramKind::State
            | DiagramKind::Er
            | DiagramKind::Requirement
            | DiagramKind::Mindmap
            | DiagramKind::Sequence
            | DiagramKind::Sankey
            | DiagramKind::Kanban
            | DiagramKind::Architecture
            | DiagramKind::GitGraph
            | DiagramKind::Packet
            | DiagramKind::Treemap
            | DiagramKind::ZenUML
    )
}

fn distance_to_segment(point: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_squared = dx * dx + dy * dy;
    if !length_squared.is_finite() || length_squared <= f32::EPSILON {
        return ((point.x - a.x).powi(2) + (point.y - a.y).powi(2)).sqrt();
    }
    let t = (((point.x - a.x) * dx + (point.y - a.y) * dy) / length_squared).clamp(0.0, 1.0);
    let nearest = Point {
        x: a.x + t * dx,
        y: a.y + t * dy,
    };
    ((point.x - nearest.x).powi(2) + (point.y - nearest.y).powi(2)).sqrt()
}

fn chart_view(source: &str, graph: &Graph) -> ChartView {
    let mut view = ChartView::default();
    let keys = [
        "title",
        "direction",
        "x-axis",
        "y-axis",
        "axis",
        "quadrant-1",
        "quadrant-2",
        "quadrant-3",
        "quadrant-4",
        "section",
        "dateFormat",
        "showData",
    ];
    for key in keys {
        if let Some((_, value_range)) = source::property_line(source, key)
            && let Some(value) = source.get(value_range)
        {
            view.properties.push(ChartProperty {
                key: key.to_string(),
                value: unquote(value.trim()),
            });
        }
    }
    view.title = view
        .properties
        .iter()
        .find(|property| property.key == "title")
        .map(|property| property.value.clone())
        .or_else(|| {
            let title = match graph.kind {
                DiagramKind::Pie => graph.pie_title.clone(),
                DiagramKind::Gantt => graph.gantt_title.clone(),
                DiagramKind::Journey => graph.journey_title.clone(),
                DiagramKind::Timeline => graph.timeline.title.clone(),
                DiagramKind::XYChart => graph.xychart.title.clone(),
                DiagramKind::Quadrant => graph.quadrant.title.clone(),
                _ => None,
            };
            title.map(|title| unquote(&title))
        });

    match graph.kind {
        DiagramKind::Pie => {
            for slice in &graph.pie_slices {
                view.entries.push(ChartEntry {
                    label: unquote(&slice.label),
                    value: Some(number(slice.value)),
                });
            }
        }
        DiagramKind::Quadrant => {
            for point in &graph.quadrant.points {
                view.entries.push(ChartEntry {
                    label: unquote(&point.label),
                    value: Some(format!("{}, {}", number(point.x), number(point.y))),
                });
            }
        }
        DiagramKind::Gantt => {
            for task in &graph.gantt_tasks {
                view.entries.push(ChartEntry {
                    label: unquote(&task.label),
                    value: task.start.clone().or_else(|| task.duration.clone()),
                });
            }
        }
        DiagramKind::Timeline => {
            for event in &graph.timeline.events {
                for label in &event.events {
                    view.entries.push(ChartEntry {
                        label: unquote(label),
                        value: Some(event.time.clone()),
                    });
                }
            }
        }
        DiagramKind::XYChart => {
            for series in &graph.xychart.series {
                let kind = match series.kind {
                    XYSeriesKind::Bar => "bar",
                    XYSeriesKind::Line => "line",
                };
                let values = series
                    .values
                    .iter()
                    .copied()
                    .map(number)
                    .collect::<Vec<_>>()
                    .join(", ");
                view.entries.push(ChartEntry {
                    label: series.label.clone().unwrap_or_else(|| kind.to_string()),
                    value: Some(values),
                });
            }
        }
        _ => {
            for node in graph.nodes.values() {
                view.entries.push(ChartEntry {
                    label: node.label.clone(),
                    value: Some(node.id.clone()),
                });
            }
        }
    }
    view
}

pub(crate) fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        text[1..text.len() - 1].to_string()
    } else {
        text.to_string()
    }
}

fn number(value: f32) -> String {
    if value.is_finite() && (value - value.round()).abs() < f32::EPSILON {
        (value.round() as i64).to_string()
    } else {
        value.to_string()
    }
}

/// Used by property edits to insert a line after the diagram header (and before the body).
pub(crate) fn header_end(source: &str) -> usize {
    let mut in_frontmatter = false;
    for line in source::lines(source) {
        let text = line.text.trim();
        if text == "---" {
            in_frontmatter = !in_frontmatter;
            continue;
        }
        if in_frontmatter || text.is_empty() || text.starts_with("%%") {
            continue;
        }
        let bytes = source.as_bytes();
        let mut end = line.end;
        if end < bytes.len() && bytes[end] == b'\r' {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'\n' {
            end += 1;
        }
        return end;
    }
    0
}
