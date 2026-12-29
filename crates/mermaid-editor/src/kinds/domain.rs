//! Domain graph/board kinds: Sankey, packet, kanban, architecture, GitGraph, treemap, ZenUML,
//! plus source-oriented views for C4 and Block.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::kinds::sequence::MessageStyle;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    ArchitectureEdgeItem, ArchitectureElementItem, ArchitectureView, BlockItem, BlockView, C4View,
    DiagramDetails, FieldKind, FieldSpec, FormSpec, GitGraphCommitItem, GitGraphView,
    KanbanCardItem, KanbanColumnItem, KanbanView, PacketFieldItem, PacketView, SankeyLinkItem,
    SankeyView, SourceSpan, TreemapRowItem, TreemapView, ViewItem, ZenUmlMessageItem, ZenUmlView,
};

fn effective<'a>(line: &'a Line<'a>, style: CommentStyle) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, style);
    (stripped.trim_end(), line.start)
}

fn trimmed_content(line: &Line<'_>, style: CommentStyle) -> Option<(String, Range<usize>, usize)> {
    let (text, base) = effective(line, style);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lead = text.len() - text.trim_start().len();
    let start = base + lead;
    Some((trimmed.to_string(), start..start + trimmed.len(), start))
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if !line.indent().is_empty() {
            return line.indent().to_string();
        }
    }
    "  ".to_string()
}

fn line_at(source: &str, index: usize) -> Option<Line<'_>> {
    scan::lines_with_spans(source)
        .into_iter()
        .find(|line| line.index == index)
}

fn append_line(source: &str, text: &str, header: &str) -> SourceEdit {
    let line = format!("{}{}", first_indent(source), text);
    if source.ends_with('\n') {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{line}{newline}"),
        }
    } else if source.is_empty() {
        SourceEdit {
            range: 0..0,
            replacement: format!("{header}\n{line}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{line}"),
        }
    }
}

// ---- Sankey ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum SankeyEdit {
    AddLink {
        from: String,
        to: String,
        value: f32,
    },
    DeleteLink {
        index: usize,
    },
    SetLinkValue {
        index: usize,
        value: f32,
    },
    RenameNode {
        old: String,
        new: String,
    },
    DeleteNode {
        name: String,
    },
}

pub fn describe_sankey(edit: &SankeyEdit) -> String {
    match edit {
        SankeyEdit::AddLink { from, to, .. } => format!("add sankey link {from} -> {to}"),
        SankeyEdit::DeleteLink { index } => format!("delete sankey link {index}"),
        SankeyEdit::SetLinkValue { index, .. } => format!("set value of sankey link {index}"),
        SankeyEdit::RenameNode { old, new } => format!("rename sankey node {old} to {new}"),
        SankeyEdit::DeleteNode { name } => format!("delete sankey node {name}"),
    }
}

#[derive(Debug, Clone)]
struct SankeyField {
    value: String,
    range: Range<usize>,
}

#[derive(Debug, Clone)]
struct SankeyRowScan {
    line_index: usize,
    line_range: Range<usize>,
    fields: Vec<SankeyField>,
}

#[derive(Debug, Clone)]
struct SankeyScan {
    rows: Vec<SankeyRowScan>,
}

fn split_csv_fields(text: &str, base: usize) -> Vec<SankeyField> {
    let mut fields = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut quote: Option<u8> = None;
    for index in 0..=bytes.len() {
        let byte = if index < bytes.len() {
            Some(bytes[index])
        } else {
            None
        };
        if let Some(q) = quote {
            if byte == Some(q) {
                quote = None;
            }
            continue;
        }
        if byte == Some(b'"') || byte == Some(b'\'') {
            quote = byte;
            continue;
        }
        if index == bytes.len() || byte == Some(b',') {
            let raw_slice = &text[start..index];
            let raw = raw_slice.trim();
            let lead = raw_slice.len() - raw_slice.trim_start().len();
            let range = base + start + lead..base + start + lead + raw.len();
            fields.push(SankeyField {
                value: scan::unquote(raw).to_string(),
                range,
            });
            start = index + 1;
        }
    }
    fields
}

fn sankey_scan(source: &str) -> SankeyScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut rows = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, _, content_start)) = trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        if skip_header && trimmed.to_ascii_lowercase().starts_with("sankey") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        let fields = split_csv_fields(&trimmed, content_start);
        if fields.len() < 3 {
            continue;
        }
        rows.push(SankeyRowScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            fields,
        });
    }
    SankeyScan { rows }
}

pub(crate) fn build_sankey(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> SankeyView {
    let scanned = sankey_scan(source);
    let mut links: Vec<SankeyLinkItem> = scanned
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| SankeyLinkItem {
            key: format!("link:{index}"),
            index,
            from: row.fields[0].value.clone(),
            to: row.fields[1].value.clone(),
            value: row.fields[2].value.clone(),
            line_index: row.line_index,
            span: Some(SourceSpan::new(
                row.line_range.start,
                row.line_range.end,
                row.line_index,
            )),
        })
        .collect();
    if links.len() != graph.edges.len() && !graph.edges.is_empty() {
        links = graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| SankeyLinkItem {
                key: format!("link:{index}"),
                index,
                from: edge.from.clone(),
                to: edge.to.clone(),
                value: edge.label.clone().unwrap_or_default(),
                line_index: 0,
                span: None,
            })
            .collect();
    }
    let _ = layout;
    SankeyView { links }
}

fn validate_sankey_node(value: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(value, what)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if !trimmed.chars().all(|ch| ch.is_ascii_graphic() || ch == ' ') {
        return Err(EditorError::invalid(format!(
            "{what} must contain printable ASCII characters"
        )));
    }
    if trimmed.contains('"') {
        return Err(EditorError::unsupported(format!(
            "{what} cannot contain a double quote; the Mermaid renderer has no CSV quote escaping"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_sankey_value(value: f32) -> Result<String, EditorError> {
    if !value.is_finite() || value < 0.0 {
        return Err(EditorError::invalid(
            "a sankey link value must be a finite non-negative number",
        ));
    }
    Ok(scan::format_number(value))
}

fn emit_sankey_field(value: &str) -> String {
    if value.contains(',') || value.contains(' ') || value.starts_with('#') {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

fn sankey_has_cycle(edges: &[(String, String)]) -> bool {
    let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, to) in edges {
        if from == to {
            return true;
        }
        adjacency
            .entry(from.as_str())
            .or_default()
            .push(to.as_str());
    }
    fn visit<'a>(
        node: &'a str,
        adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
        visiting: &mut BTreeSet<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> bool {
        if visiting.contains(node) {
            return true;
        }
        if done.contains(node) {
            return false;
        }
        visiting.insert(node);
        if let Some(nexts) = adjacency.get(node) {
            for next in nexts {
                if visit(next, adjacency, visiting, done) {
                    return true;
                }
            }
        }
        visiting.remove(node);
        done.insert(node);
        false
    }
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    let nodes: Vec<&str> = adjacency.keys().copied().collect();
    for node in nodes {
        if visit(node, &adjacency, &mut visiting, &mut done) {
            return true;
        }
    }
    false
}

pub(crate) fn apply_sankey(
    before: &Diagram,
    edit: &SankeyEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Sankey {
        return Err(EditorError::unsupported(format!(
            "{} is not a sankey edit",
            describe_sankey(edit)
        )));
    }
    let scanned = sankey_scan(source);
    let current_edges: Vec<(String, String)> = scanned
        .rows
        .iter()
        .map(|row| (row.fields[0].value.clone(), row.fields[1].value.clone()))
        .collect();
    match edit {
        SankeyEdit::AddLink { from, to, value } => {
            let from = validate_sankey_node(from, "a sankey source node")?;
            let to = validate_sankey_node(to, "a sankey target node")?;
            let value = validate_sankey_value(*value)?;
            let mut planned = current_edges.clone();
            planned.push((from.clone(), to.clone()));
            if from == to || sankey_has_cycle(&planned) {
                return Err(EditorError::invalid(format!(
                    "adding {from} -> {to} would create a cycle or self-link; Sankey graphs must be acyclic"
                )));
            }
            let line = format!(
                "{}, {}, {}",
                emit_sankey_field(&from),
                emit_sankey_field(&to),
                value
            );
            let source_edit = append_line(source, &line, "sankey-beta");
            let expected_from = from.clone();
            let expected_to = to.clone();
            let expected_value = value.clone();
            let new_index = scanned.rows.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_sankey(edit),
                move |after, new_source| {
                    let DiagramDetails::Sankey(view) = after.details() else {
                        return Err(EditorError::internal("sankey view missing after edit"));
                    };
                    let link = view.links.get(new_index).ok_or_else(|| {
                        EditorError::invalid("the new sankey link did not appear")
                    })?;
                    if link.from != expected_from
                        || link.to != expected_to
                        || link.value != expected_value
                    {
                        return Err(EditorError::invalid(
                            "the sankey link did not round-trip through the renderer",
                        ));
                    }
                    if !after.graph().edges.iter().any(|edge| {
                        edge.from == expected_from
                            && edge.to == expected_to
                            && edge.label.as_deref() == Some(expected_value.as_str())
                    }) {
                        return Err(EditorError::invalid(
                            "the renderer did not record the sankey link",
                        ));
                    }
                    let _ = new_source;
                    Ok(())
                },
            )
        }
        SankeyEdit::DeleteLink { index } => {
            let row = scanned
                .rows
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("link {index} was not found")))?;
            if scanned.rows.len() <= 1 {
                return Err(EditorError::invalid(
                    "an empty Sankey diagram is not a useful diagram",
                ));
            }
            let before_count = scanned.rows.len();
            let source_edit = SourceEdit {
                range: row.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_sankey(edit),
                move |after, _| {
                    let DiagramDetails::Sankey(view) = after.details() else {
                        return Err(EditorError::internal("sankey view missing after edit"));
                    };
                    if view.links.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the link changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SankeyEdit::SetLinkValue { index, value } => {
            let row = scanned
                .rows
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("link {index} was not found")))?;
            let value = validate_sankey_value(*value)?;
            let source_edit = SourceEdit {
                range: row.fields[2].range.clone(),
                replacement: value.clone(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_sankey(edit),
                move |after, _| {
                    let DiagramDetails::Sankey(view) = after.details() else {
                        return Err(EditorError::internal("sankey view missing after edit"));
                    };
                    let link = view
                        .links
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the link disappeared"))?;
                    if link.value != value {
                        return Err(EditorError::invalid("the sankey link value did not change"));
                    }
                    Ok(())
                },
            )
        }
        SankeyEdit::RenameNode { old, new } => {
            let old = validate_sankey_node(old, "a sankey node name")?;
            let new = validate_sankey_node(new, "a sankey node name")?;
            if old == new {
                return Err(EditorError::invalid("the sankey node name is unchanged"));
            }
            if !scanned
                .rows
                .iter()
                .any(|row| row.fields[0].value == old || row.fields[1].value == old)
            {
                return Err(EditorError::not_found(format!(
                    "sankey node '{old}' was not found"
                )));
            }
            if scanned
                .rows
                .iter()
                .any(|row| row.fields[0].value == new || row.fields[1].value == new)
            {
                return Err(EditorError::invalid(format!(
                    "sankey node '{new}' already exists"
                )));
            }
            let mut edits = Vec::new();
            for row in &scanned.rows {
                if row.fields[0].value == old {
                    let raw = emit_sankey_field(&new);
                    edits.push(SourceEdit {
                        range: row.fields[0].range.clone(),
                        replacement: raw,
                    });
                }
                if row.fields[1].value == old {
                    let raw = emit_sankey_field(&new);
                    edits.push(SourceEdit {
                        range: row.fields[1].range.clone(),
                        replacement: raw,
                    });
                }
            }
            let expected_old = old.clone();
            let expected_new = new.clone();
            finish_edit(source, edits, describe_sankey(edit), move |after, _| {
                let DiagramDetails::Sankey(view) = after.details() else {
                    return Err(EditorError::internal("sankey view missing after edit"));
                };
                if view
                    .links
                    .iter()
                    .any(|link| link.from == expected_old || link.to == expected_old)
                {
                    return Err(EditorError::invalid(
                        "the old sankey node name is still present",
                    ));
                }
                if !view
                    .links
                    .iter()
                    .any(|link| link.from == expected_new || link.to == expected_new)
                {
                    return Err(EditorError::invalid(
                        "the new sankey node name did not appear",
                    ));
                }
                Ok(())
            })
        }
        SankeyEdit::DeleteNode { name } => {
            let name = validate_sankey_node(name, "a sankey node name")?;
            let touched: Vec<&SankeyRowScan> = scanned
                .rows
                .iter()
                .filter(|row| row.fields[0].value == name || row.fields[1].value == name)
                .collect();
            if touched.is_empty() {
                return Err(EditorError::not_found(format!(
                    "sankey node '{name}' was not found"
                )));
            }
            if touched.len() == scanned.rows.len() && scanned.rows.len() <= 1 {
                return Err(EditorError::invalid(
                    "removing the last sankey link would leave an empty diagram",
                ));
            }
            let before_count = scanned.rows.len();
            let edits = touched
                .iter()
                .map(|row| SourceEdit {
                    range: row.line_range.clone(),
                    replacement: String::new(),
                })
                .collect::<Vec<_>>();
            let removed = touched.len();
            let expected_name = name.clone();
            finish_edit(source, edits, describe_sankey(edit), move |after, _| {
                let DiagramDetails::Sankey(view) = after.details() else {
                    return Err(EditorError::internal("sankey view missing after edit"));
                };
                if view
                    .links
                    .iter()
                    .any(|link| link.from == expected_name || link.to == expected_name)
                {
                    return Err(EditorError::invalid(
                        "the deleted sankey node is still present",
                    ));
                }
                if view.links.len() != before_count - removed {
                    return Err(EditorError::invalid(
                        "deleting the sankey node removed the wrong rows",
                    ));
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn apply_generic_sankey(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::RenameNode { id, label } => apply_sankey(
            before,
            &SankeyEdit::RenameNode {
                old: id.clone(),
                new: label.clone(),
            },
            source,
        ),
        Edit::DeleteNode { id } => {
            apply_sankey(before, &SankeyEdit::DeleteNode { name: id.clone() }, source)
        }
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Sankey(view) = before.details() else {
                return Err(EditorError::internal("sankey view missing"));
            };
            let link = view
                .links
                .iter()
                .find(|link| link.from == *from && link.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("sankey link {from} -> {to} was not found"))
                })?;
            apply_sankey(
                before,
                &SankeyEdit::DeleteLink { index: link.index },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let Some(label) = label else {
                return Err(EditorError::invalid(
                    "a sankey link value cannot be removed",
                ));
            };
            let value = scan::parse_finite(label, "a sankey link value")?;
            let DiagramDetails::Sankey(view) = before.details() else {
                return Err(EditorError::internal("sankey view missing"));
            };
            let link = view
                .links
                .iter()
                .find(|link| link.from == *from && link.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("sankey link {from} -> {to} was not found"))
                })?;
            apply_sankey(
                before,
                &SankeyEdit::SetLinkValue {
                    index: link.index,
                    value,
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for Sankey diagrams",
        )),
    }
}

pub(crate) fn selection_form_sankey(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Sankey(view) = diagram.details() else {
        return None;
    };
    let link = view.links.iter().find(|link| link.key == key)?;
    Some(FormSpec {
        target: link.key.clone(),
        title: format!("Link {} -> {}", link.from, link.to),
        fields: vec![FieldSpec {
            key: "value".to_string(),
            label: "Value".to_string(),
            value: link.value.clone(),
            kind: FieldKind::Number,
            required: true,
        }],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_sankey(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Sankey(view) = diagram.details() else {
        return Err(EditorError::internal("sankey view missing"));
    };
    let link = view
        .links
        .iter()
        .find(|link| link.key == key)
        .ok_or_else(|| EditorError::not_found(format!("sankey selection '{key}' was not found")))?;
    let value_text = form_value(values, "value")?;
    let value = scan::parse_finite(&value_text, "a sankey link value")?;
    if scan::format_number(value) == link.value {
        return Err(EditorError::invalid("the sankey link value did not change"));
    }
    Ok(Edit::Kind(KindEdit::Sankey(SankeyEdit::SetLinkValue {
        index: link.index,
        value,
    })))
}

// ---- Packet ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacketEdit {
    AddField { label: String, width_bits: u32 },
    DeleteField { index: usize },
    SetFieldLabel { index: usize, label: String },
    SetFieldWidth { index: usize, bits: u32 },
}

pub fn describe_packet(edit: &PacketEdit) -> String {
    match edit {
        PacketEdit::AddField { label, width_bits } => {
            format!("add packet field {label} ({width_bits} bits)")
        }
        PacketEdit::DeleteField { index } => format!("delete packet field {index}"),
        PacketEdit::SetFieldLabel { index, label } => {
            format!("set packet field {index} label to {label}")
        }
        PacketEdit::SetFieldWidth { index, bits } => {
            format!("set packet field {index} width to {bits} bits")
        }
    }
}

const MAX_PACKET_BITS: u32 = 65_536;

#[derive(Debug, Clone)]
struct PacketFieldScan {
    line_index: usize,
    line_range: Range<usize>,
    raw_range: String,
    range_range: Range<usize>,
    explicit: bool,
    valid: bool,
    start: u32,
    end: u32,
    label: String,
    label_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct PacketScan {
    title: Option<String>,
    fields: Vec<PacketFieldScan>,
}

fn parse_packet_range(token: &str, previous_end: Option<u32>) -> Option<(bool, u32, u32)> {
    if let Some(rest) = token.strip_prefix('+') {
        let width = rest.trim().parse::<u32>().ok()?;
        if width == 0 {
            return None;
        }
        let start = previous_end.map_or(Some(0), |end| end.checked_add(1))?;
        let end = start.checked_add(width - 1)?;
        return Some((false, start, end));
    }
    if let Some((start_s, end_s)) = token.split_once('-') {
        let start = start_s.trim().parse::<u32>().ok()?;
        let end = end_s.trim().parse::<u32>().ok()?;
        if end < start {
            return None;
        }
        return Some((true, start, end));
    }
    let value = token.trim().parse::<u32>().ok()?;
    Some((true, value, value))
}

fn packet_scan(source: &str) -> PacketScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut fields = Vec::new();
    let mut previous_end: Option<u32> = None;
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, _, content_start)) = trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("packet") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if lower.starts_with("title") {
            let rest = trimmed[5..].trim();
            if !rest.is_empty() {
                title = Some(rest.to_string());
            }
            continue;
        }
        let Some(colon) = trimmed.find(':') else {
            continue;
        };
        let raw_range = trimmed[..colon].trim();
        if raw_range.is_empty() {
            continue;
        }
        let range_lead = trimmed[..colon].len() - trimmed[..colon].trim_start().len();
        let range_start = content_start + range_lead;
        let raw_label = trimmed[colon + 1..].trim();
        let label_lead = trimmed[colon + 1..].len() - trimmed[colon + 1..].trim_start().len();
        let label_start = content_start + colon + 1 + label_lead;
        let parsed = parse_packet_range(raw_range, previous_end);
        let (explicit, start, end, valid) = match parsed {
            Some((explicit, start, end)) => (explicit, start, end, true),
            None => (raw_range.contains('-'), 0, 0, false),
        };
        previous_end = Some(end);
        fields.push(PacketFieldScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            raw_range: raw_range.to_string(),
            range_range: range_start..range_start + raw_range.len(),
            explicit,
            valid,
            start,
            end,
            label: scan::unquote(raw_label).to_string(),
            label_range: label_start..label_start + raw_label.len(),
        });
    }
    PacketScan { title, fields }
}

pub(crate) fn build_packet(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> PacketView {
    let scanned = packet_scan(source);
    let fields = scanned
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| PacketFieldItem {
            key: format!("field:{index}"),
            index,
            start: field.start,
            end: field.end,
            raw_range: field.raw_range.clone(),
            explicit: field.explicit,
            label: field.label.clone(),
            line_index: field.line_index,
            span: Some(SourceSpan::new(
                field.line_range.start,
                field.line_range.end,
                field.line_index,
            )),
            geometry: layout.nodes.get(&format!("packet_{index}")).map(|node| {
                crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }
            }),
        })
        .collect();
    let title = scanned.title.or_else(|| {
        graph
            .nodes
            .values()
            .find(|node| node.label.starts_with("title"))
            .map(|node| node.label.clone())
    });
    PacketView { title, fields }
}

fn packet_quote_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a packet field label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(
            "a packet field label must not be empty",
        ));
    }
    if trimmed.contains('"') {
        if trimmed.contains('\'') {
            return Err(EditorError::invalid(
                "a packet field label containing both quote characters cannot be quoted safely",
            ));
        }
        return Ok(format!("'{trimmed}'"));
    }
    Ok(format!("\"{trimmed}\""))
}

fn packet_range_token(explicit: bool, start: u32, end: u32) -> String {
    if !explicit {
        format!("+{}", end.saturating_sub(start) + 1)
    } else if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    }
}

fn validate_packet_fields_contiguous(fields: &[PacketFieldScan]) -> Result<(), EditorError> {
    let mut expected_start = 0u32;
    for field in fields {
        if !field.valid || field.start != expected_start {
            return Err(EditorError::invalid(
                "the packet field ranges in the source are not contiguous from bit 0; fix the source first",
            ));
        }
        if field.end < field.start || field.end >= MAX_PACKET_BITS {
            return Err(EditorError::invalid(
                "a packet field range is out of bounds for the editor",
            ));
        }
        expected_start = field
            .end
            .checked_add(1)
            .ok_or_else(|| EditorError::invalid("packet bit range overflow"))?;
    }
    Ok(())
}

fn recompute_packet_ranges(
    fields: &[PacketFieldScan],
    changed_index: Option<usize>,
    changed_width: Option<u32>,
) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut previous_end: Option<u32> = None;
    for (index, field) in fields.iter().enumerate() {
        let width = if Some(index) == changed_index {
            changed_width.unwrap_or(1)
        } else {
            field.end.saturating_sub(field.start) + 1
        };
        let start = previous_end.map_or(0, |end| end + 1);
        let end = start + width - 1;
        out.push((start, end));
        previous_end = Some(end);
    }
    out
}

pub(crate) fn apply_packet(
    before: &Diagram,
    edit: &PacketEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Packet {
        return Err(EditorError::unsupported(format!(
            "{} is not a packet edit",
            describe_packet(edit)
        )));
    }
    let scanned = packet_scan(source);
    validate_packet_fields_contiguous(&scanned.fields)?;
    match edit {
        PacketEdit::AddField { label, width_bits } => {
            if *width_bits == 0 || *width_bits > MAX_PACKET_BITS {
                return Err(EditorError::invalid(format!(
                    "a packet field width must be between 1 and {MAX_PACKET_BITS} bits"
                )));
            }
            let quoted = packet_quote_label(label)?;
            let start = scanned
                .fields
                .last()
                .map(|field| field.end + 1)
                .unwrap_or(0);
            let end = start
                .checked_add(*width_bits - 1)
                .ok_or_else(|| EditorError::invalid("packet bit range overflow"))?;
            if end >= MAX_PACKET_BITS {
                return Err(EditorError::invalid(
                    "packet bit range exceeds the editor limit",
                ));
            }
            let range_token = packet_range_token(true, start, end);
            let line = format!("{range_token}: {quoted}");
            let source_edit = append_line(source, &line, "packet");
            let new_index = scanned.fields.len();
            let expected_label = scan::unquote(&quoted).to_string();
            let expected_start = start;
            let expected_end = end;
            finish_edit(
                source,
                vec![source_edit],
                describe_packet(edit),
                move |after, _| {
                    let DiagramDetails::Packet(view) = after.details() else {
                        return Err(EditorError::internal("packet view missing after edit"));
                    };
                    let field = view.fields.get(new_index).ok_or_else(|| {
                        EditorError::invalid("the new packet field did not appear")
                    })?;
                    if field.label != expected_label
                        || field.start != expected_start
                        || field.end != expected_end
                    {
                        return Err(EditorError::invalid("the packet field did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        PacketEdit::DeleteField { index } => {
            let field = scanned
                .fields
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("field {index} was not found")))?;
            if scanned.fields.len() <= 1 {
                return Err(EditorError::invalid(
                    "a packet diagram needs at least one field",
                ));
            }
            let deleted_width = field.end - field.start + 1;
            let ranges = recompute_packet_ranges(&scanned.fields, None, None);
            let mut edits = vec![SourceEdit {
                range: field.line_range.clone(),
                replacement: String::new(),
            }];
            let mut expected = Vec::new();
            for (i, other) in scanned.fields.iter().enumerate() {
                if i == *index {
                    continue;
                }
                let (new_start, new_end) = if i < *index {
                    (other.start, other.end)
                } else {
                    (other.start - deleted_width, other.end - deleted_width)
                };
                expected.push((new_start, new_end));
                if i > *index && other.explicit {
                    let token = packet_range_token(true, new_start, new_end);
                    if token != other.raw_range {
                        edits.push(SourceEdit {
                            range: other.range_range.clone(),
                            replacement: token,
                        });
                    }
                }
            }
            let _ = ranges;
            let before_count = scanned.fields.len();
            finish_edit(source, edits, describe_packet(edit), move |after, _| {
                let DiagramDetails::Packet(view) = after.details() else {
                    return Err(EditorError::internal("packet view missing after edit"));
                };
                if view.fields.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the field changed the wrong count",
                    ));
                }
                for (index, (start, end)) in expected.iter().enumerate() {
                    let field = view
                        .fields
                        .get(index)
                        .ok_or_else(|| EditorError::invalid("a packet field disappeared"))?;
                    if field.start != *start || field.end != *end {
                        return Err(EditorError::invalid(
                            "the packet field ranges did not shift as expected",
                        ));
                    }
                }
                Ok(())
            })
        }
        PacketEdit::SetFieldLabel { index, label } => {
            let field = scanned
                .fields
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("field {index} was not found")))?;
            let quoted = packet_quote_label(label)?;
            let source_edit = SourceEdit {
                range: field.label_range.clone(),
                replacement: quoted,
            };
            let expected = scan::unquote(&packet_quote_label(label)?).to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe_packet(edit),
                move |after, _| {
                    let DiagramDetails::Packet(view) = after.details() else {
                        return Err(EditorError::internal("packet view missing after edit"));
                    };
                    let field = view
                        .fields
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the field disappeared"))?;
                    if field.label != expected {
                        return Err(EditorError::invalid(
                            "the packet field label did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        PacketEdit::SetFieldWidth { index, bits } => {
            if *bits == 0 || *bits > MAX_PACKET_BITS {
                return Err(EditorError::invalid(format!(
                    "a packet field width must be between 1 and {MAX_PACKET_BITS} bits"
                )));
            }
            let field = scanned
                .fields
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("field {index} was not found")))?;
            let new_end = field
                .start
                .checked_add(*bits - 1)
                .ok_or_else(|| EditorError::invalid("packet bit range overflow"))?;
            if new_end >= MAX_PACKET_BITS {
                return Err(EditorError::invalid(
                    "packet bit range exceeds the editor limit",
                ));
            }
            let mut edits = Vec::new();
            if field.explicit {
                let token = packet_range_token(true, field.start, new_end);
                if token != field.raw_range {
                    edits.push(SourceEdit {
                        range: field.range_range.clone(),
                        replacement: token,
                    });
                }
            } else {
                let token = format!("+{bits}");
                if token != field.raw_range {
                    edits.push(SourceEdit {
                        range: field.range_range.clone(),
                        replacement: token,
                    });
                }
            }
            let expected = recompute_packet_ranges(&scanned.fields, Some(*index), Some(*bits));
            for (i, other) in scanned.fields.iter().enumerate().skip(*index + 1) {
                if !other.explicit {
                    continue;
                }
                let (start, end) = expected[i];
                let token = packet_range_token(true, start, end);
                if token != other.raw_range {
                    edits.push(SourceEdit {
                        range: other.range_range.clone(),
                        replacement: token,
                    });
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid(
                    "the packet field width did not change",
                ));
            }
            finish_edit(source, edits, describe_packet(edit), move |after, _| {
                let DiagramDetails::Packet(view) = after.details() else {
                    return Err(EditorError::internal("packet view missing after edit"));
                };
                for (index, (start, end)) in expected.iter().enumerate() {
                    let field = view
                        .fields
                        .get(index)
                        .ok_or_else(|| EditorError::invalid("a packet field disappeared"))?;
                    if field.start != *start || field.end != *end {
                        return Err(EditorError::invalid(
                            "the packet field ranges did not update as expected",
                        ));
                    }
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn apply_generic_packet(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::RenameNode { id, label } => {
            let DiagramDetails::Packet(view) = before.details() else {
                return Err(EditorError::internal("packet view missing"));
            };
            let index = id
                .strip_prefix("packet_")
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|index| *index < view.fields.len())
                .or_else(|| view.fields.iter().find(|f| f.key == *id).map(|f| f.index))
                .ok_or_else(|| {
                    EditorError::not_found(format!("packet field '{id}' was not found"))
                })?;
            apply_packet(
                before,
                &PacketEdit::SetFieldLabel {
                    index,
                    label: label.clone(),
                },
                source,
            )
        }
        Edit::DeleteNode { id } => {
            let DiagramDetails::Packet(view) = before.details() else {
                return Err(EditorError::internal("packet view missing"));
            };
            let index = id
                .strip_prefix("packet_")
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|index| *index < view.fields.len())
                .or_else(|| view.fields.iter().find(|f| f.key == *id).map(|f| f.index))
                .ok_or_else(|| {
                    EditorError::not_found(format!("packet field '{id}' was not found"))
                })?;
            apply_packet(before, &PacketEdit::DeleteField { index }, source)
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for packet diagrams",
        )),
    }
}

pub(crate) fn selection_form_packet(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Packet(view) = diagram.details() else {
        return None;
    };
    let field = view.fields.iter().find(|field| field.key == key)?;
    Some(FormSpec {
        target: field.key.clone(),
        title: format!("Packet field {}", field.label),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: field.label.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "width".to_string(),
                label: "Width (bits)".to_string(),
                value: (field.end.saturating_sub(field.start) + 1).to_string(),
                kind: FieldKind::Number,
                required: true,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_packet(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Packet(view) = diagram.details() else {
        return Err(EditorError::internal("packet view missing"));
    };
    let field = view
        .fields
        .iter()
        .find(|field| field.key == key)
        .ok_or_else(|| EditorError::not_found(format!("packet selection '{key}' was not found")))?;
    let current_width = field.end.saturating_sub(field.start) + 1;
    if let Some(label) = optional_form_value(values, "label") {
        if label != field.label {
            return Ok(Edit::Kind(KindEdit::Packet(PacketEdit::SetFieldLabel {
                index: field.index,
                label,
            })));
        }
    }
    if let Some(width_text) = optional_form_value(values, "width") {
        let width = width_text
            .trim()
            .parse::<u32>()
            .map_err(|_| EditorError::invalid("a packet field width must be a positive integer"))?;
        if width != current_width {
            return Ok(Edit::Kind(KindEdit::Packet(PacketEdit::SetFieldWidth {
                index: field.index,
                bits: width,
            })));
        }
    }
    Err(EditorError::invalid("the packet field did not change"))
}

// ---- Kanban ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KanbanEdit {
    AddColumn {
        id: String,
        label: Option<String>,
    },
    RenameColumn {
        key: String,
        label: String,
    },
    DeleteColumn {
        key: String,
        cascade: bool,
    },
    AddCard {
        column: String,
        id: String,
        label: String,
        meta: Option<String>,
    },
    DeleteCard {
        key: String,
    },
    EditCard {
        key: String,
        id: Option<String>,
        label: Option<String>,
        meta: Option<Option<String>>,
    },
    MoveCard {
        key: String,
        to_column: String,
        before: Option<String>,
        after: Option<String>,
    },
}

pub fn describe_kanban(edit: &KanbanEdit) -> String {
    match edit {
        KanbanEdit::AddColumn { id, .. } => format!("add kanban column {id}"),
        KanbanEdit::RenameColumn { key, label } => {
            format!("rename kanban column {key} to {label}")
        }
        KanbanEdit::DeleteColumn { key, .. } => format!("delete kanban column {key}"),
        KanbanEdit::AddCard { id, .. } => format!("add kanban card {id}"),
        KanbanEdit::DeleteCard { key } => format!("delete kanban card {key}"),
        KanbanEdit::EditCard { key, .. } => format!("edit kanban card {key}"),
        KanbanEdit::MoveCard { key, to_column, .. } => {
            format!("move kanban card {key} to column {to_column}")
        }
    }
}

#[derive(Debug, Clone)]
struct KanbanColumnScan {
    key: String,
    id: String,
    label: String,
    line_index: usize,
    line_range: Range<usize>,
    full_end: usize,
    content_range: Range<usize>,
    indent: String,
    span: Option<SourceSpan>,
}

#[derive(Debug, Clone)]
struct KanbanCardScan {
    key: String,
    id: String,
    label: String,
    meta: Option<String>,
    column_key: String,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    indent: String,
    decorations: Vec<(usize, Range<usize>)>,
    last_line_index: usize,
    last_full_end: usize,
    span: Option<SourceSpan>,
}

#[derive(Debug, Clone)]
struct KanbanScan {
    columns: Vec<KanbanColumnScan>,
    cards: Vec<KanbanCardScan>,
}

fn kanban_parse_token(token: &str) -> (String, Option<String>) {
    let trimmed = token.trim();
    if let Some(open) = trimmed.find('[') {
        if let Some(close) = trimmed.rfind(']') {
            if close > open {
                let id = scan::unquote(trimmed[..open].trim()).to_string();
                let label_raw = trimmed[open + 1..close].trim();
                let label = scan::unquote(label_raw).to_string();
                return (id, if label.is_empty() { None } else { Some(label) });
            }
        }
    }
    (scan::unquote(trimmed).to_string(), None)
}

fn kanban_split_meta(trimmed: &str) -> (&str, Option<&str>) {
    if let Some((left, right)) = trimmed.split_once("@{") {
        let meta = right.trim_end_matches('}').trim();
        (left.trim(), Some(meta))
    } else {
        (trimmed, None)
    }
}

fn validate_kanban_meta(meta: &str) -> Result<Option<String>, EditorError> {
    scan::require_one_line(meta, "kanban metadata")?;
    let trimmed = meta.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut braces = 0i32;
    let mut quote: Option<char> = None;
    for ch in trimmed.chars() {
        if let Some(q) = quote {
            if q != '\'' && ch == '\\' {
                continue;
            }
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => braces += 1,
            '}' => {
                braces -= 1;
                if braces < 0 {
                    return Err(EditorError::invalid(
                        "kanban metadata has an unbalanced '}'",
                    ));
                }
            }
            _ => {}
        }
    }
    if quote.is_some() {
        return Err(EditorError::invalid(
            "kanban metadata has an unbalanced quote",
        ));
    }
    if braces != 0 {
        return Err(EditorError::invalid(
            "kanban metadata has unbalanced braces",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn kanban_scan(source: &str) -> KanbanScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut columns: Vec<KanbanColumnScan> = Vec::new();
    let mut cards: Vec<KanbanCardScan> = Vec::new();
    let mut base_indent: Option<usize> = None;
    let mut current_column: Option<usize> = None;
    let mut skip_header = true;
    let mut last_card: Option<usize> = None;
    for line in &lines {
        let Some((trimmed, content_range, _)) = trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("kanban") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if trimmed.starts_with("::icon") || trimmed.starts_with(":::") {
            if let Some(card_index) = last_card {
                cards[card_index]
                    .decorations
                    .push((line.index, line.start..line.full_end));
                cards[card_index].last_line_index = line.index;
                cards[card_index].last_full_end = line.full_end;
            }
            continue;
        }
        let indent_width = scan::indent_width(line.text);
        let base = *base_indent.get_or_insert(indent_width);
        if indent_width <= base {
            let (id, label) = kanban_parse_token(&trimmed);
            if id.is_empty() {
                continue;
            }
            let key = format!("column:{}", line.index);
            columns.push(KanbanColumnScan {
                key,
                label: label.clone().unwrap_or_else(|| id.clone()),
                id,
                line_index: line.index,
                line_range: line.start..line.full_end,
                full_end: line.full_end,
                content_range: content_range.clone(),
                indent: line.indent().to_string(),
                span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
            });
            current_column = Some(columns.len() - 1);
            last_card = None;
        } else {
            let (task_part, meta) = kanban_split_meta(&trimmed);
            let (id, label) = kanban_parse_token(task_part);
            if id.is_empty() {
                continue;
            }
            if let Some(column_index) = current_column {
                let display_label = label.clone().unwrap_or_else(|| id.clone());
                let key = format!("card:{}", line.index);
                cards.push(KanbanCardScan {
                    key,
                    id,
                    label: display_label,
                    meta: meta.map(str::to_string).filter(|m| !m.is_empty()),
                    column_key: columns[column_index].key.clone(),
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    content_range,
                    indent: line.indent().to_string(),
                    decorations: Vec::new(),
                    last_line_index: line.index,
                    last_full_end: line.full_end,
                    span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
                });
                last_card = Some(cards.len() - 1);
            }
        }
    }
    KanbanScan { columns, cards }
}

pub(crate) fn build_kanban(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> KanbanView {
    let scanned = kanban_scan(source);
    let columns = scanned
        .columns
        .iter()
        .map(|column| KanbanColumnItem {
            key: column.key.clone(),
            id: column.id.clone(),
            label: column.label.clone(),
            line_index: column.line_index,
            span: column.span,
            geometry: layout
                .subgraphs
                .iter()
                .find(|sub| sub.label == column.label)
                .map(|sub| crate::view::ItemGeometry {
                    x: sub.x,
                    y: sub.y,
                    width: sub.width,
                    height: sub.height,
                }),
        })
        .collect();
    let cards = scanned
        .cards
        .iter()
        .map(|card| KanbanCardItem {
            key: card.key.clone(),
            id: card.id.clone(),
            label: card.label.clone(),
            meta: card.meta.clone(),
            column: card.column_key.clone(),
            decorations: card
                .decorations
                .iter()
                .map(|(_, range)| source.get(range.clone()).unwrap_or("").to_string())
                .collect(),
            line_index: card.line_index,
            last_line_index: card.last_line_index,
            span: card.span,
            geometry: layout
                .nodes
                .get(&card.id)
                .or_else(|| {
                    layout
                        .nodes
                        .iter()
                        .find(|(key, _)| key.starts_with(&format!("{}_", card.id)))
                        .map(|(_, node)| node)
                })
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        })
        .collect();
    let _ = graph;
    KanbanView { columns, cards }
}

fn validate_kanban_id(id: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(id, what)?;
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.chars().any(|ch| {
        ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '[' | ']' | '@' | '{' | '}' | ':' | '"' | '\'')
    }) {
        return Err(EditorError::invalid(format!(
            "{what} must be a single word without brackets, braces, quotes or '@'"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_kanban_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a kanban label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid("a kanban label must not be empty"));
    }
    if trimmed.contains("@{") {
        return Err(EditorError::invalid(
            "a kanban label cannot contain '@{' (it starts metadata)",
        ));
    }
    Ok(trimmed.to_string())
}

fn kanban_token(id: &str, label: Option<&str>) -> Result<String, EditorError> {
    let id = validate_kanban_id(id, "a kanban id")?;
    match label {
        Some(label) => {
            let label = validate_kanban_label(label)?;
            if label == id {
                return Ok(id);
            }
            let needs_quotes = label.contains('[')
                || label.contains(']')
                || label.contains('"')
                || label.contains('\'');
            let inner = scan::quote_or_plain(&label, "a kanban label", needs_quotes)?;
            Ok(format!("{id}[{inner}]"))
        }
        None => Ok(id),
    }
}

fn kanban_card_line(
    id: &str,
    label: Option<&str>,
    meta: Option<&str>,
) -> Result<String, EditorError> {
    let mut line = kanban_token(id, label)?;
    if let Some(meta) = meta {
        if let Some(meta) = validate_kanban_meta(meta)? {
            line.push_str(&format!(" @{{ {meta} }}"));
        }
    }
    Ok(line)
}

fn kanban_resolve_column(scanned: &KanbanScan, key: &str) -> Result<usize, EditorError> {
    if let Some(index) = scanned.columns.iter().position(|column| column.key == key) {
        return Ok(index);
    }
    let matches: Vec<usize> = scanned
        .columns
        .iter()
        .enumerate()
        .filter(|(_, column)| column.id == key)
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [single] => Ok(*single),
        [] => Err(EditorError::not_found(format!(
            "kanban column '{key}' was not found"
        ))),
        _ => Err(EditorError::invalid(format!(
            "kanban column key '{key}' is ambiguous; use a column key from the list"
        ))),
    }
}

fn kanban_resolve_card(scanned: &KanbanScan, key: &str) -> Result<usize, EditorError> {
    if let Some(index) = scanned.cards.iter().position(|card| card.key == key) {
        return Ok(index);
    }
    let matches: Vec<usize> = scanned
        .cards
        .iter()
        .enumerate()
        .filter(|(_, card)| card.id == key)
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [single] => Ok(*single),
        [] => Err(EditorError::not_found(format!(
            "kanban card '{key}' was not found"
        ))),
        _ => Err(EditorError::invalid(format!(
            "kanban card key '{key}' is ambiguous; use a card key from the list"
        ))),
    }
}

fn kanban_indent_unit(scanned: &KanbanScan, source: &str) -> String {
    for card in &scanned.cards {
        if let Some(column) = scanned
            .columns
            .iter()
            .find(|column| column.key == card.column_key)
        {
            if let Some(rest) = card.indent.strip_prefix(&column.indent) {
                if !rest.is_empty() {
                    return rest.to_string();
                }
            }
        }
    }
    for line in scan::lines_with_spans(source) {
        if line.indent().contains('\t') {
            return "\t".to_string();
        }
    }
    "  ".to_string()
}

fn kanban_columns_base_indent(scanned: &KanbanScan, source: &str) -> String {
    scanned
        .columns
        .first()
        .map(|column| column.indent.clone())
        .unwrap_or_else(|| first_indent(source))
}

fn kanban_card_insert_pos(
    source: &str,
    scanned: &KanbanScan,
    column_index: usize,
    exclude_card: Option<usize>,
) -> usize {
    let column = &scanned.columns[column_index];
    let mut last_end = column.full_end;
    let mut next_start: Option<usize> = None;
    for card in &scanned.cards {
        if Some(card_index_of(scanned, card)) == exclude_card {
            continue;
        }
        if card.column_key == column.key {
            last_end = last_end.max(card.last_full_end);
        }
    }
    for other in scanned.columns.iter().skip(column_index + 1) {
        if other.line_index > column.line_index {
            next_start = Some(other.line_range.start);
            break;
        }
    }
    let _ = source;
    match next_start {
        Some(next) if next < last_end => next,
        _ => last_end,
    }
    .min(source.len())
}

fn card_index_of(scanned: &KanbanScan, card: &KanbanCardScan) -> usize {
    scanned
        .cards
        .iter()
        .position(|candidate| candidate.key == card.key)
        .unwrap_or(0)
}

fn kanban_cards_in_column<'a>(
    scanned: &'a KanbanScan,
    column_key: &str,
) -> Vec<&'a KanbanCardScan> {
    scanned
        .cards
        .iter()
        .filter(|card| card.column_key == column_key)
        .collect()
}

pub(crate) fn apply_kanban(
    before: &Diagram,
    edit: &KanbanEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Kanban {
        return Err(EditorError::unsupported(format!(
            "{} is not a kanban edit",
            describe_kanban(edit)
        )));
    }
    let scanned = kanban_scan(source);
    match edit {
        KanbanEdit::AddColumn { id, label } => {
            let id = validate_kanban_id(id, "a kanban column id")?;
            if let Some(label) = label {
                validate_kanban_label(label)?;
            }
            if scanned.columns.iter().any(|column| column.id == id) {
                return Err(EditorError::invalid(format!(
                    "kanban column '{id}' already exists"
                )));
            }
            let token = kanban_token(&id, label.as_deref())?;
            let indent = kanban_columns_base_indent(&scanned, source);
            let source_edit =
                scan::insert_lines_edit(source, source.len(), &[format!("{indent}{token}")]);
            let expected_id = id.clone();
            let expected_label = label.clone().unwrap_or_else(|| id.clone());
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    let column = view
                        .columns
                        .iter()
                        .find(|column| column.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the new column did not appear"))?;
                    if column.label != expected_label {
                        return Err(EditorError::invalid("the kanban column label is wrong"));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::RenameColumn { key, label } => {
            let index = kanban_resolve_column(&scanned, key)?;
            let label = validate_kanban_label(label)?;
            let column = &scanned.columns[index];
            let token = kanban_token(&column.id, Some(&label))?;
            let source_edit = SourceEdit {
                range: column.content_range.clone(),
                replacement: token,
            };
            let expected_key = column.key.clone();
            let expected_label = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    let column = view
                        .columns
                        .iter()
                        .find(|column| column.key == expected_key)
                        .ok_or_else(|| EditorError::invalid("the column disappeared"))?;
                    if column.label != expected_label {
                        return Err(EditorError::invalid(
                            "the kanban column label did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::DeleteColumn { key, cascade } => {
            let index = kanban_resolve_column(&scanned, key)?;
            let column = &scanned.columns[index];
            let cards = kanban_cards_in_column(&scanned, &column.key);
            if !cards.is_empty() && !*cascade {
                return Err(EditorError::invalid(format!(
                    "kanban column '{}' has {} card(s); confirm cascade deletion first",
                    column.label,
                    cards.len()
                )));
            }
            let end = cards
                .iter()
                .map(|card| card.last_full_end)
                .max()
                .unwrap_or(column.full_end);
            let start = line_at(source, column.line_index)
                .map(|line| line.start)
                .unwrap_or(column.line_range.start);
            let before_columns = scanned.columns.len();
            let before_cards = scanned.cards.len();
            let removed_cards = cards.len();
            let source_edit = SourceEdit {
                range: start..end.max(start),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    if view.columns.len() != before_columns - 1
                        || view.cards.len() != before_cards - removed_cards
                    {
                        return Err(EditorError::invalid(
                            "deleting the column removed the wrong items",
                        ));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::AddCard {
            column,
            id,
            label,
            meta,
        } => {
            let column_index = kanban_resolve_column(&scanned, column)?;
            let id = validate_kanban_id(id, "a kanban card id")?;
            let label = validate_kanban_label(label)?;
            if let Some(meta) = meta {
                validate_kanban_meta(meta)?;
            }
            if scanned.cards.iter().any(|card| card.id == id) {
                return Err(EditorError::invalid(format!(
                    "kanban card '{id}' already exists"
                )));
            }
            let token = kanban_card_line(&id, Some(&label), meta.as_deref())?;
            let target_column = &scanned.columns[column_index];
            let card_indent = scanned
                .cards
                .iter()
                .find(|card| card.column_key == target_column.key)
                .map(|card| card.indent.clone())
                .unwrap_or_else(|| {
                    format!(
                        "{}{}",
                        target_column.indent,
                        kanban_indent_unit(&scanned, source)
                    )
                });
            let insert_pos = kanban_card_insert_pos(source, &scanned, column_index, None);
            let source_edit =
                scan::insert_lines_edit(source, insert_pos, &[format!("{card_indent}{token}")]);
            let expected_id = id.clone();
            let expected_label = label.clone();
            let expected_meta = meta
                .as_deref()
                .and_then(|m| validate_kanban_meta(m).ok().flatten());
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    let card = view
                        .cards
                        .iter()
                        .find(|card| card.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the new card did not appear"))?;
                    if card.label != expected_label || card.meta != expected_meta {
                        return Err(EditorError::invalid("the kanban card did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::DeleteCard { key } => {
            let index = kanban_resolve_card(&scanned, key)?;
            let card = &scanned.cards[index];
            let start = line_at(source, card.line_index)
                .map(|line| line.start)
                .unwrap_or(card.line_range.start);
            let end = card.last_full_end.max(start);
            let before_cards = scanned.cards.len();
            let source_edit = SourceEdit {
                range: start..end,
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    if view.cards.len() != before_cards - 1 {
                        return Err(EditorError::invalid(
                            "deleting the card changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::EditCard {
            key,
            id,
            label,
            meta,
        } => {
            let index = kanban_resolve_card(&scanned, key)?;
            let card = &scanned.cards[index];
            let new_id = match id {
                Some(id) => validate_kanban_id(id, "a kanban card id")?,
                None => card.id.clone(),
            };
            if new_id != card.id && scanned.cards.iter().any(|other| other.id == new_id) {
                return Err(EditorError::invalid(format!(
                    "kanban card id '{new_id}' already exists"
                )));
            }
            let new_label = match label {
                Some(label) => validate_kanban_label(label)?,
                None => card.label.clone(),
            };
            let new_meta = match meta {
                Some(meta) => match meta {
                    Some(meta) => validate_kanban_meta(meta)?,
                    None => None,
                },
                None => card.meta.clone(),
            };
            if new_id == card.id && new_label == card.label && new_meta == card.meta {
                return Err(EditorError::invalid("the kanban card did not change"));
            }
            let token = kanban_card_line(&new_id, Some(&new_label), new_meta.as_deref())?;
            let source_edit = SourceEdit {
                range: card.content_range.clone(),
                replacement: token,
            };
            let expected_key = card.key.clone();
            let expected_id = new_id.clone();
            let expected_label = new_label.clone();
            let expected_meta = new_meta.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_kanban(edit),
                move |after, _| {
                    let DiagramDetails::Kanban(view) = after.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    let card = view
                        .cards
                        .iter()
                        .find(|card| card.key == expected_key || card.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the card disappeared"))?;
                    if card.id != expected_id
                        || card.label != expected_label
                        || card.meta != expected_meta
                    {
                        return Err(EditorError::invalid("the kanban card did not change"));
                    }
                    Ok(())
                },
            )
        }
        KanbanEdit::MoveCard {
            key,
            to_column,
            before,
            after,
        } => {
            if before.is_some() && after.is_some() {
                return Err(EditorError::invalid(
                    "give only one of before or after as the move anchor",
                ));
            }
            let card_index = kanban_resolve_card(&scanned, key)?;
            let card = &scanned.cards[card_index];
            let target_column_index = kanban_resolve_column(&scanned, to_column)?;
            let target_column = &scanned.columns[target_column_index];
            let anchor_key = before.as_ref().or(after.as_ref());
            let anchor = match anchor_key {
                Some(anchor) => {
                    let anchor_index = kanban_resolve_card(&scanned, anchor)?;
                    if anchor_index == card_index {
                        return Err(EditorError::invalid(
                            "a card cannot be moved relative to itself",
                        ));
                    }
                    let anchor_card = &scanned.cards[anchor_index];
                    if anchor_card.column_key != target_column.key {
                        return Err(EditorError::invalid(
                            "the move anchor card is not in the target column",
                        ));
                    }
                    Some(anchor_card)
                }
                None => None,
            };
            let source_line = line_at(source, card.line_index)
                .ok_or_else(|| EditorError::internal("card line missing"))?;
            let block_start = source_line.start;
            let block_end = card.last_full_end.max(block_start);
            let newline = scan::line_ending(source);
            let old_indent = card.indent.clone();
            let new_indent = scanned
                .cards
                .iter()
                .find(|other| other.column_key == target_column.key && other.key != card.key)
                .map(|other| other.indent.clone())
                .unwrap_or_else(|| {
                    format!(
                        "{}{}",
                        target_column.indent,
                        kanban_indent_unit(&scanned, source)
                    )
                });
            let raw_block = source.get(block_start..block_end).unwrap_or("");
            let mut reindented_lines = Vec::new();
            for line_text in raw_block.split_inclusive('\n') {
                let stripped = line_text.trim_end_matches(['\n', '\r']);
                let body = stripped.strip_prefix(&old_indent).unwrap_or(stripped);
                reindented_lines.push(format!("{new_indent}{body}"));
            }
            let mut moved = reindented_lines.join(newline);
            if moved.is_empty() {
                return Err(EditorError::internal("card block is empty"));
            }
            let insert_pos = match anchor {
                Some(anchor) => {
                    if before.is_some() {
                        line_at(source, anchor.line_index)
                            .map(|line| line.start)
                            .unwrap_or(source.len())
                    } else {
                        anchor.last_full_end
                    }
                }
                None => {
                    kanban_card_insert_pos(source, &scanned, target_column_index, Some(card_index))
                }
            };
            if insert_pos >= block_start && insert_pos <= block_end {
                return Err(EditorError::invalid(
                    "the kanban card is already in that position",
                ));
            }
            if insert_pos < source.len() && !moved.ends_with('\n') {
                moved.push_str(newline);
            }
            let mut edits = vec![SourceEdit {
                range: block_start..block_end,
                replacement: String::new(),
            }];
            edits.push(SourceEdit {
                range: insert_pos..insert_pos,
                replacement: moved,
            });
            let expected_column_id = target_column.id.clone();
            let expected_id = card.id.clone();
            let expected_anchor_before = before
                .as_ref()
                .and_then(|b| scanned.cards.iter().find(|c| c.key == *b || c.id == *b))
                .map(|c| c.id.clone());
            let expected_anchor_after = after
                .as_ref()
                .and_then(|a| scanned.cards.iter().find(|c| c.key == *a || c.id == *a))
                .map(|c| c.id.clone());
            finish_edit(
                source,
                edits,
                describe_kanban(edit),
                move |after_view, _| {
                    let DiagramDetails::Kanban(view) = after_view.details() else {
                        return Err(EditorError::internal("kanban view missing after edit"));
                    };
                    let expected_column = view
                        .columns
                        .iter()
                        .find(|column| column.id == expected_column_id)
                        .map(|column| column.key.clone())
                        .ok_or_else(|| EditorError::invalid("the target column disappeared"))?;
                    let moved_card = view
                        .cards
                        .iter()
                        .find(|c| c.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the moved card disappeared"))?;
                    if moved_card.column != expected_column {
                        return Err(EditorError::invalid(
                            "the moved card is not in the target column",
                        ));
                    }
                    let cards_in_column: Vec<&KanbanCardItem> = view
                        .cards
                        .iter()
                        .filter(|c| c.column == expected_column)
                        .collect();
                    let moved_pos = cards_in_column
                        .iter()
                        .position(|c| c.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the moved card is missing"))?;
                    if let Some(anchor_id) = &expected_anchor_before {
                        let anchor_pos = cards_in_column
                            .iter()
                            .position(|c| c.id == *anchor_id)
                            .ok_or_else(|| EditorError::invalid("the anchor card disappeared"))?;
                        if moved_pos + 1 != anchor_pos {
                            return Err(EditorError::invalid(
                                "the card was not inserted before its anchor",
                            ));
                        }
                    }
                    if let Some(anchor_id) = &expected_anchor_after {
                        let anchor_pos = cards_in_column
                            .iter()
                            .position(|c| c.id == *anchor_id)
                            .ok_or_else(|| EditorError::invalid("the anchor card disappeared"))?;
                        if moved_pos != anchor_pos + 1 {
                            return Err(EditorError::invalid(
                                "the card was not inserted after its anchor",
                            ));
                        }
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn apply_generic_kanban(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::DeleteNode { id } => {
            apply_kanban(before, &KanbanEdit::DeleteCard { key: id.clone() }, source)
        }
        Edit::RenameNode { id, label } => apply_kanban(
            before,
            &KanbanEdit::EditCard {
                key: id.clone(),
                id: None,
                label: Some(label.clone()),
                meta: None,
            },
            source,
        ),
        _ => Err(EditorError::unsupported(
            "this edit is not available for kanban boards",
        )),
    }
}

pub(crate) fn selection_form_kanban(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Kanban(view) = diagram.details() else {
        return None;
    };
    if let Some(column) = view.columns.iter().find(|column| column.key == key) {
        return Some(FormSpec {
            target: column.key.clone(),
            title: format!("Column {}", column.id),
            fields: vec![FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: column.label.clone(),
                kind: FieldKind::Text,
                required: true,
            }],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(card) = view
        .cards
        .iter()
        .find(|card| card.key == key || card.id == key)
    {
        return Some(FormSpec {
            target: card.key.clone(),
            title: format!("Card {}", card.label),
            fields: vec![
                FieldSpec {
                    key: "id".to_string(),
                    label: "Id".to_string(),
                    value: card.id.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: card.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "meta".to_string(),
                    label: "Metadata".to_string(),
                    value: card.meta.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit_kanban(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Kanban(view) = diagram.details() else {
        return Err(EditorError::internal("kanban view missing"));
    };
    if let Some(column) = view.columns.iter().find(|column| column.key == key) {
        let label = form_value(values, "label")?;
        if label == column.label {
            return Err(EditorError::invalid("the kanban column did not change"));
        }
        return Ok(Edit::Kind(KindEdit::Kanban(KanbanEdit::RenameColumn {
            key: column.key.clone(),
            label,
        })));
    }
    if let Some(card) = view
        .cards
        .iter()
        .find(|card| card.key == key || card.id == key)
    {
        let id = optional_form_value(values, "id").filter(|id| id != &card.id);
        let label = optional_form_value(values, "label").filter(|label| label != &card.label);
        let meta = optional_form_value(values, "meta").map(|meta| {
            if meta.trim().is_empty() {
                None
            } else {
                Some(meta)
            }
        });
        let meta = meta.filter(|meta| meta != &card.meta);
        if id.is_none() && label.is_none() && meta.is_none() {
            return Err(EditorError::invalid("the kanban card did not change"));
        }
        return Ok(Edit::Kind(KindEdit::Kanban(KanbanEdit::EditCard {
            key: card.key.clone(),
            id,
            label,
            meta,
        })));
    }
    Err(EditorError::not_found(format!(
        "kanban selection '{key}' was not found"
    )))
}

// ---- Architecture ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchPort {
    Left,
    Right,
    Top,
    Bottom,
}

impl ArchPort {
    fn token(self) -> &'static str {
        match self {
            ArchPort::Left => "L",
            ArchPort::Right => "R",
            ArchPort::Top => "T",
            ArchPort::Bottom => "B",
        }
    }

    fn parse(ch: &str) -> Option<Self> {
        match ch.trim().to_ascii_uppercase().as_str() {
            "L" => Some(ArchPort::Left),
            "R" => Some(ArchPort::Right),
            "T" => Some(ArchPort::Top),
            "B" => Some(ArchPort::Bottom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchitectureEdit {
    AddService {
        id: String,
        label: Option<String>,
        icon: Option<String>,
        parent: Option<String>,
    },
    AddGroup {
        id: String,
        label: Option<String>,
        icon: Option<String>,
        parent: Option<String>,
    },
    AddJunction {
        id: String,
        parent: Option<String>,
    },
    DeleteElement {
        id: String,
        cascade: bool,
    },
    RenameElement {
        id: String,
        label: String,
    },
    SetIcon {
        id: String,
        icon: String,
    },
    SetParent {
        id: String,
        parent: Option<String>,
    },
    AddEdge {
        from: String,
        to: String,
        from_port: Option<ArchPort>,
        to_port: Option<ArchPort>,
        arrow_start: bool,
        arrow_end: bool,
    },
    DeleteEdge {
        index: usize,
    },
    SetEdgePorts {
        index: usize,
        from_port: Option<ArchPort>,
        to_port: Option<ArchPort>,
    },
    SetEdgeArrows {
        index: usize,
        arrow_start: bool,
        arrow_end: bool,
    },
}

pub fn describe_architecture(edit: &ArchitectureEdit) -> String {
    match edit {
        ArchitectureEdit::AddService { id, .. } => format!("add architecture service {id}"),
        ArchitectureEdit::AddGroup { id, .. } => format!("add architecture group {id}"),
        ArchitectureEdit::AddJunction { id, .. } => {
            format!("add architecture junction {id}")
        }
        ArchitectureEdit::DeleteElement { id, .. } => {
            format!("delete architecture element {id}")
        }
        ArchitectureEdit::RenameElement { id, label } => {
            format!("rename architecture element {id} to {label}")
        }
        ArchitectureEdit::SetIcon { id, icon } => {
            format!("set architecture element {id} icon to {icon}")
        }
        ArchitectureEdit::SetParent { id, .. } => {
            format!("set architecture element {id} parent")
        }
        ArchitectureEdit::AddEdge { from, to, .. } => {
            format!("add architecture edge {from} -> {to}")
        }
        ArchitectureEdit::DeleteEdge { index } => {
            format!("delete architecture edge {index}")
        }
        ArchitectureEdit::SetEdgePorts { index, .. } => {
            format!("set architecture edge {index} ports")
        }
        ArchitectureEdit::SetEdgeArrows { index, .. } => {
            format!("set architecture edge {index} arrows")
        }
    }
}

#[derive(Debug, Clone)]
struct ArchElementScan {
    key: String,
    id: String,
    kind: String,
    label: String,
    icon: Option<String>,
    parent: Option<String>,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    span: Option<SourceSpan>,
}

#[derive(Debug, Clone)]
struct ArchEdgeScan {
    key: String,
    index: usize,
    from: String,
    to: String,
    from_port: Option<ArchPort>,
    to_port: Option<ArchPort>,
    arrow_start: bool,
    arrow_end: bool,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    span: Option<SourceSpan>,
}

#[derive(Debug, Clone)]
struct ArchScan {
    elements: Vec<ArchElementScan>,
    edges: Vec<ArchEdgeScan>,
}

fn arch_parse_node(line: &str) -> Option<(String, String, String, Option<String>, Option<String>)> {
    let mut parts = line.splitn(2, ' ');
    let kind = parts.next()?.trim().to_ascii_lowercase();
    let rest = parts.next()?.trim();
    let (node_part, parent) = if let Some((left, right)) = rest.split_once(" in ") {
        (left.trim(), Some(right.trim().to_string()))
    } else {
        (rest, None)
    };
    let label = if let Some(start) = node_part.find('[') {
        if let Some(end) = node_part.rfind(']') {
            if end > start {
                scan::unquote(node_part[start + 1..end].trim()).to_string()
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let id_part = node_part.split('[').next().unwrap_or(node_part).trim();
    let icon = if let Some(paren_start) = id_part.find('(') {
        id_part
            .find(')')
            .map(|paren_end| id_part[paren_start + 1..paren_end].trim().to_string())
    } else {
        None
    };
    let id = id_part
        .split('(')
        .next()
        .unwrap_or(id_part)
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    let label = if label.is_empty() { id.clone() } else { label };
    Some((kind, id, label, parent, icon))
}

fn arch_parse_edge(
    line: &str,
) -> Option<(
    String,
    String,
    Option<ArchPort>,
    Option<ArchPort>,
    bool,
    bool,
)> {
    let arrows = [
        ("<-->", true, true),
        ("<--", true, false),
        ("-->", false, true),
        ("--", false, false),
        ("->", false, true),
    ];
    for (arrow, arrow_start, arrow_end) in arrows {
        if let Some(index) = line.find(arrow) {
            let left = line[..index].trim();
            let right = line[index + arrow.len()..].trim();
            let (from_part, from_port) = match left.split_once(':') {
                Some((id, port)) => (
                    id.trim()
                        .strip_suffix("{group}")
                        .unwrap_or(id.trim())
                        .trim(),
                    ArchPort::parse(port),
                ),
                None => (left.strip_suffix("{group}").unwrap_or(left).trim(), None),
            };
            let (to_part, to_port) = match right.split_once(':') {
                Some((port, id)) => (
                    id.trim()
                        .strip_suffix("{group}")
                        .unwrap_or(id.trim())
                        .trim(),
                    ArchPort::parse(port),
                ),
                None => (right.strip_suffix("{group}").unwrap_or(right).trim(), None),
            };
            if from_part.is_empty() || to_part.is_empty() {
                return None;
            }
            return Some((
                from_part.to_string(),
                to_part.to_string(),
                from_port,
                to_port,
                arrow_start,
                arrow_end,
            ));
        }
    }
    None
}

fn arch_scan(source: &str) -> ArchScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut elements = Vec::new();
    let mut edges = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, _)) = trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("architecture") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if lower.starts_with("align ") || lower.starts_with("title") || lower.starts_with("acc") {
            continue;
        }
        if lower.starts_with("group ") || lower.starts_with("service ") {
            if let Some((kind, id, label, parent, icon)) = arch_parse_node(&trimmed) {
                elements.push(ArchElementScan {
                    key: id.clone(),
                    id,
                    kind,
                    label,
                    icon,
                    parent,
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    content_range,
                    span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
                });
            }
            continue;
        }
        if lower.starts_with("junction ") {
            let rest = trimmed["junction ".len()..].trim();
            let (id_part, parent) = if let Some((left, right)) = rest.split_once(" in ") {
                (left.trim(), Some(right.trim().to_string()))
            } else {
                (rest, None)
            };
            let id = scan::unquote(id_part).to_string();
            if !id.is_empty() {
                elements.push(ArchElementScan {
                    key: id.clone(),
                    id: id.clone(),
                    kind: "junction".to_string(),
                    label: id,
                    icon: None,
                    parent,
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    content_range,
                    span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
                });
            }
            continue;
        }
        if let Some((from, to, from_port, to_port, arrow_start, arrow_end)) =
            arch_parse_edge(&trimmed)
        {
            let index = edges.len();
            edges.push(ArchEdgeScan {
                key: format!("edge:{index}"),
                index,
                from,
                to,
                from_port,
                to_port,
                arrow_start,
                arrow_end,
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range,
                span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
            });
        }
    }
    ArchScan { elements, edges }
}

pub(crate) fn build_architecture(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> ArchitectureView {
    let scanned = arch_scan(source);
    let elements = scanned
        .elements
        .iter()
        .map(|element| ArchitectureElementItem {
            key: element.key.clone(),
            id: element.id.clone(),
            label: element.label.clone(),
            kind: element.kind.clone(),
            icon: element.icon.clone(),
            parent: element.parent.clone(),
            line_index: element.line_index,
            span: element.span,
            geometry: layout
                .nodes
                .get(&element.id)
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        })
        .collect();
    let edges = scanned
        .edges
        .iter()
        .map(|edge| ArchitectureEdgeItem {
            key: edge.key.clone(),
            index: edge.index,
            from: edge.from.clone(),
            to: edge.to.clone(),
            from_port: edge.from_port.map(|p| p.token().to_string()),
            to_port: edge.to_port.map(|p| p.token().to_string()),
            arrow_start: edge.arrow_start,
            arrow_end: edge.arrow_end,
            label: None,
            line_index: edge.line_index,
            span: edge.span,
        })
        .collect();
    let _ = graph;
    ArchitectureView { elements, edges }
}

fn validate_arch_id(id: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(id, what)?;
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.chars().any(|ch| {
        ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, '(' | ')' | '[' | ']' | ':' | '"' | '\'')
    }) {
        return Err(EditorError::invalid(format!(
            "{what} must be a single word without brackets, parentheses or colons"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_arch_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "an architecture label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(
            "an architecture label must not be empty",
        ));
    }
    if trimmed.contains('"') || trimmed.contains('\'') {
        return Err(EditorError::invalid(
            "an architecture label cannot contain quotes",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_arch_icon(icon: &str) -> Result<String, EditorError> {
    let trimmed = icon.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || ch == '(' || ch == ')' || ch == '[' || ch == ']')
    {
        return Err(EditorError::invalid(
            "an architecture icon must be a bare word",
        ));
    }
    Ok(trimmed.to_string())
}

fn arch_label_token(label: &str) -> String {
    if label.contains('[') || label.contains(']') {
        format!("[\"{label}\"]")
    } else {
        format!("[{label}]")
    }
}

fn arch_node_line(
    kind: &str,
    id: &str,
    label: Option<&str>,
    icon: Option<&str>,
    parent: Option<&str>,
) -> Result<String, EditorError> {
    let id = validate_arch_id(id, "an architecture id")?;
    let mut token = format!("{kind} {id}");
    if let Some(icon) = icon {
        let icon = validate_arch_icon(icon)?;
        if !icon.is_empty() {
            token.push('(');
            token.push_str(&icon);
            token.push(')');
        }
    }
    if let Some(label) = label {
        let label = validate_arch_label(label)?;
        token.push_str(&arch_label_token(&label));
    }
    if let Some(parent) = parent {
        let parent = validate_arch_id(parent, "an architecture parent group")?;
        token.push_str(&format!(" in {parent}"));
    }
    Ok(token)
}

fn arch_join_edge(
    from: &str,
    to: &str,
    from_port: Option<ArchPort>,
    to_port: Option<ArchPort>,
    arrow_start: bool,
    arrow_end: bool,
) -> String {
    let arrow = match (arrow_start, arrow_end) {
        (true, true) => "<-->",
        (true, false) => "<--",
        (false, true) => "-->",
        (false, false) => "--",
    };
    let left = match from_port {
        Some(port) => format!("{from}:{}", port.token()),
        None => from.to_string(),
    };
    let right = match to_port {
        Some(port) => format!("{}:{to}", port.token()),
        None => to.to_string(),
    };
    format!("{left} {arrow} {right}")
}

fn arch_find(scanned: &ArchScan, id: &str) -> Option<usize> {
    scanned.elements.iter().position(|element| element.id == id)
}

fn arch_group_exists(scanned: &ArchScan, id: &str) -> bool {
    scanned
        .elements
        .iter()
        .any(|element| element.id == id && element.kind == "group")
}

fn arch_parent_cycle(scanned: &ArchScan, id: &str, new_parent: &str) -> bool {
    let mut current = Some(new_parent.to_string());
    let mut steps = 0usize;
    while let Some(parent) = current {
        if parent == id {
            return true;
        }
        steps += 1;
        if steps > scanned.elements.len() + 1 {
            return true;
        }
        current = scanned
            .elements
            .iter()
            .find(|element| element.id == parent)
            .and_then(|element| element.parent.clone());
    }
    false
}

pub(crate) fn apply_architecture(
    before: &Diagram,
    edit: &ArchitectureEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Architecture {
        return Err(EditorError::unsupported(format!(
            "{} is not an architecture edit",
            describe_architecture(edit)
        )));
    }
    let scanned = arch_scan(source);
    match edit {
        ArchitectureEdit::AddService {
            id,
            label,
            icon,
            parent,
        } => {
            let id = validate_arch_id(id, "an architecture service id")?;
            if arch_find(&scanned, &id).is_some() {
                return Err(EditorError::invalid(format!(
                    "architecture element '{id}' already exists"
                )));
            }
            if let Some(parent) = parent {
                if !arch_group_exists(&scanned, parent) {
                    return Err(EditorError::not_found(format!(
                        "architecture group '{parent}' was not found"
                    )));
                }
            }
            let line = arch_node_line(
                "service",
                &id,
                label.as_deref(),
                icon.as_deref(),
                parent.as_deref(),
            )?;
            let source_edit = append_line(source, &line, "architecture-beta");
            let expected_id = id.clone();
            let expected_label = label.clone().unwrap_or_else(|| id.clone());
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the new service did not appear"))?;
                    if element.label != expected_label || element.kind != "service" {
                        return Err(EditorError::invalid(
                            "the architecture service did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::AddGroup {
            id,
            label,
            icon,
            parent,
        } => {
            let id = validate_arch_id(id, "an architecture group id")?;
            if arch_find(&scanned, &id).is_some() {
                return Err(EditorError::invalid(format!(
                    "architecture element '{id}' already exists"
                )));
            }
            if let Some(parent) = parent {
                if parent == &id {
                    return Err(EditorError::invalid(
                        "an architecture group cannot contain itself",
                    ));
                }
                if !arch_group_exists(&scanned, parent) {
                    return Err(EditorError::not_found(format!(
                        "architecture group '{parent}' was not found"
                    )));
                }
            }
            let line = arch_node_line(
                "group",
                &id,
                label.as_deref(),
                icon.as_deref(),
                parent.as_deref(),
            )?;
            let source_edit = append_line(source, &line, "architecture-beta");
            let expected_id = id.clone();
            let expected_label = label.clone().unwrap_or_else(|| id.clone());
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the new group did not appear"))?;
                    if element.label != expected_label || element.kind != "group" {
                        return Err(EditorError::invalid(
                            "the architecture group did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::AddJunction { id, parent } => {
            let id = validate_arch_id(id, "an architecture junction id")?;
            if arch_find(&scanned, &id).is_some() {
                return Err(EditorError::invalid(format!(
                    "architecture element '{id}' already exists"
                )));
            }
            if let Some(parent) = parent {
                if !arch_group_exists(&scanned, parent) {
                    return Err(EditorError::not_found(format!(
                        "architecture group '{parent}' was not found"
                    )));
                }
            }
            let mut line = format!("junction {id}");
            if let Some(parent) = parent {
                let parent = validate_arch_id(parent, "an architecture parent group")?;
                line.push_str(&format!(" in {parent}"));
            }
            let source_edit = append_line(source, &line, "architecture-beta");
            let expected_id = id.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the new junction did not appear"))?;
                    if element.kind != "junction" {
                        return Err(EditorError::invalid("the architecture junction is wrong"));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::DeleteElement { id, cascade } => {
            let index = arch_find(&scanned, id).ok_or_else(|| {
                EditorError::not_found(format!("architecture element '{id}' was not found"))
            })?;
            let element = &scanned.elements[index];
            if element.kind == "group" && !*cascade {
                let children: Vec<String> = scanned
                    .elements
                    .iter()
                    .filter(|other| other.parent.as_deref() == Some(id.as_str()))
                    .map(|other| other.id.clone())
                    .collect();
                if !children.is_empty() {
                    return Err(EditorError::invalid(format!(
                        "architecture group '{id}' contains: {}; confirm cascade deletion first",
                        children.join(", ")
                    )));
                }
            }
            let mut removed_ids = vec![id.clone()];
            if element.kind == "group" && *cascade {
                loop {
                    let mut added = false;
                    for other in &scanned.elements {
                        if let Some(parent) = &other.parent {
                            if removed_ids.iter().any(|removed| removed == parent)
                                && !removed_ids.iter().any(|removed| removed == &other.id)
                            {
                                removed_ids.push(other.id.clone());
                                added = true;
                            }
                        }
                    }
                    if !added {
                        break;
                    }
                }
            }
            let mut ranges: Vec<Range<usize>> = Vec::new();
            for other in &scanned.elements {
                if removed_ids.iter().any(|removed| removed == &other.id) {
                    ranges.push(other.line_range.clone());
                }
            }
            let before_edges = scanned.edges.len();
            for edge in &scanned.edges {
                if removed_ids
                    .iter()
                    .any(|removed| removed == &edge.from || removed == &edge.to)
                {
                    ranges.push(edge.line_range.clone());
                }
            }
            ranges.sort_by_key(|range| range.start);
            ranges.dedup_by(|a, b| a == b);
            let removed_count = ranges.len();
            let before_elements = scanned.elements.len();
            let removed_elements = removed_ids.len();
            let removed_edges = scanned
                .edges
                .iter()
                .filter(|edge| {
                    removed_ids
                        .iter()
                        .any(|removed| removed == &edge.from || removed == &edge.to)
                })
                .count();
            let edits = ranges
                .into_iter()
                .map(|range| SourceEdit {
                    range,
                    replacement: String::new(),
                })
                .collect();
            finish_edit(
                source,
                edits,
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    if view.elements.len() != before_elements - removed_elements
                        || view.edges.len() != before_edges - removed_edges
                    {
                        return Err(EditorError::invalid(
                            "deleting the architecture element removed the wrong items",
                        ));
                    }
                    if view
                        .elements
                        .iter()
                        .any(|element| removed_ids.iter().any(|removed| element.id == *removed))
                    {
                        return Err(EditorError::invalid(
                            "an architecture element survived deletion",
                        ));
                    }
                    if view.edges.iter().any(|edge| {
                        removed_ids
                            .iter()
                            .any(|removed| edge.from == *removed || edge.to == *removed)
                    }) {
                        return Err(EditorError::invalid(
                            "an architecture edge survived deletion",
                        ));
                    }
                    let _ = removed_count;
                    Ok(())
                },
            )
        }
        ArchitectureEdit::RenameElement { id, label } => {
            let index = arch_find(&scanned, id).ok_or_else(|| {
                EditorError::not_found(format!("architecture element '{id}' was not found"))
            })?;
            let label = validate_arch_label(label)?;
            let element = &scanned.elements[index];
            if element.kind == "junction" {
                return Err(EditorError::unsupported(
                    "architecture junctions have no label in this renderer",
                ));
            }
            let line = arch_node_line(
                &element.kind,
                &element.id,
                Some(&label),
                element.icon.as_deref(),
                element.parent.as_deref(),
            )?;
            let source_edit = SourceEdit {
                range: element.content_range.clone(),
                replacement: line,
            };
            let expected_id = element.id.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the element disappeared"))?;
                    if element.label != label {
                        return Err(EditorError::invalid(
                            "the architecture label did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::SetIcon { id, icon } => {
            let index = arch_find(&scanned, id).ok_or_else(|| {
                EditorError::not_found(format!("architecture element '{id}' was not found"))
            })?;
            let element = &scanned.elements[index];
            if element.kind == "junction" {
                return Err(EditorError::unsupported(
                    "architecture junctions have no icon",
                ));
            }
            let icon = validate_arch_icon(icon)?;
            let icon_option = if icon.is_empty() {
                None
            } else {
                Some(icon.as_str())
            };
            let line = arch_node_line(
                &element.kind,
                &element.id,
                Some(&element.label),
                icon_option,
                element.parent.as_deref(),
            )?;
            let source_edit = SourceEdit {
                range: element.content_range.clone(),
                replacement: line,
            };
            let expected_id = element.id.clone();
            let expected_icon = if icon.is_empty() {
                None
            } else {
                Some(icon.clone())
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the element disappeared"))?;
                    if element.icon != expected_icon {
                        return Err(EditorError::invalid("the architecture icon did not change"));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::SetParent { id, parent } => {
            let index = arch_find(&scanned, id).ok_or_else(|| {
                EditorError::not_found(format!("architecture element '{id}' was not found"))
            })?;
            let element = &scanned.elements[index];
            if let Some(parent) = parent {
                if parent == id {
                    return Err(EditorError::invalid(
                        "an architecture element cannot be its own parent",
                    ));
                }
                if !arch_group_exists(&scanned, parent) {
                    return Err(EditorError::not_found(format!(
                        "architecture group '{parent}' was not found"
                    )));
                }
                if arch_parent_cycle(&scanned, id, parent) {
                    return Err(EditorError::invalid(
                        "setting the architecture parent would create a cycle",
                    ));
                }
            }
            let line = arch_node_line(
                &element.kind,
                &element.id,
                Some(&element.label),
                element.icon.as_deref(),
                parent.as_deref(),
            )?;
            let source_edit = SourceEdit {
                range: element.content_range.clone(),
                replacement: line,
            };
            let expected_id = element.id.clone();
            let expected_parent = parent.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let element = view
                        .elements
                        .iter()
                        .find(|element| element.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the element disappeared"))?;
                    if element.parent != expected_parent {
                        return Err(EditorError::invalid(
                            "the architecture parent did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::AddEdge {
            from,
            to,
            from_port,
            to_port,
            arrow_start,
            arrow_end,
        } => {
            let from = validate_arch_id(from, "an architecture edge endpoint")?;
            let to = validate_arch_id(to, "an architecture edge endpoint")?;
            if arch_find(&scanned, &from).is_none() {
                return Err(EditorError::not_found(format!(
                    "architecture element '{from}' was not found"
                )));
            }
            if arch_find(&scanned, &to).is_none() {
                return Err(EditorError::not_found(format!(
                    "architecture element '{to}' was not found"
                )));
            }
            let line = arch_join_edge(&from, &to, *from_port, *to_port, *arrow_start, *arrow_end);
            let source_edit = append_line(source, &line, "architecture-beta");
            let expected_from = from.clone();
            let expected_to = to.clone();
            let expected_from_port = from_port.map(|p| p.token().to_string());
            let expected_to_port = to_port.map(|p| p.token().to_string());
            let new_index = scanned.edges.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let edge = view
                        .edges
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new edge did not appear"))?;
                    if edge.from != expected_from
                        || edge.to != expected_to
                        || edge.from_port != expected_from_port
                        || edge.to_port != expected_to_port
                        || edge.arrow_start != *arrow_start
                        || edge.arrow_end != *arrow_end
                    {
                        return Err(EditorError::invalid(
                            "the architecture edge did not round-trip",
                        ));
                    }
                    let _ = (&after.graph().arch_edge_ports, new_index);
                    Ok(())
                },
            )
        }
        ArchitectureEdit::DeleteEdge { index } => {
            let edge = scanned
                .edges
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("edge {index} was not found")))?;
            let before_count = scanned.edges.len();
            let source_edit = SourceEdit {
                range: edge.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    if view.edges.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the edge changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::SetEdgePorts {
            index,
            from_port,
            to_port,
        } => {
            let edge = scanned
                .edges
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("edge {index} was not found")))?;
            let line = arch_join_edge(
                &edge.from,
                &edge.to,
                *from_port,
                *to_port,
                edge.arrow_start,
                edge.arrow_end,
            );
            let source_edit = SourceEdit {
                range: edge.content_range.clone(),
                replacement: line,
            };
            let expected_from = from_port.map(|p| p.token().to_string());
            let expected_to = to_port.map(|p| p.token().to_string());
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let edge = view
                        .edges
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the edge disappeared"))?;
                    if edge.from_port != expected_from || edge.to_port != expected_to {
                        return Err(EditorError::invalid(
                            "the architecture ports did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ArchitectureEdit::SetEdgeArrows {
            index,
            arrow_start,
            arrow_end,
        } => {
            let edge = scanned
                .edges
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("edge {index} was not found")))?;
            let line = arch_join_edge(
                &edge.from,
                &edge.to,
                edge.from_port,
                edge.to_port,
                *arrow_start,
                *arrow_end,
            );
            let source_edit = SourceEdit {
                range: edge.content_range.clone(),
                replacement: line,
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_architecture(edit),
                move |after, _| {
                    let DiagramDetails::Architecture(view) = after.details() else {
                        return Err(EditorError::internal(
                            "architecture view missing after edit",
                        ));
                    };
                    let edge = view
                        .edges
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the edge disappeared"))?;
                    if edge.arrow_start != *arrow_start || edge.arrow_end != *arrow_end {
                        return Err(EditorError::invalid(
                            "the architecture arrows did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn apply_generic_architecture(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { id, label, .. } => apply_architecture(
            before,
            &ArchitectureEdit::AddService {
                id: id.clone(),
                label: if label == id || label.is_empty() {
                    None
                } else {
                    Some(label.clone())
                },
                icon: None,
                parent: None,
            },
            source,
        ),
        Edit::DeleteNode { id } => apply_architecture(
            before,
            &ArchitectureEdit::DeleteElement {
                id: id.clone(),
                cascade: true,
            },
            source,
        ),
        Edit::RenameNode { id, label } => apply_architecture(
            before,
            &ArchitectureEdit::RenameElement {
                id: id.clone(),
                label: label.clone(),
            },
            source,
        ),
        Edit::AddEdge { from, to, .. } => apply_architecture(
            before,
            &ArchitectureEdit::AddEdge {
                from: from.clone(),
                to: to.clone(),
                from_port: None,
                to_port: None,
                arrow_start: false,
                arrow_end: true,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Architecture(view) = before.details() else {
                return Err(EditorError::internal("architecture view missing"));
            };
            let edge = view
                .edges
                .iter()
                .find(|edge| edge.from == *from && edge.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!(
                        "architecture edge {from} -> {to} was not found"
                    ))
                })?;
            apply_architecture(
                before,
                &ArchitectureEdit::DeleteEdge { index: edge.index },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for architecture diagrams",
        )),
    }
}

fn parse_arch_port_text(text: &str) -> Result<Option<ArchPort>, EditorError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    ArchPort::parse(trimmed)
        .map(Some)
        .ok_or_else(|| EditorError::invalid(format!("unknown architecture port '{trimmed}'")))
}

pub(crate) fn selection_form_architecture(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Architecture(view) = diagram.details() else {
        return None;
    };
    if let Some(element) = view
        .elements
        .iter()
        .find(|element| element.key == key || element.id == key)
    {
        return Some(FormSpec {
            target: element.key.clone(),
            title: format!("Architecture {}", element.id),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: element.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "icon".to_string(),
                    label: "Icon".to_string(),
                    value: element.icon.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "parent".to_string(),
                    label: "Parent".to_string(),
                    value: element.parent.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(edge) = view.edges.iter().find(|edge| edge.key == key) {
        let ports = ["", "L", "R", "T", "B"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        return Some(FormSpec {
            target: edge.key.clone(),
            title: format!("Architecture edge {} -> {}", edge.from, edge.to),
            fields: vec![
                FieldSpec {
                    key: "from_port".to_string(),
                    label: "From port".to_string(),
                    value: edge.from_port.clone().unwrap_or_default(),
                    kind: FieldKind::Choice(ports.clone()),
                    required: false,
                },
                FieldSpec {
                    key: "to_port".to_string(),
                    label: "To port".to_string(),
                    value: edge.to_port.clone().unwrap_or_default(),
                    kind: FieldKind::Choice(ports),
                    required: false,
                },
                FieldSpec {
                    key: "arrow_start".to_string(),
                    label: "Arrow at start".to_string(),
                    value: edge.arrow_start.to_string(),
                    kind: FieldKind::Bool,
                    required: false,
                },
                FieldSpec {
                    key: "arrow_end".to_string(),
                    label: "Arrow at end".to_string(),
                    value: edge.arrow_end.to_string(),
                    kind: FieldKind::Bool,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit_architecture(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Architecture(view) = diagram.details() else {
        return Err(EditorError::internal("architecture view missing"));
    };
    if let Some(element) = view
        .elements
        .iter()
        .find(|element| element.key == key || element.id == key)
    {
        if let Some(label) = optional_form_value(values, "label") {
            if label != element.label {
                return Ok(Edit::Kind(KindEdit::Architecture(
                    ArchitectureEdit::RenameElement {
                        id: element.id.clone(),
                        label,
                    },
                )));
            }
        }
        if let Some(icon) = optional_form_value(values, "icon") {
            if (if icon.is_empty() {
                None
            } else {
                Some(icon.clone())
            }) != element.icon
            {
                return Ok(Edit::Kind(KindEdit::Architecture(
                    ArchitectureEdit::SetIcon {
                        id: element.id.clone(),
                        icon,
                    },
                )));
            }
        }
        if let Some(parent) = optional_form_value(values, "parent") {
            let parent = if parent.trim().is_empty() {
                None
            } else {
                Some(parent.trim().to_string())
            };
            if parent != element.parent {
                return Ok(Edit::Kind(KindEdit::Architecture(
                    ArchitectureEdit::SetParent {
                        id: element.id.clone(),
                        parent,
                    },
                )));
            }
        }
        return Err(EditorError::invalid(
            "the architecture element did not change",
        ));
    }
    if let Some(edge) = view.edges.iter().find(|edge| edge.key == key) {
        let from_port = match optional_form_value(values, "from_port") {
            Some(text) => parse_arch_port_text(&text)?,
            None => edge.from_port.as_deref().and_then(ArchPort::parse),
        };
        let to_port = match optional_form_value(values, "to_port") {
            Some(text) => parse_arch_port_text(&text)?,
            None => edge.to_port.as_deref().and_then(ArchPort::parse),
        };
        let from_changed = from_port.map(|p| p.token().to_string()) != edge.from_port;
        let to_changed = to_port.map(|p| p.token().to_string()) != edge.to_port;
        if from_changed || to_changed {
            return Ok(Edit::Kind(KindEdit::Architecture(
                ArchitectureEdit::SetEdgePorts {
                    index: edge.index,
                    from_port,
                    to_port,
                },
            )));
        }
        let arrow_start = optional_form_value(values, "arrow_start")
            .map(|v| matches!(v.trim(), "true" | "1" | "yes"))
            .unwrap_or(edge.arrow_start);
        let arrow_end = optional_form_value(values, "arrow_end")
            .map(|v| matches!(v.trim(), "true" | "1" | "yes"))
            .unwrap_or(edge.arrow_end);
        if arrow_start != edge.arrow_start || arrow_end != edge.arrow_end {
            return Ok(Edit::Kind(KindEdit::Architecture(
                ArchitectureEdit::SetEdgeArrows {
                    index: edge.index,
                    arrow_start,
                    arrow_end,
                },
            )));
        }
        return Err(EditorError::invalid("the architecture edge did not change"));
    }
    Err(EditorError::not_found(format!(
        "architecture selection '{key}' was not found"
    )))
}

// ---- GitGraph --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitCommitType {
    Normal,
    Reverse,
    Highlight,
}

impl GitCommitType {
    fn attr(self) -> Option<&'static str> {
        match self {
            GitCommitType::Normal => None,
            GitCommitType::Reverse => Some("REVERSE"),
            GitCommitType::Highlight => Some("HIGHLIGHT"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            GitCommitType::Normal => "Normal",
            GitCommitType::Reverse => "Reverse",
            GitCommitType::Highlight => "Highlight",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_uppercase().as_str() {
            "NORMAL" => Some(GitCommitType::Normal),
            "REVERSE" => Some(GitCommitType::Reverse),
            "HIGHLIGHT" => Some(GitCommitType::Highlight),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GitGraphEdit {
    AddCommit {
        branch: Option<String>,
        id: Option<String>,
        message: Option<String>,
        tags: Vec<String>,
        commit_type: Option<GitCommitType>,
    },
    EditCommit {
        commit_index: usize,
        message: Option<Option<String>>,
        id: Option<Option<String>>,
        tags: Option<Vec<String>>,
        commit_type: Option<GitCommitType>,
    },
    DeleteCommit {
        commit_index: usize,
    },
    AddBranch {
        name: String,
        order: Option<f32>,
    },
    Checkout {
        name: String,
    },
    AddMerge {
        from_branch: String,
        id: Option<String>,
        tags: Vec<String>,
        commit_type: Option<GitCommitType>,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
}

pub fn describe_gitgraph(edit: &GitGraphEdit) -> String {
    match edit {
        GitGraphEdit::AddCommit { .. } => "add gitGraph commit".to_string(),
        GitGraphEdit::EditCommit { commit_index, .. } => {
            format!("edit gitGraph commit {commit_index}")
        }
        GitGraphEdit::DeleteCommit { commit_index } => {
            format!("delete gitGraph commit {commit_index}")
        }
        GitGraphEdit::AddBranch { name, .. } => format!("add gitGraph branch {name}"),
        GitGraphEdit::Checkout { name } => format!("checkout gitGraph branch {name}"),
        GitGraphEdit::AddMerge { from_branch, .. } => {
            format!("merge gitGraph branch {from_branch}")
        }
        GitGraphEdit::SetDirection { direction } => format!("set direction {direction:?}"),
    }
}

#[derive(Debug, Clone)]
struct GitCommitScan {
    index: usize,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    is_merge: bool,
    merge_from: Option<String>,
    branch: String,
    id: Option<String>,
    message: Option<String>,
    tags: Vec<String>,
    commit_type: String,
    raw_type: Option<GitCommitType>,
}

#[derive(Debug, Clone)]
struct GitScan {
    direction: Option<String>,
    active_branch: String,
    branches: Vec<String>,
    commits: Vec<GitCommitScan>,
}

fn gitgraph_attr(line: &str, key: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{}:", key);
    let mut start = 0usize;
    while let Some(idx) = lower[start..].find(&needle) {
        let offset = start + idx;
        let before_ok = offset == 0 || !line.as_bytes()[offset - 1].is_ascii_alphanumeric();
        if before_ok {
            if let Some(value) = gitgraph_attr_at(line, offset + needle.len()) {
                return Some(value);
            }
        }
        start = offset + needle.len();
    }
    None
}

fn gitgraph_attrs(line: &str, key: &str) -> Vec<String> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{}:", key);
    let mut out = Vec::new();
    let mut start = 0usize;
    while let Some(idx) = lower[start..].find(&needle) {
        let offset = start + idx;
        let before_ok = offset == 0 || !line.as_bytes()[offset - 1].is_ascii_alphanumeric();
        if before_ok {
            if let Some((value, next)) = gitgraph_attr_at_with_next(line, offset + needle.len()) {
                out.push(value);
                start = next.max(offset + needle.len());
                continue;
            }
        }
        start = offset + needle.len();
    }
    out
}

fn gitgraph_attr_at(line: &str, start: usize) -> Option<String> {
    gitgraph_attr_at_with_next(line, start).map(|(value, _)| value)
}

fn gitgraph_attr_at_with_next(line: &str, start: usize) -> Option<(String, usize)> {
    let bytes = line.as_bytes();
    let mut idx = start;
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    if idx >= bytes.len() {
        return None;
    }
    let first = bytes[idx] as char;
    if first == '"' || first == '\'' {
        idx += 1;
        let begin = idx;
        while idx < bytes.len() && bytes[idx] as char != first {
            idx += 1;
        }
        let value = line.get(begin..idx).unwrap_or("").to_string();
        return Some((value, (idx + 1).min(bytes.len())));
    }
    let begin = idx;
    while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() && bytes[idx] != b',' {
        idx += 1;
    }
    Some((line.get(begin..idx).unwrap_or("").to_string(), idx))
}

fn gitgraph_scan(source: &str) -> GitScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut direction = None;
    let mut active_branch = "main".to_string();
    let mut branches = vec!["main".to_string()];
    let mut commits = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, _)) = trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("gitgraph") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if lower.starts_with("title")
            || lower.starts_with("cherry-pick")
            || lower.starts_with("cherrypick")
        {
            continue;
        }
        if lower.starts_with("direction ") {
            let token = trimmed["direction ".len()..].trim();
            if mermaid_rs_renderer::Direction::from_token(token).is_some() {
                direction = Some(token.to_ascii_uppercase());
            }
            continue;
        }
        if trimmed.eq_ignore_ascii_case("LR")
            || trimmed.eq_ignore_ascii_case("TB")
            || trimmed.eq_ignore_ascii_case("BT")
        {
            direction = Some(trimmed.to_ascii_uppercase());
            continue;
        }
        if lower.starts_with("branch ") {
            let name = trimmed[7..].trim().to_string();
            if !name.is_empty() {
                if !branches.iter().any(|branch| branch == &name) {
                    branches.push(name.clone());
                }
                active_branch = name;
            }
            continue;
        }
        if lower.starts_with("checkout ") || lower.starts_with("switch ") {
            let name = if lower.starts_with("checkout ") {
                trimmed[9..].trim()
            } else {
                trimmed[7..].trim()
            };
            if !name.is_empty() {
                if !branches.iter().any(|branch| branch == name) {
                    branches.push(name.to_string());
                }
                active_branch = name.to_string();
            }
            continue;
        }
        if lower.starts_with("merge ") {
            let raw_from = trimmed[6..].trim().to_string();
            if raw_from.is_empty() {
                continue;
            }
            let id = gitgraph_attr(&trimmed, "id");
            let tags = gitgraph_attrs(&trimmed, "tag");
            let raw_type =
                gitgraph_attr(&trimmed, "type").and_then(|value| GitCommitType::parse(&value));
            let message = Some(format!("merged branch {raw_from} into {active_branch}"));
            commits.push(GitCommitScan {
                index: commits.len(),
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                is_merge: true,
                merge_from: Some(raw_from),
                branch: active_branch.clone(),
                id,
                message,
                tags,
                commit_type: "Merge".to_string(),
                raw_type,
            });
            continue;
        }
        if lower.starts_with("commit") {
            let id = gitgraph_attr(&trimmed, "id");
            let message = gitgraph_attr(&trimmed, "msg");
            let tags = gitgraph_attrs(&trimmed, "tag");
            let raw_type =
                gitgraph_attr(&trimmed, "type").and_then(|value| GitCommitType::parse(&value));
            commits.push(GitCommitScan {
                index: commits.len(),
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                is_merge: false,
                merge_from: None,
                branch: active_branch.clone(),
                id,
                message,
                tags,
                commit_type: raw_type.unwrap_or(GitCommitType::Normal).name().to_string(),
                raw_type,
            });
        }
    }
    GitScan {
        direction,
        active_branch,
        branches,
        commits,
    }
}

pub(crate) fn build_gitgraph(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> GitGraphView {
    let scanned = gitgraph_scan(source);
    let commits = scanned
        .commits
        .iter()
        .map(|commit| GitGraphCommitItem {
            key: format!("commit:{}", commit.index),
            index: commit.index,
            id: commit.id.clone(),
            message: commit.message.clone(),
            tags: commit.tags.clone(),
            commit_type: commit.commit_type.clone(),
            branch: commit.branch.clone(),
            line_index: commit.line_index,
            span: Some(SourceSpan::new(
                commit.line_range.start,
                commit.line_range.end,
                commit.line_index,
            )),
        })
        .collect();
    let branches = if scanned.branches.is_empty() {
        graph
            .gitgraph
            .branches
            .iter()
            .map(|branch| branch.name.clone())
            .collect()
    } else {
        scanned.branches.clone()
    };
    let _ = layout;
    GitGraphView {
        direction: scanned.direction,
        active_branch: scanned.active_branch,
        branches,
        commits,
    }
}

fn validate_git_name(name: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(name, what)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || ch == ',' || ch == ':')
    {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain whitespace, commas or colons"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_git_value(value: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(value, what)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains('"') && trimmed.contains('\'') {
        return Err(EditorError::invalid(format!(
            "{what} containing both quote characters cannot be quoted safely"
        )));
    }
    Ok(trimmed.to_string())
}

fn gitgraph_attr_value(value: &str) -> Result<String, EditorError> {
    if value.contains('"') {
        if value.contains('\'') {
            return Err(EditorError::invalid(
                "a gitGraph attribute cannot contain both quote characters",
            ));
        }
        Ok(format!("'{value}'"))
    } else {
        Ok(format!("\"{value}\""))
    }
}

fn gitgraph_line(
    keyword: &str,
    base: Option<&str>,
    id: Option<&str>,
    message: Option<&str>,
    tags: &[String],
    commit_type: Option<GitCommitType>,
) -> Result<String, EditorError> {
    let mut line = match base {
        Some(base) => format!("{keyword} {base}"),
        None => keyword.to_string(),
    };
    if let Some(id) = id {
        line.push_str(&format!(" id:{}", gitgraph_attr_value(id)?));
    }
    if let Some(message) = message {
        line.push_str(&format!(" msg:{}", gitgraph_attr_value(message)?));
    }
    for tag in tags {
        line.push_str(&format!(" tag:{}", gitgraph_attr_value(tag)?));
    }
    if let Some(commit_type) = commit_type {
        if let Some(attr) = commit_type.attr() {
            line.push_str(&format!(" type:{attr}"));
        }
    }
    Ok(line)
}

pub(crate) fn apply_gitgraph(
    before: &Diagram,
    edit: &GitGraphEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::GitGraph {
        return Err(EditorError::unsupported(format!(
            "{} is not a GitGraph edit",
            describe_gitgraph(edit)
        )));
    }
    let scanned = gitgraph_scan(source);
    match edit {
        GitGraphEdit::SetDirection { direction } => {
            let token = super::direction_token(*direction);
            let source_edit =
                if let Some((_, value)) = crate::source::property_line(source, "direction") {
                    SourceEdit {
                        range: value,
                        replacement: token.to_string(),
                    }
                } else {
                    super::insert_after_header_edit(source, &format!("  direction {token}"))
                };
            let expected = token;
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    if view.direction.as_deref() != Some(expected) {
                        return Err(EditorError::invalid("the direction did not change"));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::AddBranch { name, order } => {
            let name = validate_git_name(name, "a GitGraph branch name")?;
            if order.is_some() {
                return Err(EditorError::unsupported(
                    "GitGraph branch order is edited in the source box; the renderer treats the order text as part of the branch name",
                ));
            }
            if scanned.branches.iter().any(|branch| branch == &name) {
                return Err(EditorError::invalid(format!(
                    "GitGraph branch '{name}' already exists"
                )));
            }
            let source_edit = append_line(source, &format!("branch {name}"), "gitGraph");
            let expected_name = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    if !view.branches.iter().any(|branch| branch == &expected_name) {
                        return Err(EditorError::invalid("the new branch did not appear"));
                    }
                    if view.active_branch != expected_name {
                        return Err(EditorError::invalid("the new branch was not checked out"));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::Checkout { name } => {
            let name = validate_git_name(name, "a GitGraph branch name")?;
            if !scanned.branches.iter().any(|branch| branch == &name) {
                return Err(EditorError::not_found(format!(
                    "GitGraph branch '{name}' was not found"
                )));
            }
            let source_edit = append_line(source, &format!("checkout {name}"), "gitGraph");
            let expected = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    if view.active_branch != expected {
                        return Err(EditorError::invalid("the active branch did not change"));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::AddCommit {
            branch,
            id,
            message,
            tags,
            commit_type,
        } => {
            if let Some(branch) = branch {
                let branch = validate_git_name(branch, "a GitGraph branch name")?;
                if !scanned
                    .branches
                    .iter()
                    .any(|candidate| candidate == &branch)
                {
                    return Err(EditorError::not_found(format!(
                        "GitGraph branch '{branch}' was not found"
                    )));
                }
            }
            let id = id
                .as_deref()
                .map(|id| validate_git_value(id, "a GitGraph commit id"))
                .transpose()?;
            let message = message
                .as_deref()
                .map(|message| validate_git_value(message, "a GitGraph commit message"))
                .transpose()?;
            let tags = tags
                .iter()
                .map(|tag| validate_git_value(tag, "a GitGraph tag"))
                .collect::<Result<Vec<_>, _>>()?;
            let line = gitgraph_line(
                "commit",
                None,
                id.as_deref(),
                message.as_deref(),
                &tags,
                *commit_type,
            )?;
            let original_active = scanned.active_branch.clone();
            let target_branch = branch.clone().filter(|branch| branch != &original_active);
            let lines = match &target_branch {
                Some(target) => vec![
                    format!("checkout {target}"),
                    line,
                    format!("checkout {original_active}"),
                ],
                None => vec![line],
            };
            let newline = scan::line_ending(source);
            let indent = first_indent(source);
            let mut block = lines
                .iter()
                .map(|line| format!("{indent}{line}"))
                .collect::<Vec<_>>()
                .join(newline);
            let source_edit = if source.ends_with('\n') {
                block.push_str(newline);
                SourceEdit {
                    range: source.len()..source.len(),
                    replacement: block,
                }
            } else {
                SourceEdit {
                    range: source.len()..source.len(),
                    replacement: format!("{newline}{block}"),
                }
            };
            let expected_branch = target_branch.unwrap_or_else(|| original_active.clone());
            let expected_id = id.clone();
            let expected_message = message.clone();
            let expected_tags = tags.clone();
            let expected_type = commit_type
                .map(|kind| kind.name().to_string())
                .unwrap_or_else(|| "Normal".to_string());
            let expected_active_after = original_active.clone();
            let new_index = scanned.commits.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    let commit = view
                        .commits
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new commit did not appear"))?;
                    if commit.branch != expected_branch
                        || commit.id != expected_id
                        || commit.message != expected_message
                        || commit.tags != expected_tags
                        || commit.commit_type != expected_type
                    {
                        return Err(EditorError::invalid(
                            "the gitGraph commit did not round-trip",
                        ));
                    }
                    if view.active_branch != expected_active_after {
                        return Err(EditorError::invalid(
                            "the active GitGraph branch was not restored",
                        ));
                    }
                    if after.graph().gitgraph.commits.len() != new_index + 1 {
                        return Err(EditorError::invalid(
                            "the renderer did not record the commit",
                        ));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::AddMerge {
            from_branch,
            id,
            tags,
            commit_type,
        } => {
            let from_branch = validate_git_name(from_branch, "a GitGraph branch name")?;
            if !scanned.branches.iter().any(|branch| branch == &from_branch) {
                return Err(EditorError::not_found(format!(
                    "GitGraph branch '{from_branch}' was not found"
                )));
            }
            let id = id
                .as_deref()
                .map(|id| validate_git_value(id, "a GitGraph commit id"))
                .transpose()?;
            let tags = tags
                .iter()
                .map(|tag| validate_git_value(tag, "a GitGraph tag"))
                .collect::<Result<Vec<_>, _>>()?;
            let line = gitgraph_line(
                "merge",
                Some(&from_branch),
                id.as_deref(),
                None,
                &tags,
                *commit_type,
            )?;
            let source_edit = append_line(source, &line, "gitGraph");
            let expected_id = id.clone();
            let expected_tags = tags.clone();
            let expected_branch = scanned.active_branch.clone();
            let new_index = scanned.commits.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    let commit = view
                        .commits
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the merge commit did not appear"))?;
                    if commit.commit_type != "Merge"
                        || commit.branch != expected_branch
                        || commit.id != expected_id
                        || commit.tags != expected_tags
                    {
                        return Err(EditorError::invalid(
                            "the gitGraph merge did not round-trip",
                        ));
                    }
                    if after.graph().gitgraph.commits.len() != new_index + 1 {
                        return Err(EditorError::invalid(
                            "the renderer did not record the merge",
                        ));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::EditCommit {
            commit_index,
            message,
            id,
            tags,
            commit_type,
        } => {
            let commit = scanned.commits.get(*commit_index).ok_or_else(|| {
                EditorError::not_found(format!("commit {commit_index} was not found"))
            })?;
            if commit.is_merge {
                return Err(EditorError::unsupported(
                    "merge commit attributes are edited in the source box",
                ));
            }
            let new_id = match id {
                Some(value) => match value {
                    Some(id) => Some(validate_git_value(id, "a GitGraph commit id")?),
                    None => None,
                },
                None => commit.id.clone(),
            };
            let new_message = match message {
                Some(value) => match value {
                    Some(message) => {
                        Some(validate_git_value(message, "a GitGraph commit message")?)
                    }
                    None => None,
                },
                None => commit.message.clone(),
            };
            let new_tags = match tags {
                Some(tags) => tags
                    .iter()
                    .map(|tag| validate_git_value(tag, "a GitGraph tag"))
                    .collect::<Result<Vec<_>, _>>()?,
                None => commit.tags.clone(),
            };
            let new_type =
                commit_type.unwrap_or_else(|| commit.raw_type.unwrap_or(GitCommitType::Normal));
            let line = gitgraph_line(
                "commit",
                None,
                new_id.as_deref(),
                new_message.as_deref(),
                &new_tags,
                Some(new_type),
            )?;
            let existing = source.get(commit.content_range.clone()).unwrap_or("");
            if line.trim() == existing.trim() {
                return Err(EditorError::invalid("the GitGraph commit did not change"));
            }
            let source_edit = SourceEdit {
                range: commit.content_range.clone(),
                replacement: line,
            };
            let expected_id = new_id.clone();
            let expected_message = new_message.clone();
            let expected_tags = new_tags.clone();
            let expected_type = new_type.name().to_string();
            let expected_branch = commit.branch.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    let commit = view
                        .commits
                        .get(*commit_index)
                        .ok_or_else(|| EditorError::invalid("the commit disappeared"))?;
                    if commit.id != expected_id
                        || commit.message != expected_message
                        || commit.tags != expected_tags
                        || commit.commit_type != expected_type
                        || commit.branch != expected_branch
                    {
                        return Err(EditorError::invalid(
                            "the gitGraph commit did not change as expected",
                        ));
                    }
                    Ok(())
                },
            )
        }
        GitGraphEdit::DeleteCommit { commit_index } => {
            let commit = scanned.commits.get(*commit_index).ok_or_else(|| {
                EditorError::not_found(format!("commit {commit_index} was not found"))
            })?;
            if commit.is_merge {
                return Err(EditorError::invalid(
                    "a merge commit cannot be deleted individually; edit the source",
                ));
            }
            let before_commits = scanned.commits.len();
            let before_graph_commits = before.graph().gitgraph.commits.len();
            let expected: Vec<(
                String,
                Option<String>,
                Option<String>,
                Vec<String>,
                String,
                String,
            )> = scanned
                .commits
                .iter()
                .enumerate()
                .filter(|(index, _)| index != commit_index)
                .map(|(_, c)| {
                    (
                        c.branch.clone(),
                        c.id.clone(),
                        c.message.clone(),
                        c.tags.clone(),
                        c.commit_type.clone(),
                        c.merge_from.clone().unwrap_or_default(),
                    )
                })
                .collect();
            let source_edit = SourceEdit {
                range: commit.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_gitgraph(edit),
                move |after, _| {
                    let DiagramDetails::GitGraph(view) = after.details() else {
                        return Err(EditorError::internal("gitgraph view missing after edit"));
                    };
                    if view.commits.len() != before_commits - 1
                        || after.graph().gitgraph.commits.len() != before_graph_commits - 1
                    {
                        return Err(EditorError::invalid(
                            "deleting the commit changed the wrong count",
                        ));
                    }
                    let actual: Vec<(String, Option<String>, Option<String>, Vec<String>, String)> =
                        view.commits
                            .iter()
                            .map(|c| {
                                (
                                    c.branch.clone(),
                                    c.id.clone(),
                                    c.message.clone(),
                                    c.tags.clone(),
                                    c.commit_type.clone(),
                                )
                            })
                            .collect();
                    let expected_compare: Vec<(
                        String,
                        Option<String>,
                        Option<String>,
                        Vec<String>,
                        String,
                    )> = expected
                        .iter()
                        .map(|(branch, id, message, tags, ty, _)| {
                            (
                                branch.clone(),
                                id.clone(),
                                message.clone(),
                                tags.clone(),
                                ty.clone(),
                            )
                        })
                        .collect();
                    if actual != expected_compare {
                        return Err(EditorError::invalid(
                            "deleting the commit changed the remaining commits",
                        ));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn apply_generic_gitgraph(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { id, label, .. } => {
            let message = if label.is_empty() || label == id {
                None
            } else {
                Some(label.clone())
            };
            apply_gitgraph(
                before,
                &GitGraphEdit::AddCommit {
                    branch: None,
                    id: if id.is_empty() {
                        None
                    } else {
                        Some(id.clone())
                    },
                    message,
                    tags: Vec::new(),
                    commit_type: None,
                },
                source,
            )
        }
        Edit::RenameNode { id, label } => {
            let DiagramDetails::GitGraph(view) = before.details() else {
                return Err(EditorError::internal("gitgraph view missing"));
            };
            let commit = view
                .commits
                .iter()
                .find(|commit| commit.key == *id || commit.id.as_deref() == Some(id.as_str()))
                .ok_or_else(|| EditorError::not_found(format!("commit '{id}' was not found")))?;
            apply_gitgraph(
                before,
                &GitGraphEdit::EditCommit {
                    commit_index: commit.index,
                    message: Some(Some(label.clone())),
                    id: None,
                    tags: None,
                    commit_type: None,
                },
                source,
            )
        }
        Edit::DeleteNode { id } => {
            let DiagramDetails::GitGraph(view) = before.details() else {
                return Err(EditorError::internal("gitgraph view missing"));
            };
            let commit = view
                .commits
                .iter()
                .find(|commit| commit.key == *id || commit.id.as_deref() == Some(id.as_str()))
                .ok_or_else(|| EditorError::not_found(format!("commit '{id}' was not found")))?;
            apply_gitgraph(
                before,
                &GitGraphEdit::DeleteCommit {
                    commit_index: commit.index,
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for GitGraphs",
        )),
    }
}

pub(crate) fn selection_form_gitgraph(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::GitGraph(view) = diagram.details() else {
        return None;
    };
    let commit = view
        .commits
        .iter()
        .find(|commit| commit.key == key || commit.id.as_deref() == Some(key))?;
    Some(FormSpec {
        target: commit.key.clone(),
        title: format!("Commit {}", commit.key.trim_start_matches("commit:")),
        fields: vec![
            FieldSpec {
                key: "id".to_string(),
                label: "Id".to_string(),
                value: commit.id.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "message".to_string(),
                label: "Message".to_string(),
                value: commit.message.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "tags".to_string(),
                label: "Tags".to_string(),
                value: commit.tags.join(", "),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "type".to_string(),
                label: "Type".to_string(),
                value: commit.commit_type.clone(),
                kind: FieldKind::Choice(
                    ["Normal", "Reverse", "Highlight"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                ),
                required: true,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_gitgraph(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::GitGraph(view) = diagram.details() else {
        return Err(EditorError::internal("gitgraph view missing"));
    };
    let commit = view
        .commits
        .iter()
        .find(|commit| commit.key == key || commit.id.as_deref() == Some(key))
        .ok_or_else(|| {
            EditorError::not_found(format!("GitGraph selection '{key}' was not found"))
        })?;
    let message = optional_form_value(values, "message").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let message = message.filter(|value| value != &commit.message);
    let id = optional_form_value(values, "id").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let id = id.filter(|value| value != &commit.id);
    let tags = optional_form_value(values, "tags").map(|raw| {
        raw.split(',')
            .map(|tag| tag.trim().to_string())
            .filter(|tag| !tag.is_empty())
            .collect::<Vec<_>>()
    });
    let tags = tags.filter(|tags| tags != &commit.tags);
    let commit_type = optional_form_value(values, "type").and_then(|value| match value.trim() {
        "Normal" | "normal" => Some(GitCommitType::Normal),
        "Reverse" | "reverse" => Some(GitCommitType::Reverse),
        "Highlight" | "highlight" => Some(GitCommitType::Highlight),
        _ => None,
    });
    let commit_type = commit_type.filter(|kind| kind.name() != commit.commit_type);
    if message.is_none() && id.is_none() && tags.is_none() && commit_type.is_none() {
        return Err(EditorError::invalid("the GitGraph commit did not change"));
    }
    Ok(Edit::Kind(KindEdit::GitGraph(GitGraphEdit::EditCommit {
        commit_index: commit.index,
        message,
        id,
        tags,
        commit_type,
    })))
}

// ---- Treemap ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum TreemapEdit {
    AddSection {
        parent: Option<String>,
        label: String,
    },
    AddLeaf {
        parent: Option<String>,
        label: String,
        value: f32,
    },
    DeleteNode {
        key: String,
        cascade: bool,
    },
    RenameNode {
        key: String,
        label: String,
    },
    SetLeafValue {
        key: String,
        value: f32,
    },
}

pub fn describe_treemap(edit: &TreemapEdit) -> String {
    match edit {
        TreemapEdit::AddSection { label, .. } => format!("add treemap section {label}"),
        TreemapEdit::AddLeaf { label, value, .. } => {
            format!("add treemap leaf {label} ({value})")
        }
        TreemapEdit::DeleteNode { key, .. } => format!("delete treemap node {key}"),
        TreemapEdit::RenameNode { key, label } => {
            format!("rename treemap node {key} to {label}")
        }
        TreemapEdit::SetLeafValue { key, value } => {
            format!("set treemap value of {key} to {value}")
        }
    }
}

#[derive(Debug, Clone)]
struct TreemapRowScan {
    key: String,
    line_index: usize,
    line_range: Range<usize>,
    full_end: usize,
    content_range: Range<usize>,
    indent: String,
    indent_width: usize,
    level: usize,
    parent: Option<usize>,
    label: String,
    value: Option<String>,
    suffix: String,
    span: Option<SourceSpan>,
}

#[derive(Debug, Clone)]
struct TreemapScan {
    title_line_index: Option<usize>,
    rows: Vec<TreemapRowScan>,
}

fn treemap_split_suffix(content: &str) -> (&str, &str) {
    let mut quote: Option<char> = None;
    let chars: Vec<(usize, char)> = content.char_indices().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let (byte, ch) = chars[index];
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            index += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            index += 1;
            continue;
        }
        if ch == ':' {
            if index + 2 < chars.len() && chars[index + 1].1 == ':' && chars[index + 2].1 == ':' {
                let main = content[..byte].trim_end();
                let suffix = &content[main.len()..];
                return (main, suffix);
            }
        }
        index += 1;
    }
    (content.trim_end(), "")
}

fn treemap_parse_item(content: &str) -> (String, Option<String>) {
    let (main, _) = treemap_split_suffix(content);
    if let Some((left, right)) = main.split_once(':') {
        let label = scan::unquote(left.trim());
        let value = right.trim();
        let label = if label.is_empty() {
            left.trim().to_string()
        } else {
            label.to_string()
        };
        (
            label,
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            },
        )
    } else {
        (scan::unquote(main.trim()).to_string(), None)
    }
}

fn treemap_scan(source: &str) -> TreemapScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut rows: Vec<TreemapRowScan> = Vec::new();
    let mut title_line_index = None;
    let mut base_indent: Option<usize> = None;
    let mut stack: Vec<usize> = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, content_start)) =
            trimmed_content(line, CommentStyle::PercentPercent)
        else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("treemap") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if lower == "title" || lower.starts_with("title ") || lower.starts_with("title:") {
            if title_line_index.is_none() {
                title_line_index = Some(line.index);
            }
            continue;
        }
        if lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("cssclass ")
        {
            continue;
        }
        let indent_width = scan::indent_width(line.text);
        let base = *base_indent.get_or_insert(indent_width);
        let rel = indent_width.saturating_sub(base);
        let mut level = rel / 2;
        if level > stack.len() {
            level = stack.len();
        }
        if level > 0 && stack.len() > level {
            stack.truncate(level);
        }
        let parent = if level > 0 {
            stack.last().copied()
        } else {
            None
        };
        if level == 0 {
            stack.clear();
        }
        let (content_main, suffix) = treemap_split_suffix(&trimmed);
        let (label, value) = treemap_parse_item(content_main);
        let _ = content_start;
        let index = rows.len();
        rows.push(TreemapRowScan {
            key: format!("row:{}", line.index),
            line_index: line.index,
            line_range: line.start..line.full_end,
            full_end: line.full_end,
            content_range,
            indent: line.indent().to_string(),
            indent_width,
            level,
            parent,
            label,
            value,
            suffix: suffix.to_string(),
            span: Some(SourceSpan::new(line.start, line.full_end, line.index)),
        });
        stack.push(index);
    }
    // Compute subtree ends lazily when needed.
    TreemapScan {
        title_line_index,
        rows,
    }
}

fn treemap_subtree_end(scan: &TreemapScan, index: usize) -> usize {
    let row = &scan.rows[index];
    let mut end = row.full_end;
    for other in scan.rows.iter().skip(index + 1) {
        if other.indent_width > row.indent_width {
            end = other.full_end;
        } else {
            break;
        }
    }
    end
}

fn treemap_has_children(scan: &TreemapScan, index: usize) -> bool {
    scan.rows
        .iter()
        .enumerate()
        .any(|(i, row)| i != index && row.parent == Some(index))
}

pub(crate) fn treemap_has_title(source: &str) -> bool {
    treemap_scan(source).title_line_index.is_some()
}

pub(crate) fn build_treemap(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> TreemapView {
    let scanned = treemap_scan(source);
    let rows = scanned
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| TreemapRowItem {
            key: row.key.clone(),
            index,
            label: row.label.clone(),
            value: row.value.clone(),
            level: row.level,
            parent: row.parent.map(|parent| scanned.rows[parent].key.clone()),
            line_index: row.line_index,
            span: row.span,
            geometry: layout
                .nodes
                .get(&format!(
                    "treemap_{}",
                    index + scanned.title_line_index.map_or(0, |_| 1)
                ))
                .or_else(|| layout.nodes.get(&format!("treemap_{index}")))
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        })
        .collect();
    let _ = graph;
    TreemapView {
        rows,
        title_line_index: scanned.title_line_index,
    }
}

fn validate_treemap_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a treemap label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid("a treemap label must not be empty"));
    }
    if trimmed.contains(':') {
        return Err(EditorError::invalid(
            "a treemap label cannot contain ':' because the renderer splits rows on it",
        ));
    }
    if trimmed.contains('"') || trimmed.contains('\'') {
        return Err(EditorError::invalid(
            "a treemap label cannot contain quotes",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_treemap_value(value: f32) -> Result<String, EditorError> {
    if !value.is_finite() || value < 0.0 {
        return Err(EditorError::invalid(
            "a treemap value must be a finite non-negative number",
        ));
    }
    Ok(scan::format_number(value))
}

fn treemap_resolve(scanned: &TreemapScan, key: &str) -> Result<usize, EditorError> {
    if let Some(index) = scanned.rows.iter().position(|row| row.key == key) {
        return Ok(index);
    }
    if let Some(rest) = key.strip_prefix("treemap_") {
        if let Ok(index) = rest.parse::<usize>() {
            if index < scanned.rows.len() {
                return Ok(index);
            }
        }
    }
    let matches: Vec<usize> = scanned
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.label == key)
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [single] => Ok(*single),
        [] => Err(EditorError::not_found(format!(
            "treemap node '{key}' was not found"
        ))),
        _ => Err(EditorError::invalid(format!(
            "treemap node label '{key}' is ambiguous; use a row key from the list"
        ))),
    }
}

fn treemap_indent_unit(scanned: &TreemapScan, source: &str) -> String {
    for row in &scanned.rows {
        if let Some(parent) = row.parent {
            let parent_indent = &scanned.rows[parent].indent;
            if let Some(rest) = row.indent.strip_prefix(parent_indent) {
                if !rest.is_empty() {
                    return rest.to_string();
                }
            }
        }
    }
    if scan::lines_with_spans(source)
        .iter()
        .any(|line| line.indent().contains('\t'))
    {
        "\t".to_string()
    } else {
        "  ".to_string()
    }
}

fn treemap_row_text(label: &str, value: Option<&str>, suffix: &str) -> String {
    match value {
        Some(value) => format!("{label}: {value}{suffix}"),
        None => format!("{label}{suffix}"),
    }
}

pub(crate) fn apply_treemap(
    before: &Diagram,
    edit: &TreemapEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Treemap {
        return Err(EditorError::unsupported(format!(
            "{} is not a treemap edit",
            describe_treemap(edit)
        )));
    }
    let scanned = treemap_scan(source);
    match edit {
        TreemapEdit::AddSection { parent, label } => {
            let label = validate_treemap_label(label)?;
            let (indent, insert_pos) = match parent {
                Some(parent_key) => {
                    let index = treemap_resolve(&scanned, parent_key)?;
                    let parent_row = &scanned.rows[index];
                    let indent = format!(
                        "{}{}",
                        parent_row.indent,
                        treemap_indent_unit(&scanned, source)
                    );
                    (indent, treemap_subtree_end(&scanned, index))
                }
                None => {
                    let indent = scanned
                        .rows
                        .iter()
                        .find(|row| row.level == 0)
                        .map(|row| row.indent.clone())
                        .unwrap_or_else(|| format!("  "));
                    (indent, source.len())
                }
            };
            let line = format!("{indent}{label}");
            let source_edit = scan::insert_lines_edit(source, insert_pos, &[line]);
            let expected = label.clone();
            let expected_parent = parent
                .as_deref()
                .and_then(|key| treemap_resolve(&scanned, key).ok())
                .map(|index| scanned.rows[index].key.clone());
            finish_edit(
                source,
                vec![source_edit],
                describe_treemap(edit),
                move |after, _| {
                    let DiagramDetails::Treemap(view) = after.details() else {
                        return Err(EditorError::internal("treemap view missing after edit"));
                    };
                    let row = view
                        .rows
                        .iter()
                        .find(|row| row.label == expected && row.value.is_none())
                        .ok_or_else(|| EditorError::invalid("the new section did not appear"))?;
                    if row.parent != expected_parent {
                        return Err(EditorError::invalid(
                            "the new treemap section is not under its parent",
                        ));
                    }
                    Ok(())
                },
            )
        }
        TreemapEdit::AddLeaf {
            parent,
            label,
            value,
        } => {
            let label = validate_treemap_label(label)?;
            let value = validate_treemap_value(*value)?;
            let (indent, insert_pos) = match parent {
                Some(parent_key) => {
                    let index = treemap_resolve(&scanned, parent_key)?;
                    let parent_row = &scanned.rows[index];
                    let indent = format!(
                        "{}{}",
                        parent_row.indent,
                        treemap_indent_unit(&scanned, source)
                    );
                    (indent, treemap_subtree_end(&scanned, index))
                }
                None => {
                    let indent = scanned
                        .rows
                        .iter()
                        .find(|row| row.level == 0)
                        .map(|row| row.indent.clone())
                        .unwrap_or_else(|| "  ".to_string());
                    (indent, source.len())
                }
            };
            let line = format!("{indent}{label}: {value}");
            let source_edit = scan::insert_lines_edit(source, insert_pos, &[line]);
            let expected_parent = parent
                .as_deref()
                .and_then(|key| treemap_resolve(&scanned, key).ok())
                .map(|index| scanned.rows[index].key.clone());
            let expected_label = label.clone();
            let expected_value = value.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_treemap(edit),
                move |after, _| {
                    let DiagramDetails::Treemap(view) = after.details() else {
                        return Err(EditorError::internal("treemap view missing after edit"));
                    };
                    let row = view
                        .rows
                        .iter()
                        .find(|row| {
                            row.label == expected_label
                                && row.value.as_deref() == Some(expected_value.as_str())
                        })
                        .ok_or_else(|| EditorError::invalid("the new leaf did not appear"))?;
                    if row.parent != expected_parent {
                        return Err(EditorError::invalid(
                            "the new treemap leaf is not under its parent",
                        ));
                    }
                    Ok(())
                },
            )
        }
        TreemapEdit::DeleteNode { key, cascade } => {
            let index = treemap_resolve(&scanned, key)?;
            let row = &scanned.rows[index];
            if treemap_has_children(&scanned, index) && !*cascade {
                return Err(EditorError::invalid(format!(
                    "treemap node '{}' has children; confirm cascade deletion first",
                    row.label
                )));
            }
            if row.level == 0 && scanned.rows.iter().filter(|r| r.level == 0).count() == 1 {
                return Err(EditorError::invalid(
                    "the root treemap row cannot be deleted with a node deletion",
                ));
            }
            let removed = scanned
                .rows
                .iter()
                .enumerate()
                .filter(|(i, other)| {
                    *i == index
                        || (other.line_index > row.line_index
                            && other.full_end <= treemap_subtree_end(&scanned, index))
                })
                .count();
            let before_count = scanned.rows.len();
            let end = treemap_subtree_end(&scanned, index);
            let start = line_at(source, row.line_index)
                .map(|line| line.start)
                .unwrap_or(row.line_range.start);
            let source_edit = SourceEdit {
                range: start..end.max(start),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_treemap(edit),
                move |after, _| {
                    let DiagramDetails::Treemap(view) = after.details() else {
                        return Err(EditorError::internal("treemap view missing after edit"));
                    };
                    if view.rows.len() != before_count - removed {
                        return Err(EditorError::invalid(
                            "deleting the treemap node removed the wrong rows",
                        ));
                    }
                    Ok(())
                },
            )
        }
        TreemapEdit::RenameNode { key, label } => {
            let label = validate_treemap_label(label)?;
            let index = treemap_resolve(&scanned, key)?;
            let row = &scanned.rows[index];
            let line = treemap_row_text(&label, row.value.as_deref(), &row.suffix);
            let source_edit = SourceEdit {
                range: row.content_range.clone(),
                replacement: line,
            };
            let expected_key = row.key.clone();
            let expected_label = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_treemap(edit),
                move |after, _| {
                    let DiagramDetails::Treemap(view) = after.details() else {
                        return Err(EditorError::internal("treemap view missing after edit"));
                    };
                    let row = view
                        .rows
                        .iter()
                        .find(|row| row.key == expected_key)
                        .ok_or_else(|| EditorError::invalid("the treemap row disappeared"))?;
                    if row.label != expected_label {
                        return Err(EditorError::invalid("the treemap label did not change"));
                    }
                    Ok(())
                },
            )
        }
        TreemapEdit::SetLeafValue { key, value } => {
            let value = validate_treemap_value(*value)?;
            let index = treemap_resolve(&scanned, key)?;
            let row = &scanned.rows[index];
            let line = treemap_row_text(&row.label, Some(&value), &row.suffix);
            let source_edit = SourceEdit {
                range: row.content_range.clone(),
                replacement: line,
            };
            let expected_key = row.key.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_treemap(edit),
                move |after, _| {
                    let DiagramDetails::Treemap(view) = after.details() else {
                        return Err(EditorError::internal("treemap view missing after edit"));
                    };
                    let row = view
                        .rows
                        .iter()
                        .find(|row| row.key == expected_key)
                        .ok_or_else(|| EditorError::invalid("the treemap row disappeared"))?;
                    if row.value.as_deref() != Some(value.as_str()) {
                        return Err(EditorError::invalid("the treemap value did not change"));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn apply_generic_treemap(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { label, .. } => apply_treemap(
            before,
            &TreemapEdit::AddLeaf {
                parent: None,
                label: label.clone(),
                value: 1.0,
            },
            source,
        ),
        Edit::DeleteNode { id } => apply_treemap(
            before,
            &TreemapEdit::DeleteNode {
                key: id.clone(),
                cascade: true,
            },
            source,
        ),
        Edit::RenameNode { id, label } => apply_treemap(
            before,
            &TreemapEdit::RenameNode {
                key: id.clone(),
                label: label.clone(),
            },
            source,
        ),
        _ => Err(EditorError::unsupported(
            "this edit is not available for treemaps",
        )),
    }
}

pub(crate) fn selection_form_treemap(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Treemap(view) = diagram.details() else {
        return None;
    };
    let row = view.rows.iter().find(|row| row.key == key)?;
    Some(FormSpec {
        target: row.key.clone(),
        title: format!("Treemap row {}", row.label),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: row.label.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "value".to_string(),
                label: "Value".to_string(),
                value: row.value.clone().unwrap_or_default(),
                kind: FieldKind::Number,
                required: false,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_treemap(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Treemap(view) = diagram.details() else {
        return Err(EditorError::internal("treemap view missing"));
    };
    let row = view.rows.iter().find(|row| row.key == key).ok_or_else(|| {
        EditorError::not_found(format!("treemap selection '{key}' was not found"))
    })?;
    if let Some(label) = optional_form_value(values, "label") {
        if label != row.label {
            return Ok(Edit::Kind(KindEdit::Treemap(TreemapEdit::RenameNode {
                key: row.key.clone(),
                label,
            })));
        }
    }
    if let Some(value_text) = optional_form_value(values, "value") {
        if !value_text.trim().is_empty() {
            let value = scan::parse_finite(&value_text, "a treemap value")?;
            if row.value.as_deref() != Some(scan::format_number(value).as_str()) {
                return Ok(Edit::Kind(KindEdit::Treemap(TreemapEdit::SetLeafValue {
                    key: row.key.clone(),
                    value,
                })));
            }
        }
    }
    Err(EditorError::invalid("the treemap row did not change"))
}

// ---- ZenUML ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZenUmlEdit {
    AddMessage {
        from: String,
        to: String,
        label: Option<String>,
        style: MessageStyle,
    },
    DeleteMessage {
        index: usize,
    },
    SetMessageLabel {
        index: usize,
        label: Option<String>,
    },
    SetMessageStyle {
        index: usize,
        style: MessageStyle,
    },
    MoveMessage {
        index: usize,
        before: Option<usize>,
        after: Option<usize>,
    },
}

pub fn describe_zenuml(edit: &ZenUmlEdit) -> String {
    match edit {
        ZenUmlEdit::AddMessage { from, to, .. } => format!("add ZenUML message {from} -> {to}"),
        ZenUmlEdit::DeleteMessage { index } => format!("delete ZenUML message {index}"),
        ZenUmlEdit::SetMessageLabel { index, .. } => {
            format!("set label of ZenUML message {index}")
        }
        ZenUmlEdit::SetMessageStyle { index, style } => {
            format!("set ZenUML message {index} style {:?}", style)
        }
        ZenUmlEdit::MoveMessage { index, .. } => format!("move ZenUML message {index}"),
    }
}

#[derive(Debug, Clone)]
struct ZenMessageScan {
    index: usize,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    from: String,
    to: String,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    style: MessageStyle,
    arrow: String,
    arrow_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct ZenScan {
    messages: Vec<ZenMessageScan>,
    advanced: Vec<String>,
}

const ZEN_ARROWS: [&str; 6] = ["-->>", "->>", "-->", "->", "==>", "=>"];

fn zen_style_from_arrow(arrow: &str) -> MessageStyle {
    let dotted = arrow.contains("--");
    if dotted {
        if arrow.ends_with(">>") {
            MessageStyle::DottedArrow
        } else {
            MessageStyle::DottedLine
        }
    } else if arrow.ends_with(">>") {
        MessageStyle::SolidArrow
    } else {
        MessageStyle::SolidLine
    }
}

fn zen_is_control(word: &str) -> bool {
    matches!(
        word,
        "if" | "else"
            | "while"
            | "for"
            | "foreach"
            | "par"
            | "opt"
            | "try"
            | "catch"
            | "finally"
            | "new"
            | "return"
            | "participant"
            | "actor"
            | "boundary"
            | "control"
            | "entity"
            | "database"
    )
}

fn zen_parse_message(
    line: &Line<'_>,
    trimmed: &str,
    content_range: Range<usize>,
) -> Option<ZenMessageScan> {
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("title") || trimmed.contains("//") {
        return None;
    }
    let first_word = lower
        .split(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | '{' | '}'))
        .next()
        .unwrap_or("");
    if zen_is_control(first_word)
        || trimmed.starts_with('@')
        || trimmed.contains('{')
        || trimmed.contains('}')
    {
        return None;
    }
    let (arrow, pos) = ZEN_ARROWS.iter().find_map(|arrow| {
        trimmed
            .find(arrow)
            .map(|pos| (*arrow, pos))
            .filter(|(_, pos)| {
                let left = trimmed[..*pos].trim();
                let right = trimmed[*pos + arrow.len()..].trim();
                !left.is_empty() && !right.is_empty()
            })
    })?;
    let left = trimmed[..pos].trim();
    let right_full = &trimmed[pos + arrow.len()..];
    let right_trimmed = right_full.trim_start();
    let right_lead = right_full.len() - right_trimmed.len();
    let content_start = content_range.start;
    let (to, label, label_range) = if let Some(colon) = right_trimmed.find(':') {
        let to = right_trimmed[..colon].trim();
        let label_part = right_trimmed[colon + 1..].trim();
        let label_lead =
            right_trimmed[colon + 1..].len() - right_trimmed[colon + 1..].trim_start().len();
        let label_start = content_start + pos + arrow.len() + right_lead + colon + 1 + label_lead;
        let label_range = if label_part.is_empty() {
            None
        } else {
            Some(label_start..label_start + label_part.len())
        };
        (
            to.to_string(),
            if label_part.is_empty() {
                None
            } else {
                Some(label_part.to_string())
            },
            label_range,
        )
    } else {
        (right_trimmed.to_string(), None, None)
    };
    if to.is_empty() || left.is_empty() {
        return None;
    }
    let arrow_start = content_start + pos;
    Some(ZenMessageScan {
        index: 0,
        line_index: line.index,
        line_range: line.start..line.full_end,
        content_range,
        from: left.to_string(),
        to,
        label,
        label_range,
        style: zen_style_from_arrow(arrow),
        arrow: arrow.to_string(),
        arrow_range: arrow_start..arrow_start + arrow.len(),
    })
}

fn zen_scan(source: &str) -> ZenScan {
    let lines = scan::lines_with_spans(source);
    let mut messages = Vec::new();
    let mut advanced = Vec::new();
    let mut skip_header = true;
    let mut in_frontmatter = false;
    for line in &lines {
        let raw_trimmed = line.text.trim();
        if raw_trimmed == "---" {
            in_frontmatter = !in_frontmatter;
            continue;
        }
        if in_frontmatter || raw_trimmed.is_empty() {
            continue;
        }
        let lower_raw = raw_trimmed.to_ascii_lowercase();
        if skip_header && lower_raw.starts_with("zenuml") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if raw_trimmed.starts_with("%%{") {
            continue;
        }
        if raw_trimmed.starts_with("//") {
            if !advanced.iter().any(|item| item == "comments") {
                advanced.push("comments".to_string());
            }
            continue;
        }
        let (text, base) = effective(line, CommentStyle::SlashSlash);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if lower_raw.starts_with("title") {
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        let content_start = base + lead;
        let content_range = content_start..content_start + trimmed.len();
        if raw_trimmed.contains("//") {
            if !advanced.iter().any(|item| item == "comments") {
                advanced.push("comments".to_string());
            }
            if let Some(message) = zen_parse_message(line, trimmed, content_range.clone()) {
                let mut message = message;
                message.index = messages.len();
                messages.push(message);
            }
            continue;
        }
        if let Some(message) = zen_parse_message(line, trimmed, content_range.clone()) {
            let mut message = message;
            message.index = messages.len();
            messages.push(message);
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let first_word = lower
            .split(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | '{' | '}'))
            .next()
            .unwrap_or("");
        let label = if trimmed.starts_with('@') {
            "annotations"
        } else if matches!(
            first_word,
            "participant" | "actor" | "boundary" | "control" | "entity" | "database"
        ) {
            "declarations"
        } else if trimmed.contains('{') || trimmed.contains('}') {
            "braces"
        } else if zen_is_control(first_word) {
            "control flow"
        } else {
            "other statements"
        };
        if !advanced.iter().any(|item| item == label) {
            advanced.push(label.to_string());
        }
    }
    ZenScan { messages, advanced }
}

pub(crate) fn zenuml_advanced_constructs(source: &str) -> Vec<String> {
    zen_scan(source).advanced
}

fn zen_blocking(advanced: &[String]) -> Vec<String> {
    advanced
        .iter()
        .filter(|item| item.as_str() != "comments")
        .cloned()
        .collect()
}

pub(crate) fn build_zenuml(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> ZenUmlView {
    let scanned = zen_scan(source);
    let messages = scanned
        .messages
        .iter()
        .map(|message| ZenUmlMessageItem {
            key: format!("message:{}", message.index),
            index: message.index,
            from: message.from.clone(),
            to: message.to.clone(),
            label: message.label.clone(),
            arrow: message.arrow.clone(),
            line_index: message.line_index,
            span: Some(SourceSpan::new(
                message.line_range.start,
                message.line_range.end,
                message.line_index,
            )),
        })
        .collect();
    let _ = (graph, layout);
    ZenUmlView {
        messages,
        advanced_constructs: scanned.advanced,
    }
}

fn validate_zen_endpoint(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains(':')
        || trimmed.contains('{')
        || trimmed.contains('}')
        || trimmed.contains("->")
    {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain colons, braces or arrows"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_zen_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a ZenUML message label")?;
    Ok(label.trim().to_string())
}

fn zen_arrow_token(style: MessageStyle) -> &'static str {
    style.token()
}

pub(crate) fn apply_zenuml(
    before: &Diagram,
    edit: &ZenUmlEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::ZenUML {
        return Err(EditorError::unsupported(format!(
            "{} is not a ZenUML edit",
            describe_zenuml(edit)
        )));
    }
    let scanned = zen_scan(source);
    match edit {
        ZenUmlEdit::AddMessage {
            from,
            to,
            label,
            style,
        } => {
            let blocking = zen_blocking(&scanned.advanced);
            if !blocking.is_empty() {
                return Err(EditorError::unsupported(format!(
                    "cannot add a ZenUML message while advanced constructs are present ({}); edit the source",
                    blocking.join(", ")
                )));
            }
            let from = validate_zen_endpoint(from, "a ZenUML sender")?;
            let to = validate_zen_endpoint(to, "a ZenUML receiver")?;
            if let Some(label) = label {
                validate_zen_label(label)?;
            }
            let arrow = zen_arrow_token(*style);
            let mut line = format!("{from}{arrow}{to}");
            if let Some(label) = label {
                line.push_str(&format!(": {label}"));
            }
            let source_edit = append_line(source, &line, "zenuml");
            let expected_from = from.clone();
            let expected_to = to.clone();
            let expected_label = label.clone();
            let expected_style = format!("{:?}", style);
            let new_index = scanned.messages.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_zenuml(edit),
                move |after, _| {
                    let DiagramDetails::ZenUml(view) = after.details() else {
                        return Err(EditorError::internal("ZenUML view missing after edit"));
                    };
                    let message = view.messages.get(new_index).ok_or_else(|| {
                        EditorError::invalid("the new ZenUML message did not appear")
                    })?;
                    if message.from != expected_from
                        || message.to != expected_to
                        || message.label != expected_label
                        || message.arrow != zen_arrow_token(*style)
                    {
                        return Err(EditorError::invalid(
                            "the ZenUML message did not round-trip",
                        ));
                    }
                    let _ = expected_style;
                    if after.graph().edges.len() != new_index + 1 {
                        return Err(EditorError::invalid(
                            "the renderer did not record the message",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ZenUmlEdit::DeleteMessage { index } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            let before_count = scanned.messages.len();
            let before_edges = before.graph().edges.len();
            let source_edit = SourceEdit {
                range: message.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_zenuml(edit),
                move |after, _| {
                    let DiagramDetails::ZenUml(view) = after.details() else {
                        return Err(EditorError::internal("ZenUML view missing after edit"));
                    };
                    if view.messages.len() != before_count - 1
                        || after.graph().edges.len() != before_edges - 1
                    {
                        return Err(EditorError::invalid(
                            "deleting the ZenUML message changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ZenUmlEdit::SetMessageLabel { index, label } => {
            let has_advanced = !scanned.advanced.is_empty();
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            if let Some(label) = label {
                validate_zen_label(label)?;
            }
            let source_edit = match (&message.label_range, label) {
                (Some(range), Some(label)) => SourceEdit {
                    range: range.clone(),
                    replacement: label.clone(),
                },
                (Some(range), None) => {
                    let before = source.get(..range.start).unwrap_or("");
                    let trimmed_end = before.trim_end();
                    let mut start = trimmed_end.len();
                    if trimmed_end.ends_with(':') {
                        start = trimmed_end.len() - 1;
                    }
                    while start > message.content_range.start
                        && source.as_bytes()[start - 1].is_ascii_whitespace()
                    {
                        start -= 1;
                    }
                    SourceEdit {
                        range: start..range.end,
                        replacement: String::new(),
                    }
                }
                (None, Some(label)) => {
                    let end = message.content_range.end;
                    SourceEdit {
                        range: end..end,
                        replacement: format!(": {label}"),
                    }
                }
                (None, None) => {
                    return Err(EditorError::invalid(
                        "the ZenUML message has no label to remove",
                    ));
                }
            };
            let expected = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_zenuml(edit),
                move |after, _| {
                    let DiagramDetails::ZenUml(view) = after.details() else {
                        return Err(EditorError::internal("ZenUML view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the ZenUML message disappeared"))?;
                    if message.label != expected {
                        return Err(EditorError::invalid(
                            "the ZenUML message label did not change",
                        ));
                    }
                    if !has_advanced
                        && after
                            .graph()
                            .edges
                            .get(*index)
                            .and_then(|e| e.label.clone())
                            != expected
                    {
                        return Err(EditorError::invalid("the renderer label did not change"));
                    }
                    Ok(())
                },
            )
        }
        ZenUmlEdit::SetMessageStyle { index, style } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            if message.style == *style {
                return Err(EditorError::invalid(
                    "the ZenUML message already has that style",
                ));
            }
            let source_edit = SourceEdit {
                range: message.arrow_range.clone(),
                replacement: zen_arrow_token(*style).to_string(),
            };
            let expected_arrow = zen_arrow_token(*style).to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe_zenuml(edit),
                move |after, _| {
                    let DiagramDetails::ZenUml(view) = after.details() else {
                        return Err(EditorError::internal("ZenUML view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the ZenUML message disappeared"))?;
                    if message.arrow != expected_arrow {
                        return Err(EditorError::invalid(
                            "the ZenUML message style did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ZenUmlEdit::MoveMessage {
            index,
            before: target_before,
            after: target_after,
        } => {
            if target_before.is_some() == target_after.is_some() {
                return Err(EditorError::invalid(
                    "give exactly one of before or after as the move target",
                ));
            }
            if !scanned.advanced.is_empty() {
                return Err(EditorError::unsupported(
                    "reordering ZenUML messages while advanced constructs or comments are present is edited in the source",
                ));
            }
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            let target = target_before
                .or(*target_after)
                .ok_or_else(|| EditorError::invalid("the move target message is missing"))?;
            if target == *index {
                return Err(EditorError::invalid(
                    "a message cannot be moved relative to itself",
                ));
            }
            let target_message = scanned.messages.get(target).ok_or_else(|| {
                EditorError::not_found(format!("target message {target} was not found"))
            })?;
            let source_line = line_at(source, message.line_index)
                .ok_or_else(|| EditorError::internal("message line missing"))?;
            let target_line = line_at(source, target_message.line_index)
                .ok_or_else(|| EditorError::internal("target message line missing"))?;
            let newline = scan::line_ending(source);
            let mut moved = source[source_line.start..source_line.full_end].to_string();
            if !moved.ends_with('\n') {
                moved.push_str(newline);
            }
            let mut edits = vec![SourceEdit {
                range: source_line.start..source_line.full_end,
                replacement: String::new(),
            }];
            if target_before.is_some() {
                edits.push(SourceEdit {
                    range: target_line.start..target_line.start,
                    replacement: moved,
                });
            } else {
                edits.push(SourceEdit {
                    range: target_line.full_end..target_line.full_end,
                    replacement: moved,
                });
            }
            let expected: Vec<(String, String, Option<String>, String)> = {
                let mut order: Vec<(String, String, Option<String>, String)> = scanned
                    .messages
                    .iter()
                    .map(|m| {
                        (
                            m.from.clone(),
                            m.to.clone(),
                            m.label.clone(),
                            m.arrow.clone(),
                        )
                    })
                    .collect();
                let moved_item = order.remove(*index);
                let target_rem = if target > *index { target - 1 } else { target };
                let insert_at = if target_before.is_some() {
                    target_rem
                } else {
                    target_rem + 1
                };
                order.insert(insert_at.min(order.len()), moved_item);
                order
            };
            finish_edit(source, edits, describe_zenuml(edit), move |after, _| {
                let DiagramDetails::ZenUml(view) = after.details() else {
                    return Err(EditorError::internal("ZenUML view missing after edit"));
                };
                let actual: Vec<(String, String, Option<String>, String)> = view
                    .messages
                    .iter()
                    .map(|m| {
                        (
                            m.from.clone(),
                            m.to.clone(),
                            m.label.clone(),
                            m.arrow.clone(),
                        )
                    })
                    .collect();
                if actual != expected {
                    return Err(EditorError::invalid(
                        "the ZenUML message order did not change",
                    ));
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn apply_generic_zenuml(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddEdge { from, to, label } => apply_zenuml(
            before,
            &ZenUmlEdit::AddMessage {
                from: from.clone(),
                to: to.clone(),
                label: label.clone(),
                style: MessageStyle::SolidArrow,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::ZenUml(view) = before.details() else {
                return Err(EditorError::internal("ZenUML view missing"));
            };
            let message = view
                .messages
                .iter()
                .find(|message| message.from == *from && message.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("ZenUML message {from} -> {to} was not found"))
                })?;
            apply_zenuml(
                before,
                &ZenUmlEdit::DeleteMessage {
                    index: message.index,
                },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let DiagramDetails::ZenUml(view) = before.details() else {
                return Err(EditorError::internal("ZenUML view missing"));
            };
            let message = view
                .messages
                .iter()
                .find(|message| message.from == *from && message.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("ZenUML message {from} -> {to} was not found"))
                })?;
            apply_zenuml(
                before,
                &ZenUmlEdit::SetMessageLabel {
                    index: message.index,
                    label: label.clone(),
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for ZenUML diagrams",
        )),
    }
}

pub(crate) fn selection_form_zenuml(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::ZenUml(view) = diagram.details() else {
        return None;
    };
    let message = view.messages.iter().find(|message| message.key == key)?;
    Some(FormSpec {
        target: message.key.clone(),
        title: format!("Message {} -> {}", message.from, message.to),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: message.label.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "style".to_string(),
                label: "Style".to_string(),
                value: zen_style_from_arrow(&message.arrow).token().to_string(),
                kind: FieldKind::Choice(
                    ["SolidArrow", "SolidLine", "DottedArrow", "DottedLine"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                ),
                required: true,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_zenuml(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::ZenUml(view) = diagram.details() else {
        return Err(EditorError::internal("ZenUML view missing"));
    };
    let message = view
        .messages
        .iter()
        .find(|message| message.key == key)
        .ok_or_else(|| EditorError::not_found(format!("ZenUML selection '{key}' was not found")))?;
    if let Some(label_text) = optional_form_value(values, "label") {
        let label = if label_text.is_empty() {
            None
        } else {
            Some(label_text)
        };
        if label != message.label {
            return Ok(Edit::Kind(KindEdit::ZenUml(ZenUmlEdit::SetMessageLabel {
                index: message.index,
                label,
            })));
        }
    }
    if let Some(style_text) = optional_form_value(values, "style") {
        let current = zen_style_from_arrow(&message.arrow);
        let style = match style_text.trim() {
            "SolidArrow" | "->>" => MessageStyle::SolidArrow,
            "SolidLine" | "->" => MessageStyle::SolidLine,
            "DottedArrow" | "-->>" => MessageStyle::DottedArrow,
            "DottedLine" | "-->" => MessageStyle::DottedLine,
            other => {
                return Err(EditorError::invalid(format!(
                    "unknown ZenUML style '{other}'"
                )));
            }
        };
        if style != current {
            return Ok(Edit::Kind(KindEdit::ZenUml(ZenUmlEdit::SetMessageStyle {
                index: message.index,
                style,
            })));
        }
    }
    Err(EditorError::invalid("the ZenUML message did not change"))
}

// ---- C4 and Block (source-oriented views; structured editing is a later slice) ---------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum C4Edit {
    /// C4 structured edits are not implemented yet; the view and source box remain available.
    SourceOnly,
}

pub fn describe_c4(edit: &C4Edit) -> String {
    match edit {
        C4Edit::SourceOnly => "C4 structured edit".to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockEdit {
    /// Block structured edits are not implemented yet; the view and source box remain available.
    SourceOnly,
}

pub fn describe_block(edit: &BlockEdit) -> String {
    match edit {
        BlockEdit::SourceOnly => "block structured edit".to_string(),
    }
}

pub(crate) fn build_c4(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> C4View {
    let mut elements = Vec::new();
    for shape in &graph.c4.shapes {
        elements.push(ViewItem {
            key: shape.id.clone(),
            label: shape.label.clone(),
            item_kind: "element".to_string(),
            fields: vec![
                ("id".to_string(), shape.id.clone()),
                ("label".to_string(), shape.label.clone()),
                ("techn".to_string(), shape.techn.clone().unwrap_or_default()),
                ("descr".to_string(), shape.descr.clone().unwrap_or_default()),
            ],
            span: None,
            geometry: layout
                .nodes
                .get(&shape.id)
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        });
    }
    let boundaries = graph
        .c4
        .boundaries
        .iter()
        .filter(|boundary| boundary.id != "global")
        .map(|boundary| ViewItem {
            key: format!("boundary:{}", boundary.id),
            label: boundary.label.clone(),
            item_kind: "boundary".to_string(),
            fields: vec![
                ("id".to_string(), boundary.id.clone()),
                ("label".to_string(), boundary.label.clone()),
                ("type".to_string(), boundary.boundary_type.clone()),
            ],
            span: None,
            geometry: None,
        })
        .collect();
    let relations = graph
        .c4
        .rels
        .iter()
        .enumerate()
        .map(|(index, rel)| ViewItem {
            key: format!("relation:{index}"),
            label: format!("{} -> {}", rel.from, rel.to),
            item_kind: "relation".to_string(),
            fields: vec![
                ("from".to_string(), rel.from.clone()),
                ("to".to_string(), rel.to.clone()),
                ("label".to_string(), rel.label.clone()),
            ],
            span: None,
            geometry: None,
        })
        .collect();
    let _ = source;
    C4View {
        elements,
        boundaries,
        relations,
    }
}

pub(crate) fn apply_c4(
    before: &Diagram,
    edit: &C4Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    let _ = (before, edit, source);
    Err(EditorError::unsupported(
        "C4 structured editing is not available yet; edit the source",
    ))
}

pub(crate) fn build_block(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> BlockView {
    let columns = graph
        .block
        .as_ref()
        .and_then(|block| block.columns)
        .map(|columns| columns.to_string());
    let blocks =
        graph
            .block
            .as_ref()
            .map(|block| {
                block
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, node)| !node.is_space)
                    .map(|(index, node)| {
                        let label = graph
                            .nodes
                            .get(&node.id)
                            .map(|node| node.label.clone())
                            .unwrap_or_else(|| node.id.clone());
                        let geometry = layout.nodes.get(&node.id).map(|layout_node| {
                            crate::view::ItemGeometry {
                                x: layout_node.x,
                                y: layout_node.y,
                                width: layout_node.width,
                                height: layout_node.height,
                            }
                        });
                        BlockItem {
                            key: node.id.clone(),
                            id: node.id.clone(),
                            label,
                            shape: format!("span {}", node.span),
                            span: geometry,
                            line_index: index,
                            byte: None,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
    let edges = graph
        .edges
        .iter()
        .enumerate()
        .map(|(index, edge)| ViewItem {
            key: format!("edge:{index}"),
            label: edge
                .label
                .clone()
                .unwrap_or_else(|| format!("{} -> {}", edge.from, edge.to)),
            item_kind: "edge".to_string(),
            fields: vec![
                ("from".to_string(), edge.from.clone()),
                ("to".to_string(), edge.to.clone()),
                ("label".to_string(), edge.label.clone().unwrap_or_default()),
            ],
            span: None,
            geometry: None,
        })
        .collect();
    let _ = source;
    BlockView {
        columns,
        blocks,
        edges,
    }
}

pub(crate) fn block_has_groups(source: &str) -> bool {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("block:") || (lower.starts_with("block ") && lower != "block-beta") {
            return true;
        }
        if trimmed.starts_with("<[") || trimmed.contains("<[") {
            return true;
        }
    }
    false
}

pub(crate) fn apply_block(
    before: &Diagram,
    edit: &BlockEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    let _ = (before, edit, source);
    Err(EditorError::unsupported(
        "block structured editing is not available yet; edit the source",
    ))
}

pub(crate) fn selection_form_c4(_diagram: &Diagram, _key: &str) -> Option<FormSpec> {
    None
}

pub(crate) fn form_edit_c4(
    _diagram: &Diagram,
    _key: &str,
    _values: &[(String, String)],
) -> Result<Edit, EditorError> {
    Err(EditorError::unsupported(
        "C4 structured editing is not available yet; edit the source",
    ))
}

pub(crate) fn selection_form_block(_diagram: &Diagram, _key: &str) -> Option<FormSpec> {
    None
}

pub(crate) fn form_edit_block(
    _diagram: &Diagram,
    _key: &str,
    _values: &[(String, String)],
) -> Result<Edit, EditorError> {
    Err(EditorError::unsupported(
        "block structured editing is not available yet; edit the source",
    ))
}
