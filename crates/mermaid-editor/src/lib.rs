//! `regolith-markdown-mermaid-editor`: the model behind a native visual Mermaid editor (D164,
//! `REQ-DGM-6`). No browser, webview or JavaScript: the pure-Rust `mermaid-rs-renderer` parser and
//! layout produce the graph, the boxes and the routed edges, and this crate turns visual actions
//! into minimal, byte-preserving edits of the Mermaid source.
//!
//! The GPUI view consumes three things: [`parse`] for hit-tested geometry, [`apply_edit`] for
//! source mutations (its [`SourceEdit`] values map straight onto text-buffer edits) and
//! [`render_svg`] for the preview. Chart-shaped kinds expose [`ChartView`] instead of node editing.
//!
//! Licence: AGPL-3.0-or-later (D102, D369). The renderer is MIT.

#![forbid(unsafe_code)]

pub mod capability;
mod edit;
mod error;
pub mod kinds;
mod model;
mod render;
mod scan;
mod source;
mod view;

use std::panic::{AssertUnwindSafe, catch_unwind};

use mermaid_rs_renderer::{Graph, Layout, LayoutConfig, Theme, compute_layout};

pub use capability::{
    AddAction, DiagramCapabilities, DiagramFamily, DirectionStyle, SelectionKind,
    SourceOnlyFeature, TitleCapability, capabilities, kind_name,
};
pub use edit::{
    ApplyResult, Edit, MAX_SOURCE_BYTES, MAX_SOURCE_LINES, SourceEdit, apply_edit, apply_edits,
    apply_source_edits,
};
pub use error::{EditorError, ErrorKind};
pub use kinds::{
    KindEdit,
    chart::{PieEdit, QuadrantEdit, SeriesKind, XYChartEdit},
    class::{ClassEdit, ClassRelationKind, MemberKind},
    data::{GanttEdit, GanttStatus, JourneyEdit, RadarEdit, TimelineEdit},
    domain::{
        ArchPort, ArchitectureEdit, BlockEdit, C4Edit, GitCommitType, GitGraphEdit, KanbanEdit,
        PacketEdit, SankeyEdit, TreemapEdit, ZenUmlEdit,
    },
    er::{ErCardinality, ErEdit},
    mindmap::{MindmapEdit, MindmapShape},
    requirement::{RequirementEdit, RequirementKind, RequirementRelation, Risk, VerifyMethod},
    sequence::{Activation, MessageStyle, ParticipantKind, SequenceEdit, SequenceNotePosition},
    state::{StateEdit, StateEndpoint, StateKind, StateNoteSide},
};
pub use mermaid_rs_renderer::{DiagramKind, Direction, NodeShape};
pub use model::{
    ALL_KINDS, ChartEntry, ChartProperty, ChartView, Diagram, Edge, Hit, Node, Point, Rect,
    supports_source_node_edits, supports_visual_nodes,
};
pub use render::{ThemeKind, render_svg};
pub use view::{
    ArchitectureEdgeItem, ArchitectureElementItem, ArchitectureView, BlockItem, BlockView, C4View,
    ClassItem, ClassRelationItem, ClassView, DiagramDetails, ErAttribute, ErEntityItem,
    ErRelationshipItem, ErView, FieldKind, FieldSpec, FormSpec, GanttTaskItem, GanttView,
    GitGraphCommitItem, GitGraphView, GraphView, ItemGeometry, JourneyTaskItem, JourneyView,
    KanbanCardItem, KanbanColumnItem, KanbanView, MindmapItem, MindmapView, PacketFieldItem,
    PacketView, PieSliceItem, PieView, QuadrantPointItem, QuadrantView, RadarCurveItem, RadarView,
    RequirementNodeItem, RequirementRelationItem, RequirementView, SankeyLinkItem, SankeyView,
    SequenceMessageItem, SequenceNoteItem, SequenceParticipantItem, SequenceView, SourceSpan,
    StateItem, StateNoteItem, StateTransitionItem, StateView, TimelinePeriodItem, TimelineView,
    TreemapRowItem, TreemapView, ViewItem, XYChartView, XYSeriesItem, ZenUmlMessageItem,
    ZenUmlView,
};

/// Parse and lay out a Mermaid source string into an inspectable diagram.
///
/// The renderer's `parse_mermaid_strict` front-end runs its typed validator before delegating to
/// `parse_mermaid`, so syntax errors carry a 1-based line and (where available) column. A panic in
/// either the parser or the layout engine is converted into an `Internal` error: hostile input
/// must produce a diagnostic, never crash the application.
pub fn parse(source: &str) -> Result<Diagram, EditorError> {
    let (graph, layout) = prepare(source)?;
    Ok(Diagram::from_parts(source, &graph, &layout))
}

fn parser_rejects_sequence_activation(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for chunk in source.split_inclusive('\n') {
        let (line, ending) = match chunk.strip_suffix("\r\n") {
            Some(line) => (line, "\r\n"),
            None => match chunk.strip_suffix('\n') {
                Some(line) => (line, "\n"),
                None => (chunk, ""),
            },
        };
        let colon = line.find(':').unwrap_or(line.len());
        let head = &line[..colon];
        let mut stripped = None;
        for token in [
            "-->>+", "-->>-", "->>+", "->>-", "-->+", "-->-", "->+", "->-",
        ] {
            if let Some(pos) = head.find(token) {
                let activation_pos = pos + token.len() - 1;
                let mut normalized_head = String::with_capacity(head.len());
                normalized_head.push_str(&head[..activation_pos]);
                normalized_head.push_str(&head[activation_pos + 1..]);
                stripped = Some(format!("{normalized_head}{}{ending}", &line[colon..]));
                break;
            }
        }
        if let Some(line) = stripped {
            out.push_str(&line);
        } else {
            out.push_str(chunk);
        }
    }
    out
}

fn parse_mermaid_checked(
    source: &str,
    normalized: &str,
) -> Result<mermaid_rs_renderer::ParseOutput, mermaid_rs_renderer::ParseError> {
    mermaid_rs_renderer::validator::validate(normalized)?;
    mermaid_rs_renderer::parse_mermaid(source).map_err(|err| {
        mermaid_rs_renderer::ParseError::UnexpectedToken {
            line: 1,
            col: 1,
            found: source
                .lines()
                .find(|line| !line.trim().is_empty())
                .map(str::trim)
                .unwrap_or("<empty>")
                .to_string(),
            expected: err.to_string(),
        }
    })
}

pub(crate) fn prepare(source: &str) -> Result<(Graph, Layout), EditorError> {
    let normalized = parser_rejects_sequence_activation(source);
    let parsed = catch_unwind(AssertUnwindSafe(|| {
        parse_mermaid_checked(source, &normalized)
    }))
    .map_err(|_| EditorError::internal("the Mermaid parser panicked"))?
    .map_err(EditorError::from_parse_error)?;
    let layout = catch_unwind(AssertUnwindSafe(|| {
        compute_layout(&parsed.graph, &Theme::modern(), &LayoutConfig::default())
    }))
    .map_err(|_| EditorError::internal("the Mermaid layout engine panicked"))?;
    Ok((parsed.graph, layout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_surface_reports_the_expected_kinds() {
        assert_eq!(ALL_KINDS.len(), 23);
        assert_eq!(ALL_KINDS[0], DiagramKind::Flowchart);
        assert_eq!(ALL_KINDS[22], DiagramKind::XYChart);
    }
}
