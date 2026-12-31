//! Per-kind source scanners, edit adapters and verification (guimermaid ticket).
//!
//! Every adapter reads exact line/token spans from the source, plans minimal byte-range edits,
//! applies them, reparses and verifies the semantic postcondition on the renderer IR plus the
//! source-scanned view. Nothing is ever parsed into an AST and serialized back (P2).

use mermaid_rs_renderer::{DiagramKind, Graph, Layout};

use crate::capability::DiagramCapabilities;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::model::Diagram;
use crate::scan;
use crate::view::{DiagramDetails, FormSpec};

pub mod chart;
pub mod class;
pub mod data;
pub mod domain;
pub mod er;
pub mod mindmap;
pub mod requirement;
pub mod sequence;
pub mod state;

/// A kind-specific edit. The outer [`Edit`] dispatcher maps here for non-Flowchart kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum KindEdit {
    Class(class::ClassEdit),
    State(state::StateEdit),
    Er(er::ErEdit),
    Requirement(requirement::RequirementEdit),
    Mindmap(mindmap::MindmapEdit),
    Sequence(sequence::SequenceEdit),
    Pie(chart::PieEdit),
    Quadrant(chart::QuadrantEdit),
    XYChart(chart::XYChartEdit),
    Gantt(data::GanttEdit),
    Timeline(data::TimelineEdit),
    Journey(data::JourneyEdit),
    Radar(data::RadarEdit),
    Sankey(domain::SankeyEdit),
    Packet(domain::PacketEdit),
    Kanban(domain::KanbanEdit),
    Architecture(domain::ArchitectureEdit),
    GitGraph(domain::GitGraphEdit),
    Treemap(domain::TreemapEdit),
    ZenUml(domain::ZenUmlEdit),
    C4(domain::C4Edit),
    Block(domain::BlockEdit),
}

impl KindEdit {
    pub fn kind(&self) -> DiagramKind {
        match self {
            KindEdit::Class(_) => DiagramKind::Class,
            KindEdit::State(_) => DiagramKind::State,
            KindEdit::Er(_) => DiagramKind::Er,
            KindEdit::Requirement(_) => DiagramKind::Requirement,
            KindEdit::Mindmap(_) => DiagramKind::Mindmap,
            KindEdit::Sequence(_) => DiagramKind::Sequence,
            KindEdit::Pie(_) => DiagramKind::Pie,
            KindEdit::Quadrant(_) => DiagramKind::Quadrant,
            KindEdit::XYChart(_) => DiagramKind::XYChart,
            KindEdit::Gantt(_) => DiagramKind::Gantt,
            KindEdit::Timeline(_) => DiagramKind::Timeline,
            KindEdit::Journey(_) => DiagramKind::Journey,
            KindEdit::Radar(_) => DiagramKind::Radar,
            KindEdit::Sankey(_) => DiagramKind::Sankey,
            KindEdit::Packet(_) => DiagramKind::Packet,
            KindEdit::Kanban(_) => DiagramKind::Kanban,
            KindEdit::Architecture(_) => DiagramKind::Architecture,
            KindEdit::GitGraph(_) => DiagramKind::GitGraph,
            KindEdit::Treemap(_) => DiagramKind::Treemap,
            KindEdit::ZenUml(_) => DiagramKind::ZenUML,
            KindEdit::C4(_) => DiagramKind::C4,
            KindEdit::Block(_) => DiagramKind::Block,
        }
    }

    pub fn description(&self) -> String {
        match self {
            KindEdit::Class(edit) => class::describe(edit),
            KindEdit::State(edit) => state::describe(edit),
            KindEdit::Er(edit) => er::describe(edit),
            KindEdit::Requirement(edit) => requirement::describe(edit),
            KindEdit::Mindmap(edit) => mindmap::describe(edit),
            KindEdit::Sequence(edit) => sequence::describe(edit),
            KindEdit::Pie(edit) => chart::describe_pie(edit),
            KindEdit::Quadrant(edit) => chart::describe_quadrant(edit),
            KindEdit::XYChart(edit) => chart::describe_xychart(edit),
            KindEdit::Gantt(edit) => data::describe_gantt(edit),
            KindEdit::Timeline(edit) => data::describe_timeline(edit),
            KindEdit::Journey(edit) => data::describe_journey(edit),
            KindEdit::Radar(edit) => data::describe_radar(edit),
            KindEdit::Sankey(edit) => domain::describe_sankey(edit),
            KindEdit::Packet(edit) => domain::describe_packet(edit),
            KindEdit::Kanban(edit) => domain::describe_kanban(edit),
            KindEdit::Architecture(edit) => domain::describe_architecture(edit),
            KindEdit::GitGraph(edit) => domain::describe_gitgraph(edit),
            KindEdit::Treemap(edit) => domain::describe_treemap(edit),
            KindEdit::ZenUml(edit) => domain::describe_zenuml(edit),
            KindEdit::C4(edit) => domain::describe_c4(edit),
            KindEdit::Block(edit) => domain::describe_block(edit),
        }
    }
}

/// Build the structured per-kind view from source, graph and layout.
pub(crate) fn build_details(source: &str, graph: &Graph, layout: &Layout) -> DiagramDetails {
    match graph.kind {
        DiagramKind::Flowchart => crate::kinds::flow_details(source, graph, layout),
        DiagramKind::Class => DiagramDetails::Class(class::build(source, graph, layout)),
        DiagramKind::State => DiagramDetails::State(state::build(source, graph, layout)),
        DiagramKind::Er => DiagramDetails::Er(er::build(source, graph, layout)),
        DiagramKind::Requirement => {
            DiagramDetails::Requirement(requirement::build(source, graph, layout))
        }
        DiagramKind::Mindmap => DiagramDetails::Mindmap(mindmap::build(source, graph, layout)),
        DiagramKind::Sequence => DiagramDetails::Sequence(sequence::build(source, graph, layout)),
        DiagramKind::Pie => DiagramDetails::Pie(chart::build_pie(source, graph, layout)),
        DiagramKind::Quadrant => {
            DiagramDetails::Quadrant(chart::build_quadrant(source, graph, layout))
        }
        DiagramKind::XYChart => {
            DiagramDetails::XYChart(chart::build_xychart(source, graph, layout))
        }
        DiagramKind::Gantt => DiagramDetails::Gantt(data::build_gantt(source, graph, layout)),
        DiagramKind::Timeline => {
            DiagramDetails::Timeline(data::build_timeline(source, graph, layout))
        }
        DiagramKind::Journey => DiagramDetails::Journey(data::build_journey(source, graph, layout)),
        DiagramKind::Radar => DiagramDetails::Radar(data::build_radar(source, graph, layout)),
        DiagramKind::Sankey => DiagramDetails::Sankey(domain::build_sankey(source, graph, layout)),
        DiagramKind::Packet => DiagramDetails::Packet(domain::build_packet(source, graph, layout)),
        DiagramKind::Kanban => DiagramDetails::Kanban(domain::build_kanban(source, graph, layout)),
        DiagramKind::Architecture => {
            DiagramDetails::Architecture(domain::build_architecture(source, graph, layout))
        }
        DiagramKind::GitGraph => {
            DiagramDetails::GitGraph(domain::build_gitgraph(source, graph, layout))
        }
        DiagramKind::Treemap => {
            DiagramDetails::Treemap(domain::build_treemap(source, graph, layout))
        }
        DiagramKind::ZenUML => DiagramDetails::ZenUml(domain::build_zenuml(source, graph, layout)),
        DiagramKind::C4 => DiagramDetails::C4(domain::build_c4(source, graph, layout)),
        DiagramKind::Block => DiagramDetails::Block(domain::build_block(source, graph, layout)),
    }
}

fn flow_details(source: &str, graph: &Graph, layout: &Layout) -> DiagramDetails {
    use crate::view::{GraphView, ItemGeometry, ViewItem};
    let mut items = Vec::new();
    for (id, node) in &graph.nodes {
        let geometry = layout.nodes.get(id).map(|node| ItemGeometry {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        });
        items.push(ViewItem {
            key: id.clone(),
            label: node.label.clone(),
            item_kind: "node".to_string(),
            fields: vec![
                ("id".to_string(), id.clone()),
                ("label".to_string(), node.label.clone()),
                ("shape".to_string(), format!("{:?}", node.shape)),
            ],
            span: None,
            geometry,
        });
    }
    let mut subgraphs = Vec::new();
    for (index, subgraph) in graph.subgraphs.iter().enumerate() {
        subgraphs.push(ViewItem {
            key: format!("subgraph:{index}"),
            label: subgraph.label.clone(),
            item_kind: "subgraph".to_string(),
            fields: vec![
                ("id".to_string(), subgraph.id.clone().unwrap_or_default()),
                ("label".to_string(), subgraph.label.clone()),
                ("nodes".to_string(), subgraph.nodes.join(", ")),
            ],
            span: None,
            geometry: None,
        });
    }
    let _ = source;
    DiagramDetails::Graph(GraphView { items, subgraphs })
}

/// Add source-specific source-only notices (advanced syntax detected in the document).
pub(crate) fn add_source_capabilities(
    kind: DiagramKind,
    source: &str,
    caps: &mut DiagramCapabilities,
) {
    match kind {
        DiagramKind::ZenUML => {
            let advanced = domain::zenuml_advanced_constructs(source);
            if !advanced.is_empty() {
                caps.source_only_features
                    .push(crate::capability::SourceOnlyFeature::new(
                        "detected-advanced",
                        &format!(
                            "ZenUML advanced constructs are edited in the source box only: {}",
                            advanced.join(", ")
                        ),
                    ));
            }
        }
        DiagramKind::Timeline => {
            if crate::kinds::data::timeline_has_standalone_events(source) {
                caps.source_only_features.push(
                    crate::capability::SourceOnlyFeature::new(
                        "detected-standalone-events",
                        "Standalone ': event' timeline lines are present and preserved in source; the renderer does not draw them",
                    ),
                );
            }
        }
        DiagramKind::Block => {
            if crate::kinds::domain::block_has_groups(source) {
                caps.source_only_features.push(
                    crate::capability::SourceOnlyFeature::new(
                        "detected-composites",
                        "Block composites or named groups are present; their inner nodes are edited in the source box only",
                    ),
                );
            }
        }
        DiagramKind::State => {
            if crate::kinds::state::has_composites(source) {
                caps.source_only_features.push(
                    crate::capability::SourceOnlyFeature::new(
                        "detected-composites",
                        "State composites or regions are present; flat edits preserve them, structural edits are source-only",
                    ),
                );
            }
        }
        DiagramKind::Treemap => {
            if crate::kinds::domain::treemap_has_title(source) {
                caps.source_only_features.push(
                    crate::capability::SourceOnlyFeature::new(
                        "detected-title",
                        "A treemap title line is present; the renderer parses it as a node, so it is preserved source-only",
                    ),
                );
            }
        }
        DiagramKind::Sequence if crate::kinds::sequence::has_frames_or_boxes(source) => {
            caps.source_only_features.push(
                    crate::capability::SourceOnlyFeature::new(
                        "detected-frames",
                        "Sequence frames, sections or boxes are present and preserved; structural frame editing is source-only",
                    ),
                );
        }
        _ => {}
    }
}

/// Dispatch a kind-specific edit: plan, apply, reparse and verify.
pub(crate) fn apply_kind_edit(
    before: &Diagram,
    edit: &KindEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if edit.kind() != before.kind {
        return Err(EditorError::unsupported(format!(
            "{} is not an edit for a {} diagram",
            edit.description(),
            crate::capability::kind_name(before.kind)
        )));
    }
    match edit {
        KindEdit::Class(edit) => class::apply(before, edit, source),
        KindEdit::State(edit) => state::apply(before, edit, source),
        KindEdit::Er(edit) => er::apply(before, edit, source),
        KindEdit::Requirement(edit) => requirement::apply(before, edit, source),
        KindEdit::Mindmap(edit) => mindmap::apply(before, edit, source),
        KindEdit::Sequence(edit) => sequence::apply(before, edit, source),
        KindEdit::Pie(edit) => chart::apply_pie(before, edit, source),
        KindEdit::Quadrant(edit) => chart::apply_quadrant(before, edit, source),
        KindEdit::XYChart(edit) => chart::apply_xychart(before, edit, source),
        KindEdit::Gantt(edit) => data::apply_gantt(before, edit, source),
        KindEdit::Timeline(edit) => data::apply_timeline(before, edit, source),
        KindEdit::Journey(edit) => data::apply_journey(before, edit, source),
        KindEdit::Radar(edit) => data::apply_radar(before, edit, source),
        KindEdit::Sankey(edit) => domain::apply_sankey(before, edit, source),
        KindEdit::Packet(edit) => domain::apply_packet(before, edit, source),
        KindEdit::Kanban(edit) => domain::apply_kanban(before, edit, source),
        KindEdit::Architecture(edit) => domain::apply_architecture(before, edit, source),
        KindEdit::GitGraph(edit) => domain::apply_gitgraph(before, edit, source),
        KindEdit::Treemap(edit) => domain::apply_treemap(before, edit, source),
        KindEdit::ZenUml(edit) => domain::apply_zenuml(before, edit, source),
        KindEdit::C4(edit) => domain::apply_c4(before, edit, source),
        KindEdit::Block(edit) => domain::apply_block(before, edit, source),
    }
}

/// Route the generic node/edge edits to a kind's equivalent operations where one exists.
pub(crate) fn apply_generic_edit(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match (before.kind, edit) {
        (DiagramKind::Class, _) => class::apply_generic(before, edit, source),
        (DiagramKind::State, _) => state::apply_generic(before, edit, source),
        (DiagramKind::Er, _) => er::apply_generic(before, edit, source),
        (DiagramKind::Requirement, _) => requirement::apply_generic(before, edit, source),
        (DiagramKind::Mindmap, _) => mindmap::apply_generic(before, edit, source),
        (DiagramKind::Sequence, _) => sequence::apply_generic(before, edit, source),
        (DiagramKind::Sankey, _) => domain::apply_generic_sankey(before, edit, source),
        (DiagramKind::Packet, _) => domain::apply_generic_packet(before, edit, source),
        (DiagramKind::Kanban, _) => domain::apply_generic_kanban(before, edit, source),
        (DiagramKind::Architecture, _) => domain::apply_generic_architecture(before, edit, source),
        (DiagramKind::GitGraph, _) => domain::apply_generic_gitgraph(before, edit, source),
        (DiagramKind::Treemap, _) => domain::apply_generic_treemap(before, edit, source),
        (DiagramKind::ZenUML, _) => domain::apply_generic_zenuml(before, edit, source),
        _ => {
            let (operation, node_id) = match edit {
                Edit::AddNode { id, .. } => ("adding a node", Some(id.as_str())),
                Edit::DeleteNode { id } => ("deleting a node", Some(id.as_str())),
                Edit::RenameNode { id, .. } => ("renaming a node", Some(id.as_str())),
                Edit::SetNodeShape { id, .. } => ("changing a node shape", Some(id.as_str())),
                Edit::AddEdge { .. } => ("adding an edge", None),
                Edit::DeleteEdge { .. } => ("deleting an edge", None),
                Edit::SetEdgeLabel { .. } => ("changing an edge label", None),
                _ => ("this edit", None),
            };
            let _ = node_id;
            Err(EditorError::unsupported(format!(
                "{} is not expressible as visual node/edge editing in {} source; use its own structured operations or edit the source",
                operation,
                crate::capability::kind_name(before.kind)
            )))
        }
    }
}

/// Validate and apply planned edits, reparse and run the adapter's verification.
pub(crate) fn finish_edit<F>(
    source: &str,
    mut edits: Vec<SourceEdit>,
    description: String,
    verify: F,
) -> Result<ApplyResult, EditorError>
where
    F: FnOnce(&Diagram, &str) -> Result<(), EditorError>,
{
    if edits.is_empty() {
        return Err(EditorError::invalid("the edit produced no source change"));
    }
    edits.sort_by_key(|edit| edit.range.start);
    for (index, edit) in edits.iter().enumerate() {
        let start = edit.range.start;
        let end = edit.range.end;
        if start > end || end > source.len() {
            return Err(EditorError::internal(
                "a planned Mermaid edit range is out of bounds",
            ));
        }
        if !source.is_char_boundary(start) || !source.is_char_boundary(end) {
            return Err(EditorError::internal(
                "a planned Mermaid edit splits a UTF-8 character",
            ));
        }
        if source.get(start..end) == Some(edit.replacement.as_str()) {
            return Err(EditorError::invalid("the edit would not change the source"));
        }
        if index > 0 && edits[index - 1].range.end > start {
            return Err(EditorError::internal("planned Mermaid edit ranges overlap"));
        }
    }
    let new_source = crate::apply_source_edits(source, &edits);
    let after = crate::parse(&new_source).map_err(|err| {
        EditorError::invalid(format!("the edit would make the diagram invalid: {err}"))
    })?;
    if after.kind != parse_kind(source)? {
        return Err(EditorError::invalid(
            "the edit would change the diagram kind",
        ));
    }
    verify(&after, &new_source)?;
    Ok(ApplyResult {
        source: new_source,
        edits,
        description,
    })
}

/// A no-op structured edit still returns a non-empty replayable edit list and leaves source bytes
/// untouched, as required by the capability contract for setting a field to its current value.
pub(crate) fn no_op_result(source: &str, description: String) -> ApplyResult {
    ApplyResult {
        source: source.to_string(),
        edits: vec![SourceEdit {
            range: 0..0,
            replacement: String::new(),
        }],
        description,
    }
}

fn parse_kind(source: &str) -> Result<DiagramKind, EditorError> {
    Ok(crate::parse(source)?.kind)
}

/// Build a form for a selection key by consulting the view item and per-kind forms.
pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    match diagram.kind {
        DiagramKind::Flowchart => flowchart_form(diagram, key),
        DiagramKind::Class => class::selection_form(diagram, key),
        DiagramKind::State => state::selection_form(diagram, key),
        DiagramKind::Er => er::selection_form(diagram, key),
        DiagramKind::Requirement => requirement::selection_form(diagram, key),
        DiagramKind::Mindmap => mindmap::selection_form(diagram, key),
        DiagramKind::Sequence => sequence::selection_form(diagram, key),
        DiagramKind::Pie => chart::selection_form_pie(diagram, key),
        DiagramKind::Quadrant => chart::selection_form_quadrant(diagram, key),
        DiagramKind::XYChart => chart::selection_form_xychart(diagram, key),
        DiagramKind::Gantt => data::selection_form_gantt(diagram, key),
        DiagramKind::Timeline => data::selection_form_timeline(diagram, key),
        DiagramKind::Journey => data::selection_form_journey(diagram, key),
        DiagramKind::Radar => data::selection_form_radar(diagram, key),
        DiagramKind::Sankey => domain::selection_form_sankey(diagram, key),
        DiagramKind::Packet => domain::selection_form_packet(diagram, key),
        DiagramKind::Kanban => domain::selection_form_kanban(diagram, key),
        DiagramKind::Architecture => domain::selection_form_architecture(diagram, key),
        DiagramKind::GitGraph => domain::selection_form_gitgraph(diagram, key),
        DiagramKind::Treemap => domain::selection_form_treemap(diagram, key),
        DiagramKind::ZenUML => domain::selection_form_zenuml(diagram, key),
        DiagramKind::C4 => domain::selection_form_c4(diagram, key),
        DiagramKind::Block => domain::selection_form_block(diagram, key),
    }
}

/// Convert submitted form values into an edit.
pub(crate) fn form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    match diagram.kind {
        DiagramKind::Flowchart => flowchart_form_edit(diagram, key, values),
        DiagramKind::Class => class::form_edit(diagram, key, values),
        DiagramKind::State => state::form_edit(diagram, key, values),
        DiagramKind::Er => er::form_edit(diagram, key, values),
        DiagramKind::Requirement => requirement::form_edit(diagram, key, values),
        DiagramKind::Mindmap => mindmap::form_edit(diagram, key, values),
        DiagramKind::Sequence => sequence::form_edit(diagram, key, values),
        DiagramKind::Pie => chart::form_edit_pie(diagram, key, values),
        DiagramKind::Quadrant => chart::form_edit_quadrant(diagram, key, values),
        DiagramKind::XYChart => chart::form_edit_xychart(diagram, key, values),
        DiagramKind::Gantt => data::form_edit_gantt(diagram, key, values),
        DiagramKind::Timeline => data::form_edit_timeline(diagram, key, values),
        DiagramKind::Journey => data::form_edit_journey(diagram, key, values),
        DiagramKind::Radar => data::form_edit_radar(diagram, key, values),
        DiagramKind::Sankey => domain::form_edit_sankey(diagram, key, values),
        DiagramKind::Packet => domain::form_edit_packet(diagram, key, values),
        DiagramKind::Kanban => domain::form_edit_kanban(diagram, key, values),
        DiagramKind::Architecture => domain::form_edit_architecture(diagram, key, values),
        DiagramKind::GitGraph => domain::form_edit_gitgraph(diagram, key, values),
        DiagramKind::Treemap => domain::form_edit_treemap(diagram, key, values),
        DiagramKind::ZenUML => domain::form_edit_zenuml(diagram, key, values),
        DiagramKind::C4 => domain::form_edit_c4(diagram, key, values),
        DiagramKind::Block => domain::form_edit_block(diagram, key, values),
    }
}

fn flowchart_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let node = diagram.node(key)?;
    Some(FormSpec {
        target: key.to_string(),
        title: format!("Node {key}"),
        fields: vec![crate::view::FieldSpec {
            key: "label".to_string(),
            label: "Label".to_string(),
            value: node.label.clone(),
            kind: crate::view::FieldKind::Text,
            required: true,
        }],
        submit_label: "Apply".to_string(),
    })
}

fn flowchart_form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let label = crate::kinds::form_value(values, "label")?;
    if diagram.node(key).is_none() {
        return Err(EditorError::not_found(format!(
            "node '{key}' was not found"
        )));
    }
    Ok(Edit::RenameNode {
        id: key.to_string(),
        label,
    })
}

/// Shared helper to read a submitted form value, naming the missing field in the error.
pub(crate) fn form_value(values: &[(String, String)], key: &str) -> Result<String, EditorError> {
    values
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .ok_or_else(|| EditorError::invalid(format!("form field '{key}' is missing")))
}

pub(crate) fn optional_form_value(values: &[(String, String)], key: &str) -> Option<String> {
    values
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

// ---- Shared generic direction/title/property edits -------------------------------------------

pub(crate) fn parse_direction_value(text: &str) -> Option<mermaid_rs_renderer::Direction> {
    match text.trim() {
        "TD" | "TB" | "top-down" => Some(mermaid_rs_renderer::Direction::TopDown),
        "LR" | "left-right" => Some(mermaid_rs_renderer::Direction::LeftRight),
        "BT" | "bottom-top" => Some(mermaid_rs_renderer::Direction::BottomTop),
        "RL" | "right-left" => Some(mermaid_rs_renderer::Direction::RightLeft),
        _ => None,
    }
}

pub(crate) fn direction_token(direction: mermaid_rs_renderer::Direction) -> &'static str {
    match direction {
        mermaid_rs_renderer::Direction::TopDown => "TD",
        mermaid_rs_renderer::Direction::LeftRight => "LR",
        mermaid_rs_renderer::Direction::BottomTop => "BT",
        mermaid_rs_renderer::Direction::RightLeft => "RL",
    }
}

fn insert_text_at(source: &str, at: usize, text: &str) -> String {
    let newline_style = scan::line_ending(source);
    let mut prefix = String::new();
    if at > 0 && source.get(..at).is_some_and(|p| !p.ends_with('\n')) {
        prefix.push_str(newline_style);
    }
    let mut body = text.to_string();
    if newline_style == "\r\n" {
        body = body.replace('\n', "\r\n");
    }
    format!("{prefix}{body}")
}

fn insert_after_header_edit(source: &str, line_text: &str) -> crate::edit::SourceEdit {
    let at = crate::model::header_end(source);
    crate::edit::SourceEdit {
        range: at..at,
        replacement: insert_text_at(source, at, &format!("{line_text}\n")),
    }
}

fn first_code_line(source: &str, kind: mermaid_rs_renderer::DiagramKind) -> Option<scan::Line<'_>> {
    let style = if kind == mermaid_rs_renderer::DiagramKind::ZenUML {
        scan::CommentStyle::SlashSlash
    } else {
        scan::CommentStyle::PercentPercent
    };
    scan::code_lines(source, style).into_iter().next()
}

/// Generic direction edit for kinds that support a property line or a header direction token.
pub(crate) fn apply_set_direction(
    before: &Diagram,
    direction: mermaid_rs_renderer::Direction,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    let caps = &before.capabilities;
    let Some(style) = caps.direction else {
        return Err(EditorError::unsupported(format!(
            "direction is not editable in {} Mermaid source",
            crate::capability::kind_name(before.kind)
        )));
    };
    let token = direction_token(direction);
    let description = format!("set direction {token}");
    match style {
        crate::capability::DirectionStyle::Header => {
            let line = first_code_line(source, before.kind)
                .ok_or_else(|| EditorError::syntax("the diagram header is missing"))?;
            let content =
                crate::scan::strip_trailing_comment(line.text, scan::CommentStyle::PercentPercent);
            let trimmed = content.trim_end();
            let lead = line.text.len() - line.text.trim_start().len();
            if before.kind == DiagramKind::Timeline {
                let Some(rest) = trimmed.strip_prefix("timeline") else {
                    return Err(EditorError::syntax("the timeline header is missing"));
                };
                let after = rest.trim_start();
                let has_dir = after
                    .split_whitespace()
                    .next()
                    .and_then(mermaid_rs_renderer::Direction::from_timeline_token)
                    .is_some();
                let kw_end = line.start + lead + "timeline".len();
                let edit = if has_dir {
                    let dir_lead = rest.len() - after.len();
                    let dir_start = kw_end + dir_lead;
                    crate::edit::SourceEdit {
                        range: dir_start
                            ..dir_start + after.split_whitespace().next().unwrap_or("").len(),
                        replacement: token.to_string(),
                    }
                } else {
                    crate::edit::SourceEdit {
                        range: kw_end..kw_end,
                        replacement: format!(" {token}"),
                    }
                };
                let expected = direction;
                finish_edit(source, vec![edit], description, move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing"));
                    };
                    if view.direction.as_deref() != Some(token) {
                        return Err(EditorError::invalid(
                            "the timeline header direction did not change",
                        ));
                    }
                    let _ = expected;
                    Ok(())
                })
            } else if before.kind == DiagramKind::GitGraph {
                let Some(rest) = trimmed
                    .strip_prefix("gitGraph")
                    .or_else(|| trimmed.strip_prefix("gitgraph"))
                else {
                    return Err(EditorError::syntax("the gitGraph header is missing"));
                };
                let after = rest.trim_start();
                let has_dir = after.contains(':')
                    || after
                        .split_whitespace()
                        .next()
                        .and_then(mermaid_rs_renderer::Direction::from_token)
                        .is_some();
                let kw_end = line.start + lead + 8;
                let edit = if has_dir {
                    let colon_part = after.split(':').next().unwrap_or("").trim();
                    let dir_word = colon_part.split_whitespace().next().unwrap_or("");
                    if dir_word.is_empty()
                        || mermaid_rs_renderer::Direction::from_token(dir_word).is_none()
                    {
                        crate::edit::SourceEdit {
                            range: kw_end..kw_end + (rest.len() - after.len()),
                            replacement: format!(" {token}:"),
                        }
                    } else {
                        let word_lead = rest.len() - after.len();
                        let word_start = kw_end + word_lead;
                        crate::edit::SourceEdit {
                            range: word_start..word_start + dir_word.len(),
                            replacement: token.to_string(),
                        }
                    }
                } else {
                    crate::edit::SourceEdit {
                        range: kw_end..kw_end,
                        replacement: format!(" {token}:"),
                    }
                };
                finish_edit(source, vec![edit], description, move |after, _| {
                    if after.direction != direction {
                        return Err(EditorError::invalid(
                            "the gitGraph header direction did not change",
                        ));
                    }
                    Ok(())
                })
            } else {
                Err(EditorError::unsupported(format!(
                    "direction is not editable in {} Mermaid source",
                    crate::capability::kind_name(before.kind)
                )))
            }
        }
        crate::capability::DirectionStyle::Property
        | crate::capability::DirectionStyle::HeaderOrProperty => {
            let edit = if let Some((_, value)) = crate::source::property_line(source, "direction") {
                crate::edit::SourceEdit {
                    range: value,
                    replacement: token.to_string(),
                }
            } else {
                insert_after_header_edit(source, &format!("  direction {token}"))
            };
            finish_edit(source, vec![edit], description, move |after, _| {
                if after.direction != direction {
                    return Err(EditorError::invalid("the direction did not change"));
                }
                Ok(())
            })
        }
    }
}

/// Generic title edit. Kinds without a title statement refuse clearly; source-only kinds edit the
/// source line without claiming the renderer draws it.
pub(crate) fn apply_set_title(
    before: &Diagram,
    title: &str,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    use crate::capability::TitleCapability;
    scan::require_one_line(title, "a title")?;
    if before.capabilities.title == TitleCapability::NotAvailable {
        return Err(EditorError::unsupported(format!(
            "{} has no title statement in Mermaid source",
            crate::capability::kind_name(before.kind)
        )));
    }
    let edit = if let Some((_, range)) = crate::source::property_line(source, "title") {
        crate::edit::SourceEdit {
            range,
            replacement: title.to_string(),
        }
    } else {
        insert_after_header_edit(source, &format!("  title {title}"))
    };
    let source_only = before.capabilities.title == TitleCapability::SourceOnly;
    let description = if source_only {
        format!("set title '{title}' (source only; the renderer does not draw it)")
    } else {
        format!("set title '{title}'")
    };
    let expected_title = title.to_string();
    finish_edit(source, vec![edit], description, move |after, new_source| {
        let rendered_title = after.chart().title.as_deref() == Some(expected_title.as_str())
            || match after.kind {
                DiagramKind::Timeline => {
                    matches!(after.details(), DiagramDetails::Timeline(view) if view.title.as_deref() == Some(expected_title.as_str()))
                }
                DiagramKind::Journey => {
                    matches!(after.details(), DiagramDetails::Journey(view) if view.title.as_deref() == Some(expected_title.as_str()))
                }
                DiagramKind::Pie => {
                    after.graph().pie_title.as_deref() == Some(expected_title.as_str())
                }
                DiagramKind::Gantt => {
                    after.graph().gantt_title.as_deref() == Some(expected_title.as_str())
                }
                DiagramKind::Quadrant => {
                    after.graph().quadrant.title.as_deref() == Some(expected_title.as_str())
                }
                DiagramKind::XYChart => {
                    after.graph().xychart.title.as_deref() == Some(expected_title.as_str())
                }
                _ => false,
            };
        if rendered_title {
            return Ok(());
        }
        if source_only
            && crate::source::property_line(new_source, "title")
                .and_then(|(_, range)| new_source.get(range))
                == Some(expected_title.as_str())
        {
            return Ok(());
        }
        Err(EditorError::invalid(
            "the title edit did not take effect in the source",
        ))
    })
}

/// Generic property edit for an existing `key value` / `key: value` line.
pub(crate) fn apply_set_property(
    before: &Diagram,
    key: &str,
    value: &str,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    scan::require_single_line_if_present(value, "a property value")?;
    if key == "title" {
        return apply_set_title(before, value, source);
    }
    if key == "direction" {
        let direction = parse_direction_value(value)
            .ok_or_else(|| EditorError::invalid(format!("unknown direction '{value}'")))?;
        return apply_set_direction(before, direction, source);
    }
    let Some((_, range)) = crate::source::property_line(source, key) else {
        return Err(EditorError::unsupported(format!(
            "property '{key}' is not present in this {} source and cannot be added safely",
            crate::capability::kind_name(before.kind)
        )));
    };
    let edit = crate::edit::SourceEdit {
        range,
        replacement: value.to_string(),
    };
    let expected_key = key.to_string();
    let expected_value = value.to_string();
    let description = format!("set {key} = {value}");
    finish_edit(source, vec![edit], description, move |after, new_source| {
        let via_chart = after
            .chart_properties()
            .iter()
            .any(|property| property.key == expected_key && property.value == expected_value);
        let via_source = crate::source::property_line(new_source, &expected_key)
            .and_then(|(_, range)| new_source.get(range))
            == Some(expected_value.as_str());
        if via_chart || via_source {
            Ok(())
        } else {
            Err(EditorError::invalid(
                "the property edit did not take effect in the source",
            ))
        }
    })
}

// ---- Default item actions for the capability-aware toolbar -----------------------------------

fn first_two<T: Clone>(items: &[T]) -> Option<(T, T)> {
    if items.len() >= 2 {
        Some((items[0].clone(), items[1].clone()))
    } else if items.len() == 1 {
        Some((items[0].clone(), items[0].clone()))
    } else {
        None
    }
}

/// Whether `id` names an existing node/entity of the diagram (the renderer's node list or a
/// structured view item keyed/id'd by it).
fn node_exists(diagram: &Diagram, id: &str) -> bool {
    diagram.node(id).is_some()
        || diagram.details().items().into_iter().any(|item| {
            item.key == id || item.field("id") == Some(id) || item.field("name") == Some(id)
        })
}

fn free_flowchart_node_id(diagram: &Diagram) -> String {
    let mut index = diagram.nodes.len();
    loop {
        let id = format!("n{index}");
        if !node_exists(diagram, &id) {
            return id;
        }
        index += 1;
    }
}

fn next_free_numbered_id(diagram: &Diagram, prefix: &str) -> String {
    let mut index = diagram.nodes.len() + 1;
    loop {
        let id = format!("{prefix}{index}");
        if !node_exists(diagram, &id) {
            return id;
        }
        index += 1;
    }
}

/// The default "add a new node connected from the selected/source node" edit. Flowchart writes one
/// connected statement; the relation-capable structured kinds create their own item plus relation.
/// No source choice means no edit: a caller must choose the endpoint (selected node or drag source).
pub(crate) fn default_connected_add_edit(diagram: &Diagram, from: Option<&str>) -> Option<Edit> {
    let from = from?;
    if !node_exists(diagram, from) {
        return None;
    }
    let shape = mermaid_rs_renderer::NodeShape::Rectangle;
    let (id, label) = match diagram.kind {
        DiagramKind::Flowchart => (free_flowchart_node_id(diagram), "New node".to_string()),
        DiagramKind::Class => {
            let id = next_free_numbered_id(diagram, "Class");
            (id.clone(), id)
        }
        DiagramKind::State => {
            let id = next_free_numbered_id(diagram, "State");
            (id.clone(), id)
        }
        DiagramKind::Er => {
            let id = next_free_numbered_id(diagram, "ENTITY_");
            (id.clone(), id)
        }
        DiagramKind::Requirement => {
            let id = next_free_numbered_id(diagram, "req");
            (id, "New requirement".to_string())
        }
        DiagramKind::Architecture => {
            let id = next_free_numbered_id(diagram, "service");
            (id.clone(), id)
        }
        _ => return None,
    };
    Some(Edit::AddConnectedNode {
        from: from.to_string(),
        id,
        label,
        shape,
    })
}

/// Build the default "Add item" edit for the active diagram and selection, used by the generic
/// toolbar button after it has checked the kind's capability.
pub(crate) fn default_add_edit(diagram: &Diagram, selected: Option<&str>) -> Option<Edit> {
    match diagram.kind {
        DiagramKind::Flowchart => Some(Edit::AddNode {
            id: free_flowchart_node_id(diagram),
            label: "New node".to_string(),
            shape: mermaid_rs_renderer::NodeShape::Rectangle,
        }),
        DiagramKind::Class => Some(Edit::Kind(KindEdit::Class(class::ClassEdit::AddClass {
            id: format!("Class{}", diagram.nodes.len() + 1),
            label: format!("Class{}", diagram.nodes.len() + 1),
        }))),
        DiagramKind::State => Some(Edit::Kind(KindEdit::State(state::StateEdit::AddState {
            id: format!("State{}", diagram.nodes.len() + 1),
            label: None,
        }))),
        DiagramKind::Er => Some(Edit::Kind(KindEdit::Er(er::ErEdit::AddEntity {
            name: format!("ENTITY_{}", diagram.nodes.len() + 1),
        }))),
        DiagramKind::Requirement => {
            let name = format!("req{}", diagram.nodes.len() + 1);
            Some(Edit::Kind(KindEdit::Requirement(
                requirement::RequirementEdit::AddRequirement {
                    kind: requirement::RequirementKind::Requirement,
                    id: name.clone(),
                    text: "New requirement".to_string(),
                    name,
                    risk: requirement::Risk::Medium,
                    verify_method: requirement::VerifyMethod::Inspection,
                },
            )))
        }
        DiagramKind::Mindmap => {
            let details = diagram.details();
            let parent = match selected {
                Some(key) => Some(key.to_string()),
                None => match details {
                    DiagramDetails::Mindmap(view) => view.root.clone(),
                    _ => None,
                },
            };
            Some(Edit::Kind(KindEdit::Mindmap(
                mindmap::MindmapEdit::AddChild {
                    parent,
                    label: "New node".to_string(),
                    shape: mindmap::MindmapShape::Default,
                    id: None,
                },
            )))
        }
        DiagramKind::Sequence => {
            let DiagramDetails::Sequence(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.participants.iter().map(|p| p.id.clone()).collect();
            match first_two(&ids) {
                Some((from, to)) => Some(Edit::Kind(KindEdit::Sequence(
                    sequence::SequenceEdit::AddMessage {
                        from,
                        to,
                        label: None,
                        style: sequence::MessageStyle::SolidArrow,
                        activation: sequence::Activation::None,
                    },
                ))),
                None => Some(Edit::Kind(KindEdit::Sequence(
                    sequence::SequenceEdit::AddParticipant {
                        id: "Participant1".to_string(),
                        label: None,
                        kind: sequence::ParticipantKind::Participant,
                    },
                ))),
            }
        }
        DiagramKind::Pie => Some(Edit::Kind(KindEdit::Pie(chart::PieEdit::AddSlice {
            label: "Slice".to_string(),
            value: 1.0,
        }))),
        DiagramKind::Quadrant => Some(Edit::Kind(KindEdit::Quadrant(
            chart::QuadrantEdit::AddPoint {
                label: "Point".to_string(),
                x: 0.5,
                y: 0.5,
            },
        ))),
        DiagramKind::XYChart => Some(Edit::Kind(KindEdit::XYChart(
            chart::XYChartEdit::AddSeries {
                kind: chart::SeriesKind::Bar,
                label: None,
                values: vec![1.0, 2.0],
            },
        ))),
        DiagramKind::Gantt => Some(Edit::Kind(KindEdit::Gantt(data::GanttEdit::AddTask {
            section: None,
            label: "New task".to_string(),
            id: Some(format!("task{}", diagram.nodes.len() + 1)),
            start: Some("2020-01-01".to_string()),
            duration: Some("1d".to_string()),
            after: None,
            status: None,
        }))),
        DiagramKind::Timeline => Some(Edit::Kind(KindEdit::Timeline(
            data::TimelineEdit::AddPeriod {
                time: "2020".to_string(),
                events: vec!["Event".to_string()],
            },
        ))),
        DiagramKind::Journey => Some(Edit::Kind(KindEdit::Journey(data::JourneyEdit::AddTask {
            section: None,
            label: "New task".to_string(),
            score: 3.0,
            actors: Vec::new(),
        }))),
        DiagramKind::GitGraph => Some(Edit::Kind(KindEdit::GitGraph(
            domain::GitGraphEdit::AddCommit {
                branch: None,
                id: None,
                message: Some("New commit".to_string()),
                tags: Vec::new(),
                commit_type: None,
            },
        ))),
        DiagramKind::Sankey => Some(Edit::Kind(KindEdit::Sankey(domain::SankeyEdit::AddLink {
            from: "Source".to_string(),
            to: "Target".to_string(),
            value: 1.0,
        }))),
        DiagramKind::Packet => Some(Edit::Kind(KindEdit::Packet(domain::PacketEdit::AddField {
            label: "Field".to_string(),
            width_bits: 8,
        }))),
        DiagramKind::Kanban => {
            let DiagramDetails::Kanban(view) = diagram.details() else {
                return None;
            };
            let column = view.columns.first()?.key.clone();
            Some(Edit::Kind(KindEdit::Kanban(domain::KanbanEdit::AddCard {
                column,
                id: format!("card{}", view.cards.len() + 1),
                label: "New card".to_string(),
                meta: None,
            })))
        }
        DiagramKind::Architecture => Some(Edit::Kind(KindEdit::Architecture(
            domain::ArchitectureEdit::AddService {
                id: format!("service{}", diagram.nodes.len() + 1),
                label: None,
                icon: None,
                parent: None,
            },
        ))),
        DiagramKind::Radar => {
            let DiagramDetails::Radar(view) = diagram.details() else {
                return None;
            };
            if view.axes.is_empty() {
                None
            } else {
                Some(Edit::Kind(KindEdit::Radar(data::RadarEdit::AddCurve {
                    name: format!("Curve{}", view.curves.len() + 1),
                    values: vec![0.0; view.axes.len()],
                })))
            }
        }
        DiagramKind::Treemap => Some(Edit::Kind(KindEdit::Treemap(
            domain::TreemapEdit::AddLeaf {
                parent: None,
                label: "Item".to_string(),
                value: 1.0,
            },
        ))),
        DiagramKind::ZenUML => Some(Edit::Kind(KindEdit::ZenUml(
            domain::ZenUmlEdit::AddMessage {
                from: "Alice".to_string(),
                to: "Bob".to_string(),
                label: None,
                style: sequence::MessageStyle::SolidArrow,
            },
        ))),
        DiagramKind::C4 | DiagramKind::Block => None,
    }
}

/// Build the default "Add relationship" edit from the active diagram and selection.
pub(crate) fn default_add_relation_edit(diagram: &Diagram, selected: Option<&str>) -> Option<Edit> {
    match diagram.kind {
        // Adding an edge needs two chosen endpoints: the toolbar arms a source/target click
        // flow and the canvas socket drag passes its real ids, so there is no blind pair here.
        DiagramKind::Flowchart => None,
        DiagramKind::Class => {
            let DiagramDetails::Class(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.classes.iter().map(|c| c.id.clone()).collect();
            let (from, to) = if let Some(selected) = selected {
                let to = ids.iter().find(|id| id.as_str() != selected).cloned()?;
                (selected.to_string(), to)
            } else {
                first_two(&ids)?
            };
            Some(Edit::Kind(KindEdit::Class(class::ClassEdit::AddRelation {
                from,
                to,
                kind: class::ClassRelationKind::Association,
                label: None,
                from_multiplicity: None,
                to_multiplicity: None,
            })))
        }
        DiagramKind::State => {
            let DiagramDetails::State(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.states.iter().map(|s| s.id.clone()).collect();
            let (from, to) = first_two(&ids)?;
            Some(Edit::Kind(KindEdit::State(
                state::StateEdit::AddTransition {
                    from: state::StateEndpoint::State(from),
                    to: state::StateEndpoint::State(to),
                    label: None,
                    dotted: false,
                },
            )))
        }
        DiagramKind::Er => {
            let DiagramDetails::Er(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.entities.iter().map(|e| e.name.clone()).collect();
            let (left, right) = first_two(&ids)?;
            Some(Edit::Kind(KindEdit::Er(er::ErEdit::AddRelationship {
                left,
                right,
                left_cardinality: er::ErCardinality::One,
                right_cardinality: er::ErCardinality::ZeroOrMany,
                identifying: true,
                label: None,
            })))
        }
        DiagramKind::Requirement => {
            let DiagramDetails::Requirement(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.nodes.iter().map(|n| n.name.clone()).collect();
            let (from, to) = first_two(&ids)?;
            Some(Edit::Kind(KindEdit::Requirement(
                requirement::RequirementEdit::AddRelation {
                    from,
                    to,
                    kind: requirement::RequirementRelation::Traces,
                },
            )))
        }
        DiagramKind::Sequence | DiagramKind::ZenUML => default_add_edit(diagram, selected),
        DiagramKind::Architecture => {
            let DiagramDetails::Architecture(view) = diagram.details() else {
                return None;
            };
            let ids: Vec<String> = view.elements.iter().map(|e| e.id.clone()).collect();
            let (from, to) = first_two(&ids)?;
            Some(Edit::Kind(KindEdit::Architecture(
                domain::ArchitectureEdit::AddEdge {
                    from,
                    to,
                    from_port: None,
                    to_port: None,
                    arrow_start: false,
                    arrow_end: true,
                },
            )))
        }
        _ => None,
    }
}

/// Build the delete edit for the currently selected key, where that kind supports deletion.
pub(crate) fn default_delete_edit(diagram: &Diagram, selected: &str) -> Option<Edit> {
    match diagram.kind {
        DiagramKind::Flowchart => Some(Edit::DeleteNode {
            id: selected.to_string(),
        }),
        DiagramKind::Class => {
            if selected.starts_with("relation:") {
                let index = selected.strip_prefix("relation:")?.parse().ok()?;
                Some(Edit::Kind(KindEdit::Class(
                    class::ClassEdit::DeleteRelation { index },
                )))
            } else {
                Some(Edit::Kind(KindEdit::Class(class::ClassEdit::DeleteClass {
                    id: selected.to_string(),
                })))
            }
        }
        DiagramKind::State => {
            if let Some(index) = selected
                .strip_prefix("transition:")
                .and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::State(
                    state::StateEdit::DeleteTransition { index },
                )))
            } else if let Some(index) = selected.strip_prefix("note:").and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::State(state::StateEdit::DeleteNote {
                    index,
                })))
            } else {
                Some(Edit::Kind(KindEdit::State(state::StateEdit::DeleteState {
                    id: selected.to_string(),
                })))
            }
        }
        DiagramKind::Er => {
            if let Some(index) = selected
                .strip_prefix("relationship:")
                .and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::Er(er::ErEdit::DeleteRelationship {
                    index,
                })))
            } else {
                Some(Edit::Kind(KindEdit::Er(er::ErEdit::DeleteEntity {
                    name: selected.to_string(),
                })))
            }
        }
        DiagramKind::Requirement => {
            if let Some(index) = selected
                .strip_prefix("relation:")
                .and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::Requirement(
                    requirement::RequirementEdit::DeleteRelation { index },
                )))
            } else {
                Some(Edit::Kind(KindEdit::Requirement(
                    requirement::RequirementEdit::DeleteNode {
                        name: selected.to_string(),
                        cascade: true,
                    },
                )))
            }
        }
        DiagramKind::Mindmap => Some(Edit::Kind(KindEdit::Mindmap(
            mindmap::MindmapEdit::DeleteNode {
                key: selected.to_string(),
            },
        ))),
        DiagramKind::Sequence => {
            if let Some(index) = selected
                .strip_prefix("message:")
                .and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::Sequence(
                    sequence::SequenceEdit::DeleteMessage { index },
                )))
            } else if let Some(index) = selected.strip_prefix("note:").and_then(|s| s.parse().ok())
            {
                Some(Edit::Kind(KindEdit::Sequence(
                    sequence::SequenceEdit::DeleteNote { index },
                )))
            } else {
                Some(Edit::Kind(KindEdit::Sequence(
                    sequence::SequenceEdit::DeleteParticipant {
                        id: selected.to_string(),
                    },
                )))
            }
        }
        DiagramKind::Pie => {
            let index = selected.strip_prefix("slice:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Pie(chart::PieEdit::DeleteSlice {
                index,
            })))
        }
        DiagramKind::Quadrant => {
            let index = selected.strip_prefix("point:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Quadrant(
                chart::QuadrantEdit::DeletePoint { index },
            )))
        }
        DiagramKind::XYChart => {
            let index = selected.strip_prefix("series:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::XYChart(
                chart::XYChartEdit::DeleteSeries { index },
            )))
        }
        DiagramKind::Gantt => {
            let index = selected.strip_prefix("task:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Gantt(data::GanttEdit::DeleteTask {
                index,
                only_if_not_referenced: true,
            })))
        }
        DiagramKind::Timeline => {
            let index = selected.strip_prefix("period:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Timeline(
                data::TimelineEdit::DeletePeriod { index },
            )))
        }
        DiagramKind::Journey => {
            let index = selected.strip_prefix("task:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Journey(
                data::JourneyEdit::DeleteTask { index },
            )))
        }
        DiagramKind::GitGraph => {
            let index = selected.strip_prefix("commit:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::GitGraph(
                domain::GitGraphEdit::DeleteCommit {
                    commit_index: index,
                },
            )))
        }
        DiagramKind::Sankey => {
            let index = selected.strip_prefix("link:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Sankey(
                domain::SankeyEdit::DeleteLink { index },
            )))
        }
        DiagramKind::Packet => {
            let index = selected.strip_prefix("field:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Packet(
                domain::PacketEdit::DeleteField { index },
            )))
        }
        DiagramKind::Kanban => {
            if selected.starts_with("column:") {
                Some(Edit::Kind(KindEdit::Kanban(
                    domain::KanbanEdit::DeleteColumn {
                        key: selected.to_string(),
                        cascade: true,
                    },
                )))
            } else {
                Some(Edit::Kind(KindEdit::Kanban(
                    domain::KanbanEdit::DeleteCard {
                        key: selected.to_string(),
                    },
                )))
            }
        }
        DiagramKind::Architecture => Some(Edit::Kind(KindEdit::Architecture(
            domain::ArchitectureEdit::DeleteElement {
                id: selected.to_string(),
                cascade: true,
            },
        ))),
        DiagramKind::Treemap => Some(Edit::Kind(KindEdit::Treemap(
            domain::TreemapEdit::DeleteNode {
                key: selected.to_string(),
                cascade: true,
            },
        ))),
        DiagramKind::Radar => {
            let index = selected.strip_prefix("curve:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::Radar(data::RadarEdit::DeleteCurve {
                index,
            })))
        }
        DiagramKind::ZenUML => {
            let index = selected.strip_prefix("message:")?.parse().ok()?;
            Some(Edit::Kind(KindEdit::ZenUml(
                domain::ZenUmlEdit::DeleteMessage { index },
            )))
        }
        DiagramKind::C4 | DiagramKind::Block => None,
    }
}
