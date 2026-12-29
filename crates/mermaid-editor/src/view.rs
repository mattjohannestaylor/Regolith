//! Structured per-kind views, selection keys and form descriptions (guimermaid ticket, P0).
//!
//! The renderer's layout IR is the source of geometry; these views add byte spans and the fields the
//! renderer flattens into labels, recovered by the per-kind scanners in `kinds/`.

use mermaid_rs_renderer::DiagramKind;

use crate::model::{Node, Rect};

/// A byte range in the Mermaid source. `line` is the 1-based line of `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpan {
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

impl SourceSpan {
    pub fn new(start: usize, end: usize, line: usize) -> Self {
        Self { start, end, line }
    }
}

/// Geometry copied from the renderer's layout when it provides one for the item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ItemGeometry {
    pub fn from_rect(rect: Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// A generic item row, used by views whose fields are all source-level details.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewItem {
    pub key: String,
    pub label: String,
    /// Short kind/family tag used by the list panel and logging (`class`, `slice`, `message`).
    pub item_kind: String,
    pub fields: Vec<(String, String)>,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

impl ViewItem {
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GraphView {
    pub items: Vec<ViewItem>,
    pub subgraphs: Vec<ViewItem>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClassItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub annotation: Option<String>,
    pub members: Vec<String>,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClassRelationItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub token: String,
    pub label: Option<String>,
    pub from_multiplicity: Option<String>,
    pub to_multiplicity: Option<String>,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClassView {
    pub classes: Vec<ClassItem>,
    pub relations: Vec<ClassRelationItem>,
}

impl ClassView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for class in &self.classes {
            out.push(ViewItem {
                key: class.key.clone(),
                label: class.label.clone(),
                item_kind: "class".to_string(),
                fields: vec![
                    ("id".to_string(), class.id.clone()),
                    ("label".to_string(), class.label.clone()),
                    (
                        "annotation".to_string(),
                        class.annotation.clone().unwrap_or_default(),
                    ),
                ],
                span: class.span,
                geometry: class.geometry,
            });
        }
        for relation in &self.relations {
            out.push(ViewItem {
                key: relation.key.clone(),
                label: format!("{} {} {}", relation.from, relation.token, relation.to),
                item_kind: "relation".to_string(),
                fields: vec![
                    ("from".to_string(), relation.from.clone()),
                    ("to".to_string(), relation.to.clone()),
                    ("kind".to_string(), relation.token.clone()),
                    (
                        "label".to_string(),
                        relation.label.clone().unwrap_or_default(),
                    ),
                ],
                span: relation.span,
                geometry: None,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub descriptions: Vec<String>,
    pub kind: String,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateTransitionItem {
    pub key: String,
    pub index: usize,
    /// Endpoint id, or `[*]` for the start/end pseudo-state.
    pub from: String,
    /// Endpoint id, or `[*]` for the start/end pseudo-state.
    pub to: String,
    pub label: Option<String>,
    pub dotted: bool,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateNoteItem {
    pub key: String,
    pub index: usize,
    pub target: String,
    pub side: String,
    pub text: String,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateView {
    pub states: Vec<StateItem>,
    pub transitions: Vec<StateTransitionItem>,
    pub notes: Vec<StateNoteItem>,
}

impl StateView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for state in &self.states {
            out.push(ViewItem {
                key: state.key.clone(),
                label: state.label.clone(),
                item_kind: "state".to_string(),
                fields: vec![
                    ("id".to_string(), state.id.clone()),
                    ("label".to_string(), state.label.clone()),
                    ("description".to_string(), state.descriptions.join(" ")),
                    ("kind".to_string(), state.kind.clone()),
                ],
                span: state.span,
                geometry: state.geometry,
            });
        }
        for transition in &self.transitions {
            out.push(ViewItem {
                key: transition.key.clone(),
                label: format!("{} -> {}", transition.from, transition.to),
                item_kind: "transition".to_string(),
                fields: vec![
                    ("from".to_string(), transition.from.clone()),
                    ("to".to_string(), transition.to.clone()),
                    (
                        "label".to_string(),
                        transition.label.clone().unwrap_or_default(),
                    ),
                    ("dotted".to_string(), transition.dotted.to_string()),
                ],
                span: transition.span,
                geometry: None,
            });
        }
        for note in &self.notes {
            out.push(ViewItem {
                key: note.key.clone(),
                label: note.text.clone(),
                item_kind: "note".to_string(),
                fields: vec![
                    ("target".to_string(), note.target.clone()),
                    ("side".to_string(), note.side.clone()),
                    ("text".to_string(), note.text.clone()),
                ],
                span: note.span,
                geometry: note.geometry,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErAttribute {
    pub attr_type: String,
    pub name: String,
    pub keys: Vec<String>,
    pub comment: Option<String>,
    pub raw: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErEntityItem {
    pub key: String,
    pub name: String,
    pub attributes: Vec<ErAttribute>,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErRelationshipItem {
    pub key: String,
    pub index: usize,
    pub left: String,
    pub right: String,
    pub left_cardinality: String,
    pub right_cardinality: String,
    pub identifying: bool,
    pub label: Option<String>,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErView {
    pub entities: Vec<ErEntityItem>,
    pub relationships: Vec<ErRelationshipItem>,
}

impl ErView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for entity in &self.entities {
            out.push(ViewItem {
                key: entity.key.clone(),
                label: entity.name.clone(),
                item_kind: "entity".to_string(),
                fields: vec![
                    ("name".to_string(), entity.name.clone()),
                    (
                        "attributes".to_string(),
                        entity
                            .attributes
                            .iter()
                            .map(|a| a.raw.clone())
                            .collect::<Vec<_>>()
                            .join("; "),
                    ),
                ],
                span: entity.span,
                geometry: entity.geometry,
            });
        }
        for relation in &self.relationships {
            out.push(ViewItem {
                key: relation.key.clone(),
                label: format!("{} -> {}", relation.left, relation.right),
                item_kind: "relationship".to_string(),
                fields: vec![
                    ("left".to_string(), relation.left.clone()),
                    ("right".to_string(), relation.right.clone()),
                    (
                        "left_cardinality".to_string(),
                        relation.left_cardinality.clone(),
                    ),
                    (
                        "right_cardinality".to_string(),
                        relation.right_cardinality.clone(),
                    ),
                    ("identifying".to_string(), relation.identifying.to_string()),
                    (
                        "label".to_string(),
                        relation.label.clone().unwrap_or_default(),
                    ),
                ],
                span: relation.span,
                geometry: None,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequirementNodeItem {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub fields: Vec<(String, String)>,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequirementRelationItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RequirementView {
    pub nodes: Vec<RequirementNodeItem>,
    pub relations: Vec<RequirementRelationItem>,
}

impl RequirementView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for node in &self.nodes {
            let mut fields = vec![
                ("name".to_string(), node.name.clone()),
                ("kind".to_string(), node.kind.clone()),
            ];
            fields.extend(node.fields.clone());
            out.push(ViewItem {
                key: node.key.clone(),
                label: node.name.clone(),
                item_kind: "requirement".to_string(),
                fields,
                span: node.span,
                geometry: node.geometry,
            });
        }
        for relation in &self.relations {
            out.push(ViewItem {
                key: relation.key.clone(),
                label: format!("{} - {} -> {}", relation.from, relation.kind, relation.to),
                item_kind: "relation".to_string(),
                fields: vec![
                    ("from".to_string(), relation.from.clone()),
                    ("to".to_string(), relation.to.clone()),
                    ("kind".to_string(), relation.kind.clone()),
                ],
                span: relation.span,
                geometry: None,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MindmapItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub shape: String,
    pub level: usize,
    pub parent: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MindmapView {
    pub nodes: Vec<MindmapItem>,
    pub root: Option<String>,
}

impl MindmapView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.nodes
            .iter()
            .map(|node| ViewItem {
                key: node.key.clone(),
                label: node.label.clone(),
                item_kind: "mindmap".to_string(),
                fields: vec![
                    ("id".to_string(), node.id.clone()),
                    ("label".to_string(), node.label.clone()),
                    ("shape".to_string(), node.shape.clone()),
                    ("level".to_string(), node.level.to_string()),
                    (
                        "parent".to_string(),
                        node.parent.clone().unwrap_or_default(),
                    ),
                ],
                span: node.span,
                geometry: node.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceParticipantItem {
    pub key: String,
    pub id: String,
    pub label: Option<String>,
    pub kind: String,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceMessageItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub style: String,
    pub activation: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceNoteItem {
    pub key: String,
    pub index: usize,
    pub position: String,
    pub targets: Vec<String>,
    pub text: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SequenceView {
    pub participants: Vec<SequenceParticipantItem>,
    pub messages: Vec<SequenceMessageItem>,
    pub notes: Vec<SequenceNoteItem>,
    pub frames: Vec<ViewItem>,
    pub boxes: Vec<ViewItem>,
    pub autonumber: Option<usize>,
}

impl SequenceView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for participant in &self.participants {
            out.push(ViewItem {
                key: participant.key.clone(),
                label: participant
                    .label
                    .clone()
                    .unwrap_or_else(|| participant.id.clone()),
                item_kind: "participant".to_string(),
                fields: vec![
                    ("id".to_string(), participant.id.clone()),
                    (
                        "label".to_string(),
                        participant.label.clone().unwrap_or_default(),
                    ),
                    ("kind".to_string(), participant.kind.clone()),
                ],
                span: participant.span,
                geometry: participant.geometry,
            });
        }
        for message in &self.messages {
            out.push(ViewItem {
                key: message.key.clone(),
                label: format!(
                    "{} -> {}: {}",
                    message.from,
                    message.to,
                    message.label.clone().unwrap_or_default()
                ),
                item_kind: "message".to_string(),
                fields: vec![
                    ("from".to_string(), message.from.clone()),
                    ("to".to_string(), message.to.clone()),
                    (
                        "label".to_string(),
                        message.label.clone().unwrap_or_default(),
                    ),
                    ("style".to_string(), message.style.clone()),
                    ("activation".to_string(), message.activation.clone()),
                ],
                span: message.span,
                geometry: None,
            });
        }
        for note in &self.notes {
            out.push(ViewItem {
                key: note.key.clone(),
                label: note.text.clone(),
                item_kind: "note".to_string(),
                fields: vec![
                    ("position".to_string(), note.position.clone()),
                    ("targets".to_string(), note.targets.join(", ")),
                    ("text".to_string(), note.text.clone()),
                ],
                span: note.span,
                geometry: note.geometry,
            });
        }
        out.extend(self.frames.clone());
        out.extend(self.boxes.clone());
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieSliceItem {
    pub key: String,
    pub index: usize,
    pub label: String,
    pub value: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieView {
    pub title: Option<String>,
    pub show_data: bool,
    pub slices: Vec<PieSliceItem>,
}

impl PieView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.slices
            .iter()
            .map(|slice| ViewItem {
                key: slice.key.clone(),
                label: slice.label.clone(),
                item_kind: "slice".to_string(),
                fields: vec![
                    ("label".to_string(), slice.label.clone()),
                    ("value".to_string(), slice.value.clone()),
                ],
                span: slice.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuadrantPointItem {
    pub key: String,
    pub index: usize,
    pub label: String,
    pub x: String,
    pub y: String,
    pub suffix: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuadrantView {
    pub title: Option<String>,
    pub x_left: Option<String>,
    pub x_right: Option<String>,
    pub y_bottom: Option<String>,
    pub y_top: Option<String>,
    pub quadrant_labels: [Option<String>; 4],
    pub points: Vec<QuadrantPointItem>,
}

impl QuadrantView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.points
            .iter()
            .map(|point| ViewItem {
                key: point.key.clone(),
                label: point.label.clone(),
                item_kind: "point".to_string(),
                fields: vec![
                    ("label".to_string(), point.label.clone()),
                    ("x".to_string(), point.x.clone()),
                    ("y".to_string(), point.y.clone()),
                ],
                span: point.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct XYSeriesItem {
    pub key: String,
    pub index: usize,
    pub kind: String,
    pub label: Option<String>,
    pub values: Vec<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct XYChartView {
    pub title: Option<String>,
    pub x_label: Option<String>,
    pub x_categories: Vec<String>,
    pub x_range_form: bool,
    pub y_label: Option<String>,
    pub y_min: Option<String>,
    pub y_max: Option<String>,
    pub series: Vec<XYSeriesItem>,
}

impl XYChartView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.series
            .iter()
            .map(|series| ViewItem {
                key: series.key.clone(),
                label: series.label.clone().unwrap_or_else(|| series.kind.clone()),
                item_kind: "series".to_string(),
                fields: vec![
                    ("kind".to_string(), series.kind.clone()),
                    (
                        "label".to_string(),
                        series.label.clone().unwrap_or_default(),
                    ),
                    ("values".to_string(), series.values.join(", ")),
                ],
                span: series.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GanttTaskItem {
    pub key: String,
    pub index: usize,
    pub id: Option<String>,
    pub label: String,
    pub section: Option<String>,
    pub status: Option<String>,
    pub start: Option<String>,
    pub duration: Option<String>,
    pub after: Option<String>,
    pub raw_tokens: Vec<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GanttView {
    pub title: Option<String>,
    pub sections: Vec<String>,
    pub tasks: Vec<GanttTaskItem>,
}

impl GanttView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.tasks
            .iter()
            .map(|task| ViewItem {
                key: task.key.clone(),
                label: task.label.clone(),
                item_kind: "task".to_string(),
                fields: vec![
                    ("label".to_string(), task.label.clone()),
                    ("id".to_string(), task.id.clone().unwrap_or_default()),
                    (
                        "section".to_string(),
                        task.section.clone().unwrap_or_default(),
                    ),
                    (
                        "status".to_string(),
                        task.status.clone().unwrap_or_default(),
                    ),
                    ("start".to_string(), task.start.clone().unwrap_or_default()),
                    (
                        "duration".to_string(),
                        task.duration.clone().unwrap_or_default(),
                    ),
                    ("after".to_string(), task.after.clone().unwrap_or_default()),
                ],
                span: task.span,
                geometry: task.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimelinePeriodItem {
    pub key: String,
    pub index: usize,
    pub time: String,
    pub events: Vec<String>,
    pub section: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimelineView {
    pub title: Option<String>,
    pub direction: Option<String>,
    pub sections: Vec<String>,
    pub periods: Vec<TimelinePeriodItem>,
    pub standalone_event_lines: Vec<usize>,
}

impl TimelineView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.periods
            .iter()
            .map(|period| ViewItem {
                key: period.key.clone(),
                label: period.time.clone(),
                item_kind: "period".to_string(),
                fields: vec![
                    ("time".to_string(), period.time.clone()),
                    ("events".to_string(), period.events.join(" : ")),
                    (
                        "section".to_string(),
                        period.section.clone().unwrap_or_default(),
                    ),
                ],
                span: period.span,
                geometry: period.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct JourneyTaskItem {
    pub key: String,
    pub index: usize,
    pub label: String,
    pub score: Option<String>,
    pub actors: Vec<String>,
    pub section: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct JourneyView {
    pub title: Option<String>,
    pub sections: Vec<String>,
    pub tasks: Vec<JourneyTaskItem>,
}

impl JourneyView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.tasks
            .iter()
            .map(|task| ViewItem {
                key: task.key.clone(),
                label: task.label.clone(),
                item_kind: "task".to_string(),
                fields: vec![
                    ("label".to_string(), task.label.clone()),
                    ("score".to_string(), task.score.clone().unwrap_or_default()),
                    ("actors".to_string(), task.actors.join(", ")),
                    (
                        "section".to_string(),
                        task.section.clone().unwrap_or_default(),
                    ),
                ],
                span: task.span,
                geometry: task.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GitGraphCommitItem {
    pub key: String,
    pub index: usize,
    pub id: Option<String>,
    pub message: Option<String>,
    pub tags: Vec<String>,
    pub commit_type: String,
    pub branch: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GitGraphView {
    pub direction: Option<String>,
    pub active_branch: String,
    pub branches: Vec<String>,
    pub commits: Vec<GitGraphCommitItem>,
}

impl GitGraphView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.commits
            .iter()
            .map(|commit| ViewItem {
                key: commit.key.clone(),
                label: commit
                    .message
                    .clone()
                    .or_else(|| commit.id.clone())
                    .unwrap_or_else(|| format!("commit {}", commit.index)),
                item_kind: "commit".to_string(),
                fields: vec![
                    ("id".to_string(), commit.id.clone().unwrap_or_default()),
                    (
                        "message".to_string(),
                        commit.message.clone().unwrap_or_default(),
                    ),
                    ("tags".to_string(), commit.tags.join(", ")),
                    ("type".to_string(), commit.commit_type.clone()),
                    ("branch".to_string(), commit.branch.clone()),
                ],
                span: commit.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct C4View {
    pub elements: Vec<ViewItem>,
    pub boundaries: Vec<ViewItem>,
    pub relations: Vec<ViewItem>,
}

impl C4View {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = self.elements.clone();
        out.extend(self.boundaries.clone());
        out.extend(self.relations.clone());
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SankeyLinkItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub value: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SankeyView {
    pub links: Vec<SankeyLinkItem>,
}

impl SankeyView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.links
            .iter()
            .map(|link| ViewItem {
                key: link.key.clone(),
                label: format!("{} -> {}: {}", link.from, link.to, link.value),
                item_kind: "link".to_string(),
                fields: vec![
                    ("from".to_string(), link.from.clone()),
                    ("to".to_string(), link.to.clone()),
                    ("value".to_string(), link.value.clone()),
                ],
                span: link.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub shape: String,
    pub span: Option<ItemGeometry>,
    pub line_index: usize,
    pub byte: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockView {
    pub columns: Option<String>,
    pub blocks: Vec<BlockItem>,
    pub edges: Vec<ViewItem>,
}

impl BlockView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out: Vec<ViewItem> = self
            .blocks
            .iter()
            .map(|block| ViewItem {
                key: block.key.clone(),
                label: block.label.clone(),
                item_kind: "block".to_string(),
                fields: vec![
                    ("id".to_string(), block.id.clone()),
                    ("label".to_string(), block.label.clone()),
                    ("shape".to_string(), block.shape.clone()),
                ],
                span: block.byte,
                geometry: block.span,
            })
            .collect();
        out.extend(self.edges.clone());
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PacketFieldItem {
    pub key: String,
    pub index: usize,
    pub start: u32,
    pub end: u32,
    pub raw_range: String,
    pub explicit: bool,
    pub label: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PacketView {
    pub title: Option<String>,
    pub fields: Vec<PacketFieldItem>,
}

impl PacketView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.fields
            .iter()
            .map(|field| ViewItem {
                key: field.key.clone(),
                label: field.label.clone(),
                item_kind: "field".to_string(),
                fields: vec![
                    ("range".to_string(), field.raw_range.clone()),
                    (
                        "width".to_string(),
                        (field.end.saturating_sub(field.start) + 1).to_string(),
                    ),
                    ("label".to_string(), field.label.clone()),
                ],
                span: field.span,
                geometry: field.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KanbanColumnItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KanbanCardItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub meta: Option<String>,
    pub column: String,
    pub decorations: Vec<String>,
    pub line_index: usize,
    pub last_line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KanbanView {
    pub columns: Vec<KanbanColumnItem>,
    pub cards: Vec<KanbanCardItem>,
}

impl KanbanView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for column in &self.columns {
            out.push(ViewItem {
                key: column.key.clone(),
                label: column.label.clone(),
                item_kind: "column".to_string(),
                fields: vec![
                    ("id".to_string(), column.id.clone()),
                    ("label".to_string(), column.label.clone()),
                ],
                span: column.span,
                geometry: column.geometry,
            });
        }
        for card in &self.cards {
            out.push(ViewItem {
                key: card.key.clone(),
                label: card.label.clone(),
                item_kind: "card".to_string(),
                fields: vec![
                    ("id".to_string(), card.id.clone()),
                    ("label".to_string(), card.label.clone()),
                    ("meta".to_string(), card.meta.clone().unwrap_or_default()),
                    ("column".to_string(), card.column.clone()),
                ],
                span: card.span,
                geometry: card.geometry,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchitectureElementItem {
    pub key: String,
    pub id: String,
    pub label: String,
    pub kind: String,
    pub icon: Option<String>,
    pub parent: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchitectureEdgeItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub from_port: Option<String>,
    pub to_port: Option<String>,
    pub arrow_start: bool,
    pub arrow_end: bool,
    pub label: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchitectureView {
    pub elements: Vec<ArchitectureElementItem>,
    pub edges: Vec<ArchitectureEdgeItem>,
}

impl ArchitectureView {
    pub fn items(&self) -> Vec<ViewItem> {
        let mut out = Vec::new();
        for element in &self.elements {
            out.push(ViewItem {
                key: element.key.clone(),
                label: element.label.clone(),
                item_kind: element.kind.clone(),
                fields: vec![
                    ("id".to_string(), element.id.clone()),
                    ("label".to_string(), element.label.clone()),
                    ("kind".to_string(), element.kind.clone()),
                    ("icon".to_string(), element.icon.clone().unwrap_or_default()),
                    (
                        "parent".to_string(),
                        element.parent.clone().unwrap_or_default(),
                    ),
                ],
                span: element.span,
                geometry: element.geometry,
            });
        }
        for edge in &self.edges {
            out.push(ViewItem {
                key: edge.key.clone(),
                label: format!("{} -> {}", edge.from, edge.to),
                item_kind: "edge".to_string(),
                fields: vec![
                    ("from".to_string(), edge.from.clone()),
                    ("to".to_string(), edge.to.clone()),
                    (
                        "from_port".to_string(),
                        edge.from_port.clone().unwrap_or_default(),
                    ),
                    (
                        "to_port".to_string(),
                        edge.to_port.clone().unwrap_or_default(),
                    ),
                    ("label".to_string(), edge.label.clone().unwrap_or_default()),
                ],
                span: edge.span,
                geometry: None,
            });
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadarCurveItem {
    pub key: String,
    pub index: usize,
    pub name: String,
    pub values: Vec<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadarView {
    pub title: Option<String>,
    pub axes: Vec<String>,
    pub curves: Vec<RadarCurveItem>,
}

impl RadarView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.curves
            .iter()
            .map(|curve| ViewItem {
                key: curve.key.clone(),
                label: curve.name.clone(),
                item_kind: "curve".to_string(),
                fields: vec![
                    ("name".to_string(), curve.name.clone()),
                    ("values".to_string(), curve.values.join(", ")),
                ],
                span: curve.span,
                geometry: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreemapRowItem {
    pub key: String,
    pub index: usize,
    pub label: String,
    pub value: Option<String>,
    pub level: usize,
    pub parent: Option<String>,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
    pub geometry: Option<ItemGeometry>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreemapView {
    pub rows: Vec<TreemapRowItem>,
    pub title_line_index: Option<usize>,
}

impl TreemapView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.rows
            .iter()
            .map(|row| ViewItem {
                key: row.key.clone(),
                label: row.label.clone(),
                item_kind: "row".to_string(),
                fields: vec![
                    ("label".to_string(), row.label.clone()),
                    ("value".to_string(), row.value.clone().unwrap_or_default()),
                    ("level".to_string(), row.level.to_string()),
                ],
                span: row.span,
                geometry: row.geometry,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZenUmlMessageItem {
    pub key: String,
    pub index: usize,
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub arrow: String,
    pub line_index: usize,
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZenUmlView {
    pub messages: Vec<ZenUmlMessageItem>,
    pub advanced_constructs: Vec<String>,
}

impl ZenUmlView {
    pub fn items(&self) -> Vec<ViewItem> {
        self.messages
            .iter()
            .map(|message| ViewItem {
                key: message.key.clone(),
                label: format!(
                    "{} {} {}: {}",
                    message.from,
                    message.arrow,
                    message.to,
                    message.label.clone().unwrap_or_default()
                ),
                item_kind: "message".to_string(),
                fields: vec![
                    ("from".to_string(), message.from.clone()),
                    ("to".to_string(), message.to.clone()),
                    (
                        "label".to_string(),
                        message.label.clone().unwrap_or_default(),
                    ),
                    ("style".to_string(), message.arrow.clone()),
                ],
                span: message.span,
                geometry: None,
            })
            .collect()
    }
}

/// The per-family structured view retained in [`crate::Diagram`].
#[derive(Debug, Clone, PartialEq)]
pub enum DiagramDetails {
    Graph(GraphView),
    Sequence(SequenceView),
    Class(ClassView),
    State(StateView),
    Er(ErView),
    Requirement(RequirementView),
    Mindmap(MindmapView),
    Gantt(GanttView),
    GitGraph(GitGraphView),
    C4(C4View),
    Sankey(SankeyView),
    Quadrant(QuadrantView),
    Timeline(TimelineView),
    Journey(JourneyView),
    Packet(PacketView),
    Kanban(KanbanView),
    Architecture(ArchitectureView),
    Radar(RadarView),
    Treemap(TreemapView),
    XYChart(XYChartView),
    Block(BlockView),
    Pie(PieView),
    ZenUml(ZenUmlView),
}

impl DiagramDetails {
    pub fn kind(&self) -> DiagramKind {
        match self {
            DiagramDetails::Graph(_) => DiagramKind::Flowchart,
            DiagramDetails::Sequence(_) => DiagramKind::Sequence,
            DiagramDetails::Class(_) => DiagramKind::Class,
            DiagramDetails::State(_) => DiagramKind::State,
            DiagramDetails::Er(_) => DiagramKind::Er,
            DiagramDetails::Requirement(_) => DiagramKind::Requirement,
            DiagramDetails::Mindmap(_) => DiagramKind::Mindmap,
            DiagramDetails::Gantt(_) => DiagramKind::Gantt,
            DiagramDetails::GitGraph(_) => DiagramKind::GitGraph,
            DiagramDetails::C4(_) => DiagramKind::C4,
            DiagramDetails::Sankey(_) => DiagramKind::Sankey,
            DiagramDetails::Quadrant(_) => DiagramKind::Quadrant,
            DiagramDetails::Timeline(_) => DiagramKind::Timeline,
            DiagramDetails::Journey(_) => DiagramKind::Journey,
            DiagramDetails::Packet(_) => DiagramKind::Packet,
            DiagramDetails::Kanban(_) => DiagramKind::Kanban,
            DiagramDetails::Architecture(_) => DiagramKind::Architecture,
            DiagramDetails::Radar(_) => DiagramKind::Radar,
            DiagramDetails::Treemap(_) => DiagramKind::Treemap,
            DiagramDetails::XYChart(_) => DiagramKind::XYChart,
            DiagramDetails::Block(_) => DiagramKind::Block,
            DiagramDetails::Pie(_) => DiagramKind::Pie,
            DiagramDetails::ZenUml(_) => DiagramKind::ZenUML,
        }
    }

    /// Every selectable/listed item for the diagram, in stable order.
    pub fn items(&self) -> Vec<ViewItem> {
        match self {
            DiagramDetails::Graph(view) => view.items.clone(),
            DiagramDetails::Sequence(view) => view.items(),
            DiagramDetails::Class(view) => view.items(),
            DiagramDetails::State(view) => view.items(),
            DiagramDetails::Er(view) => view.items(),
            DiagramDetails::Requirement(view) => view.items(),
            DiagramDetails::Mindmap(view) => view.items(),
            DiagramDetails::Gantt(view) => view.items(),
            DiagramDetails::GitGraph(view) => view.items(),
            DiagramDetails::C4(view) => view.items(),
            DiagramDetails::Sankey(view) => view.items(),
            DiagramDetails::Quadrant(view) => view.items(),
            DiagramDetails::Timeline(view) => view.items(),
            DiagramDetails::Journey(view) => view.items(),
            DiagramDetails::Packet(view) => view.items(),
            DiagramDetails::Kanban(view) => view.items(),
            DiagramDetails::Architecture(view) => view.items(),
            DiagramDetails::Radar(view) => view.items(),
            DiagramDetails::Treemap(view) => view.items(),
            DiagramDetails::XYChart(view) => view.items(),
            DiagramDetails::Block(view) => view.items(),
            DiagramDetails::Pie(view) => view.items(),
            DiagramDetails::ZenUml(view) => view.items(),
        }
    }

    pub fn item(&self, key: &str) -> Option<ViewItem> {
        self.items().into_iter().find(|item| item.key == key)
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.item(key).is_some()
    }
}

/// One field in a generic property form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSpec {
    pub key: String,
    pub label: String,
    pub value: String,
    pub kind: FieldKind,
    pub required: bool,
}

/// The widget shape and validation hints for a form field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Choice(Vec<String>),
    Bool,
    Multiline,
}

/// A form description built from `(diagram, selection)` and applied through the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormSpec {
    pub target: String,
    pub title: String,
    pub fields: Vec<FieldSpec>,
    pub submit_label: String,
}

impl FormSpec {
    pub fn field(&self, key: &str) -> Option<&FieldSpec> {
        self.fields.iter().find(|field| field.key == key)
    }

    pub fn value(&self, key: &str) -> Option<&str> {
        self.field(key).map(|field| field.value.as_str())
    }
}

/// Build the list of selectable keys for a diagram: nodes keep their ids (existing Flowchart
/// contract), edges use `edge:<index>`, and structured items use their own kind-qualified keys.
pub fn node_key(node: &Node) -> String {
    node.id.clone()
}

pub fn edge_key(index: usize) -> String {
    format!("edge:{index}")
}
