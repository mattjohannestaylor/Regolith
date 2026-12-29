//! Mermaid requirement-diagram scanner and edits.

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, RequirementNodeItem, RequirementRelationItem,
    RequirementView, SourceSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementKind {
    Requirement,
    Functional,
    Interface,
    Performance,
    Physical,
    DesignConstraint,
    Element,
}

impl RequirementKind {
    pub fn token(self) -> &'static str {
        match self {
            RequirementKind::Requirement => "requirement",
            RequirementKind::Functional => "functionalRequirement",
            RequirementKind::Interface => "interfaceRequirement",
            RequirementKind::Performance => "performanceRequirement",
            RequirementKind::Physical => "physicalRequirement",
            RequirementKind::DesignConstraint => "designConstraint",
            RequirementKind::Element => "element",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "requirement" => Some(RequirementKind::Requirement),
            "functionalrequirement" => Some(RequirementKind::Functional),
            "interfacerequirement" => Some(RequirementKind::Interface),
            "performancerequirement" => Some(RequirementKind::Performance),
            "physicalrequirement" => Some(RequirementKind::Physical),
            "designconstraint" => Some(RequirementKind::DesignConstraint),
            "element" => Some(RequirementKind::Element),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementRelation {
    Contains,
    Copies,
    Derives,
    Satisfies,
    Verifies,
    Refines,
    Traces,
}

impl RequirementRelation {
    pub fn token(self) -> &'static str {
        match self {
            RequirementRelation::Contains => "contains",
            RequirementRelation::Copies => "copies",
            RequirementRelation::Derives => "derives",
            RequirementRelation::Satisfies => "satisfies",
            RequirementRelation::Verifies => "verifies",
            RequirementRelation::Refines => "refines",
            RequirementRelation::Traces => "traces",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text
            .trim()
            .trim_matches('-')
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "contains" => Some(RequirementRelation::Contains),
            "copies" => Some(RequirementRelation::Copies),
            "derives" => Some(RequirementRelation::Derives),
            "satisfies" => Some(RequirementRelation::Satisfies),
            "verifies" => Some(RequirementRelation::Verifies),
            "refines" => Some(RequirementRelation::Refines),
            "traces" => Some(RequirementRelation::Traces),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub fn token(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Risk::Low),
            "medium" => Some(Risk::Medium),
            "high" => Some(Risk::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMethod {
    Analysis,
    Demonstration,
    Inspection,
    Test,
}

impl VerifyMethod {
    pub fn token(self) -> &'static str {
        match self {
            VerifyMethod::Analysis => "analysis",
            VerifyMethod::Demonstration => "demonstration",
            VerifyMethod::Inspection => "inspection",
            VerifyMethod::Test => "test",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "analysis" => Some(VerifyMethod::Analysis),
            "demonstration" => Some(VerifyMethod::Demonstration),
            "inspection" => Some(VerifyMethod::Inspection),
            "test" => Some(VerifyMethod::Test),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequirementEdit {
    AddRequirement {
        kind: RequirementKind,
        name: String,
        id: String,
        text: String,
        risk: Risk,
        verify_method: VerifyMethod,
    },
    AddElement {
        name: String,
        type_label: String,
        docref: String,
    },
    DeleteNode {
        name: String,
        cascade: bool,
    },
    EditField {
        name: String,
        key: String,
        value: String,
    },
    SetRequirementKind {
        name: String,
        kind: RequirementKind,
    },
    AddRelation {
        from: String,
        to: String,
        kind: RequirementRelation,
    },
    DeleteRelation {
        index: usize,
    },
    SetRelationKind {
        index: usize,
        kind: RequirementRelation,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
}

pub fn describe(edit: &RequirementEdit) -> String {
    match edit {
        RequirementEdit::AddRequirement { kind, name, .. } => {
            format!("add {} {name}", kind.token())
        }
        RequirementEdit::AddElement { name, .. } => format!("add element {name}"),
        RequirementEdit::DeleteNode { name, .. } => format!("delete node {name}"),
        RequirementEdit::EditField { name, key, .. } => {
            format!("edit field {key} of {name}")
        }
        RequirementEdit::SetRequirementKind { name, kind } => {
            format!("set {} kind to {}", name, kind.token())
        }
        RequirementEdit::AddRelation { from, to, kind } => {
            format!("add {} relation {from} -> {to}", kind.token())
        }
        RequirementEdit::DeleteRelation { index } => format!("delete relation {index}"),
        RequirementEdit::SetRelationKind { index, kind } => {
            format!("set relation {index} to {}", kind.token())
        }
        RequirementEdit::SetDirection { direction } => format!("set direction {direction:?}"),
    }
}

#[derive(Debug, Clone, Copy)]
struct LineSpan {
    index: usize,
    start: usize,
    end: usize,
    full_end: usize,
}

#[derive(Debug, Clone)]
struct FieldScan {
    key: String,
    value: String,
    value_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct NodeScan {
    name: String,
    kind: RequirementKind,
    kind_token: String,
    kind_range: Range<usize>,
    decl_line: LineSpan,
    block_open_line: Option<usize>,
    block_close_line: Option<usize>,
    inline_block: bool,
    fields: Vec<FieldScan>,
}

#[derive(Debug, Clone)]
struct RelationScan {
    line_index: usize,
    line_range: Range<usize>,
    from: String,
    to: String,
    kind: RequirementRelation,
    kind_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct RequirementScan {
    nodes: Vec<NodeScan>,
    relations: Vec<RelationScan>,
}

pub(crate) fn canonical_field_key(key: &str) -> String {
    match key.trim().to_ascii_lowercase().as_str() {
        "id" => "id".to_string(),
        "text" => "text".to_string(),
        "risk" => "risk".to_string(),
        "verifymethod" | "verification" => "verifyMethod".to_string(),
        "docref" => "docref".to_string(),
        "type" => "type".to_string(),
        other => other.to_string(),
    }
}

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), line.start)
}

fn statement_span(line: &Line<'_>) -> (Range<usize>, String) {
    let (text, base) = effective(line);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (base..base, String::new());
    }
    let lead = text.len() - text.trim_start().len();
    (
        base + lead..base + lead + trimmed.len(),
        trimmed.to_string(),
    )
}

fn scan(source: &str) -> RequirementScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut nodes: Vec<NodeScan> = Vec::new();
    let mut relations: Vec<RelationScan> = Vec::new();
    let mut open: Option<usize> = None;
    let mut skip_header = true;

    for line in &lines {
        let (text, base) = effective(line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if skip_header
            && trimmed
                .to_ascii_lowercase()
                .starts_with("requirementdiagram")
        {
            skip_header = false;
            continue;
        }
        skip_header = false;
        let lead = text.len() - text.trim_start().len();
        let content_base = base + lead;
        let lower = trimmed.to_ascii_lowercase();
        if let Some(active) = open {
            if let Some(close_rel) = text.find('}') {
                let fragment = text[..close_rel].trim();
                if !fragment.is_empty() {
                    let frag_lead = text[..close_rel].len() - text[..close_rel].trim_start().len();
                    let frag_base = base + frag_lead;
                    if let Some(field) = parse_field(fragment, frag_base) {
                        nodes[active].fields.push(field);
                    }
                }
                nodes[active].block_close_line = Some(line.index);
                open = None;
            } else if let Some(field) = parse_field(trimmed, content_base) {
                nodes[active].fields.push(field);
            }
            continue;
        }
        if lower.starts_with("direction ")
            || lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("click ")
            || lower.starts_with("note ")
            || lower.starts_with("acc")
        {
            continue;
        }
        if let Some(relation) = parse_relation(line, trimmed, content_base) {
            ensure_node_placeholder(&mut nodes, &relation.from);
            ensure_node_placeholder(&mut nodes, &relation.to);
            relations.push(relation);
            continue;
        }
        if let Some(open_rel) = text.find('{') {
            let header = text[..open_rel].trim();
            if let Some((kind, name, kind_token, kind_range)) =
                parse_header(header, base, &text[..open_rel])
            {
                let idx = ensure_node(&mut nodes, &name);
                let line_span = LineSpan {
                    index: line.index,
                    start: line.start,
                    end: line.end,
                    full_end: line.full_end,
                };
                nodes[idx].kind = kind;
                nodes[idx].kind_token = kind_token;
                nodes[idx].kind_range = kind_range;
                nodes[idx].decl_line = line_span;
                let tail = &text[open_rel + 1..];
                if let Some(close_rel) = tail.find('}') {
                    let fragment = tail[..close_rel].trim();
                    if !fragment.is_empty() {
                        let frag_lead =
                            tail[..close_rel].len() - tail[..close_rel].trim_start().len();
                        let frag_base = base + open_rel + 1 + frag_lead;
                        if let Some(field) = parse_field(fragment, frag_base) {
                            nodes[idx].fields.push(field);
                        }
                    }
                    nodes[idx].block_close_line = Some(line.index);
                    nodes[idx].inline_block = true;
                } else {
                    nodes[idx].block_open_line = Some(line.index);
                    open = Some(idx);
                }
            }
            continue;
        }
        if let Some((kind, name, kind_token, kind_range)) =
            parse_header(trimmed, content_base, trimmed)
        {
            let idx = ensure_node(&mut nodes, &name);
            nodes[idx].kind = kind;
            nodes[idx].kind_token = kind_token;
            nodes[idx].kind_range = kind_range;
            nodes[idx].decl_line = LineSpan {
                index: line.index,
                start: line.start,
                end: line.end,
                full_end: line.full_end,
            };
        }
    }
    RequirementScan { nodes, relations }
}

fn parse_header(
    header: &str,
    base: usize,
    raw: &str,
) -> Option<(RequirementKind, String, String, Range<usize>)> {
    let trimmed = header.trim();
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let kind_token = parts.next()?.trim().to_string();
    let kind = RequirementKind::parse(&kind_token)?;
    let rest = parts.next()?.trim();
    if rest.is_empty() {
        return None;
    }
    let name = scan::unquote(rest.split_whitespace().next().unwrap_or(rest)).to_string();
    if name.is_empty() {
        return None;
    }
    let raw_trim = raw.trim();
    let raw_lead = raw.len() - raw.trim_start().len();
    let kind_rel = raw_trim.find(&kind_token)?;
    let kind_range = base + raw_lead + kind_rel..base + raw_lead + kind_rel + kind_token.len();
    let _ = raw_trim;
    Some((kind, name, kind_token, kind_range))
}

fn ensure_node_placeholder(nodes: &mut Vec<NodeScan>, name: &str) {
    if nodes.iter().any(|node| node.name == name) {
        return;
    }
    nodes.push(NodeScan {
        name: name.to_string(),
        kind: RequirementKind::Requirement,
        kind_token: "requirement".to_string(),
        kind_range: 0..0,
        decl_line: LineSpan {
            index: 0,
            start: 0,
            end: 0,
            full_end: 0,
        },
        block_open_line: None,
        block_close_line: None,
        inline_block: false,
        fields: Vec::new(),
    });
}

fn ensure_node(nodes: &mut Vec<NodeScan>, name: &str) -> usize {
    if let Some(idx) = nodes.iter().position(|node| node.name == name) {
        return idx;
    }
    nodes.push(NodeScan {
        name: name.to_string(),
        kind: RequirementKind::Requirement,
        kind_token: "requirement".to_string(),
        kind_range: 0..0,
        decl_line: LineSpan {
            index: 0,
            start: 0,
            end: 0,
            full_end: 0,
        },
        block_open_line: None,
        block_close_line: None,
        inline_block: false,
        fields: Vec::new(),
    });
    nodes.len() - 1
}

fn parse_field(text: &str, base: usize) -> Option<FieldScan> {
    let colon = text.find(':')?;
    let key_raw = text[..colon].trim();
    let value_raw = text[colon + 1..].trim();
    if key_raw.is_empty() || value_raw.is_empty() {
        return None;
    }
    let value_lead = text[colon + 1..].len() - text[colon + 1..].trim_start().len();
    let value_start = base + colon + 1 + value_lead;
    let value = scan::unquote(value_raw).to_string();
    Some(FieldScan {
        key: canonical_field_key(key_raw),
        value,
        value_range: value_start..value_start + value_raw.len(),
    })
}

fn parse_relation(line: &Line<'_>, text: &str, base: usize) -> Option<RelationScan> {
    if let Some((left, right)) = text.split_once("->") {
        let to = scan::unquote(right.trim());
        let (from_part, rel_part) = left.trim().split_once('-')?;
        let from = scan::unquote(from_part.trim());
        let kind = RequirementRelation::parse(rel_part)?;
        if from.is_empty() || to.is_empty() {
            return None;
        }
        // Locate byte offsets within the line.
        let left_start = text.find(left).unwrap_or(0);
        let rel_abs = base + left_start + left.find('-').unwrap_or(0) + 1;
        let rel_raw = left.split_once('-').map(|(_, r)| r).unwrap_or("");
        let rel_lead = rel_raw.len() - rel_raw.trim_start().len();
        let kind_len = kind.token().len();
        let kind_range = rel_abs + rel_lead..rel_abs + rel_lead + kind_len;
        return Some(RelationScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            from: from.to_string(),
            to: to.to_string(),
            kind,
            kind_range,
        });
    }
    if let Some((left, right)) = text.split_once("<-") {
        let to = scan::unquote(left.trim());
        let (rel_part, from_part) = right.trim().split_once('-')?;
        let from = scan::unquote(from_part.trim());
        let kind = RequirementRelation::parse(rel_part)?;
        if from.is_empty() || to.is_empty() {
            return None;
        }
        let right_pos = text.find("<-").unwrap_or(0) + 2;
        let rel_start = base + right_pos + (right.len() - right.trim_start().len());
        let kind_range = rel_start..rel_start + kind.token().len();
        return Some(RelationScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            from: from.to_string(),
            to: to.to_string(),
            kind,
            kind_range,
        });
    }
    None
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> RequirementView {
    let scanned = scan(source);
    let mut nodes = Vec::new();
    let mut seen = Vec::new();
    for node in &scanned.nodes {
        seen.push(node.name.clone());
        let fields = node
            .fields
            .iter()
            .map(|field| (field.key.clone(), field.value.clone()))
            .collect();
        let geometry = layout
            .nodes
            .get(&node.name)
            .map(|layout_node| crate::view::ItemGeometry {
                x: layout_node.x,
                y: layout_node.y,
                width: layout_node.width,
                height: layout_node.height,
            });
        let span = if node.decl_line.full_end > node.decl_line.start {
            Some(SourceSpan::new(
                node.decl_line.start,
                node.decl_line.end,
                node.decl_line.index,
            ))
        } else {
            None
        };
        nodes.push(RequirementNodeItem {
            key: node.name.clone(),
            name: node.name.clone(),
            kind: node.kind.token().to_string(),
            fields,
            span,
            geometry,
        });
    }
    for name in graph.nodes.keys() {
        if !seen.iter().any(|existing| existing == name) {
            nodes.push(RequirementNodeItem {
                key: name.clone(),
                name: name.clone(),
                kind: "requirement".to_string(),
                fields: Vec::new(),
                span: None,
                geometry: layout
                    .nodes
                    .get(name)
                    .map(|layout_node| crate::view::ItemGeometry {
                        x: layout_node.x,
                        y: layout_node.y,
                        width: layout_node.width,
                        height: layout_node.height,
                    }),
            });
        }
    }
    let relations = scanned
        .relations
        .iter()
        .enumerate()
        .map(|(index, relation)| RequirementRelationItem {
            key: format!("relation:{index}"),
            index,
            from: relation.from.clone(),
            to: relation.to.clone(),
            kind: relation.kind.token().to_string(),
            span: Some(SourceSpan::new(
                relation.line_range.start,
                relation.line_range.end,
                relation.line_index,
            )),
        })
        .collect();
    RequirementView { nodes, relations }
}

fn validate_name(name: &str) -> Result<(), EditorError> {
    scan::require_one_line(name, "a requirement name")?;
    if name.chars().any(|ch| {
        ch.is_whitespace() || ch.is_control() || matches!(ch, '{' | '}' | ':' | '-' | '<' | '>')
    }) {
        return Err(EditorError::invalid(
            "a requirement name must be a single word without braces or relation punctuation",
        ));
    }
    Ok(())
}

fn validate_value(value: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(value, what)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains('}') || trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain '}}' or a newline"
        )));
    }
    Ok(trimmed.to_string())
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if trimmed
            .to_ascii_lowercase()
            .starts_with("requirementdiagram")
        {
            continue;
        }
        if !line.indent().is_empty() {
            return line.indent().to_string();
        }
    }
    "  ".to_string()
}

fn append_block(source: &str, lines: &[String]) -> SourceEdit {
    let newline = scan::line_ending(source);
    let mut inserted = String::new();
    if source.is_empty() {
        inserted.push_str("requirementDiagram");
        inserted.push_str(newline);
        inserted.push_str(&lines.join(newline));
        return SourceEdit {
            range: 0..0,
            replacement: inserted,
        };
    }
    let at_end = source.len();
    if source.ends_with('\n') {
        inserted.push_str(&lines.join(newline));
        inserted.push_str(newline);
    } else {
        inserted.push_str(newline);
        inserted.push_str(&lines.join(newline));
    }
    SourceEdit {
        range: at_end..at_end,
        replacement: inserted,
    }
}

fn find_node<'a>(scanned: &'a RequirementScan, name: &str) -> Option<&'a NodeScan> {
    scanned.nodes.iter().find(|node| node.name == name)
}

fn block_lines(source: &str, node: &NodeScan) -> Option<(Range<usize>, usize)> {
    let open = node.block_open_line?;
    let close = node.block_close_line?;
    let lines = scan::lines_with_spans(source);
    let open_line = lines.iter().find(|line| line.index == open)?;
    let close_line = lines.iter().find(|line| line.index == close)?;
    Some((open_line.start..close_line.full_end, close))
}

fn field_value_validate(key: &str, value: &str) -> Result<(String, String), EditorError> {
    let canonical = canonical_field_key(key);
    match canonical.as_str() {
        "risk" => {
            let risk = Risk::parse(value).ok_or_else(|| {
                EditorError::invalid(format!("risk '{value}' must be low, medium or high"))
            })?;
            Ok((canonical, risk.token().to_string()))
        }
        "verifyMethod" => {
            let method = VerifyMethod::parse(value).ok_or_else(|| {
                EditorError::invalid(format!(
                    "verifyMethod '{value}' must be analysis, demonstration, inspection or test"
                ))
            })?;
            Ok((canonical, method.token().to_string()))
        }
        _ => Ok((
            canonical,
            validate_value(value, "a requirement field value")?,
        )),
    }
}

fn field_display_key(canonical: &str) -> &'static str {
    match canonical {
        "id" => "id",
        "text" => "text",
        "risk" => "risk",
        "verifyMethod" => "verifyMethod",
        "docref" => "docref",
        "type" => "type",
        _ => "text",
    }
}

pub(crate) fn apply(
    before: &Diagram,
    edit: &RequirementEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Requirement {
        return Err(EditorError::unsupported(format!(
            "{} is not a requirement diagram edit",
            describe(edit)
        )));
    }
    let scanned = scan(source);
    match edit {
        RequirementEdit::AddRequirement {
            kind,
            name,
            id,
            text,
            risk,
            verify_method,
        } => {
            validate_name(name)?;
            if before.node(name).is_some() || find_node(&scanned, name).is_some() {
                return Err(EditorError::invalid(format!(
                    "requirement '{name}' already exists"
                )));
            }
            let id_value = validate_value(id, "a requirement id")?;
            let text_value = validate_value(text, "requirement text")?;
            let indent = first_indent(source);
            let newline = scan::line_ending(source);
            let lines = vec![
                format!("{indent}{} {name} {{", kind.token()),
                format!("{indent}  id: {id_value}"),
                format!("{indent}  text: {text_value}"),
                format!("{indent}  risk: {}", risk.token()),
                format!("{indent}  verifyMethod: {}", verify_method.token()),
                format!("{indent}}}"),
            ];
            let _ = newline;
            let source_edit = append_block(source, &lines);
            let expected_name = name.clone();
            let expected_kind = kind.token().to_string();
            let expected_id = id_value.clone();
            let expected_text = text_value.clone();
            let expected_risk = risk.token().to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let node = view
                        .nodes
                        .iter()
                        .find(|node| node.name == expected_name)
                        .ok_or_else(|| {
                            EditorError::invalid("the new requirement did not appear")
                        })?;
                    if node.kind != expected_kind
                        || node
                            .fields
                            .iter()
                            .find(|(k, _)| k == "id")
                            .map(|(_, v)| v.as_str())
                            != Some(expected_id.as_str())
                        || node
                            .fields
                            .iter()
                            .find(|(k, _)| k == "text")
                            .map(|(_, v)| v.as_str())
                            != Some(expected_text.as_str())
                        || node
                            .fields
                            .iter()
                            .find(|(k, _)| k == "risk")
                            .map(|(_, v)| v.as_str())
                            != Some(expected_risk.as_str())
                    {
                        return Err(EditorError::invalid(
                            "the requirement fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::AddElement {
            name,
            type_label,
            docref,
        } => {
            validate_name(name)?;
            if before.node(name).is_some() || find_node(&scanned, name).is_some() {
                return Err(EditorError::invalid(format!(
                    "element '{name}' already exists"
                )));
            }
            let type_value = validate_value(type_label, "an element type")?;
            let docref_value = validate_value(docref, "an element docref")?;
            let indent = first_indent(source);
            let lines = vec![
                format!("{indent}element {name} {{"),
                format!("{indent}  type: {type_value}"),
                format!("{indent}  docref: {docref_value}"),
                format!("{indent}}}"),
            ];
            let source_edit = append_block(source, &lines);
            let expected_name = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let node = view
                        .nodes
                        .iter()
                        .find(|node| node.name == expected_name)
                        .ok_or_else(|| EditorError::invalid("the new element did not appear"))?;
                    if node.kind != "element"
                        || node
                            .fields
                            .iter()
                            .find(|(k, _)| k == "type")
                            .map(|(_, v)| v.as_str())
                            != Some(type_value.as_str())
                        || node
                            .fields
                            .iter()
                            .find(|(k, _)| k == "docref")
                            .map(|(_, v)| v.as_str())
                            != Some(docref_value.as_str())
                    {
                        return Err(EditorError::invalid(
                            "the element fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::DeleteNode { name, cascade } => {
            validate_name(name)?;
            let node = find_node(&scanned, name)
                .ok_or_else(|| EditorError::not_found(format!("node '{name}' was not found")))?;
            let touching: Vec<&RelationScan> = scanned
                .relations
                .iter()
                .filter(|relation| relation.from == *name || relation.to == *name)
                .collect();
            if !touching.is_empty() && !*cascade {
                let candidates = touching
                    .iter()
                    .map(|relation| format!("{} -> {}", relation.from, relation.to))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(EditorError::invalid(format!(
                    "node '{name}' has relations ({candidates}); cascade deletion is required"
                )));
            }
            let mut ranges: Vec<Range<usize>> = Vec::new();
            if let Some((block_range, _)) = block_lines(source, node) {
                ranges.push(block_range);
            } else if node.decl_line.full_end > node.decl_line.start {
                let lines = scan::lines_with_spans(source);
                if let Some(line) = lines
                    .into_iter()
                    .find(|line| line.index == node.decl_line.index)
                {
                    ranges.push(line.start..line.full_end);
                }
            }
            for relation in touching {
                ranges.push(relation.line_range.clone());
            }
            ranges.sort_by_key(|range| range.start);
            ranges.dedup_by(|a, b| a == b);
            if ranges.is_empty() {
                return Err(EditorError::unsupported(format!(
                    "node '{name}' has no source declaration to delete"
                )));
            }
            let edits = ranges
                .into_iter()
                .map(|range| SourceEdit {
                    range,
                    replacement: String::new(),
                })
                .collect();
            finish_edit(source, edits, describe(edit), |after, _| {
                let DiagramDetails::Requirement(view) = after.details() else {
                    return Err(EditorError::internal("requirement view missing after edit"));
                };
                if view.nodes.iter().any(|node| node.name == *name) {
                    return Err(EditorError::invalid("the deleted node is still present"));
                }
                if view
                    .relations
                    .iter()
                    .any(|relation| relation.from == *name || relation.to == *name)
                {
                    return Err(EditorError::invalid(
                        "a relation touching the deleted node is still present",
                    ));
                }
                Ok(())
            })
        }
        RequirementEdit::EditField { name, key, value } => {
            validate_name(name)?;
            let (canonical, value) = field_value_validate(key, value)?;
            let node = find_node(&scanned, name)
                .ok_or_else(|| EditorError::not_found(format!("node '{name}' was not found")))?;
            let existing = node
                .fields
                .iter()
                .find(|field| field.key.eq_ignore_ascii_case(&canonical));
            let source_edit = if let Some(field) = existing {
                if field.value == value {
                    return Err(EditorError::invalid("the field value did not change"));
                }
                SourceEdit {
                    range: field.value_range.clone(),
                    replacement: value.clone(),
                }
            } else if node.inline_block {
                return Err(EditorError::unsupported(
                    "fields cannot be added to a single-line requirement block; edit the source",
                ));
            } else if let (Some(open), Some(close)) = (node.block_open_line, node.block_close_line)
            {
                if open == close {
                    return Err(EditorError::unsupported(
                        "fields cannot be added to a single-line requirement block; edit the source",
                    ));
                }
                let lines = scan::lines_with_spans(source);
                let close_line = lines
                    .iter()
                    .find(|line| line.index == close)
                    .ok_or_else(|| EditorError::internal("requirement closing line missing"))?;
                let indent = format!("{}  ", first_indent(source));
                let line = format!("{indent}{}: {value}", field_display_key(&canonical));
                scan::insert_before_line(source, close_line, &[line])
            } else if node.decl_line.full_end > node.decl_line.start && node.decl_line.index != 0 {
                let lines = scan::lines_with_spans(source);
                let decl_line = lines
                    .iter()
                    .find(|line| line.index == node.decl_line.index)
                    .ok_or_else(|| EditorError::internal("requirement declaration line missing"))?;
                let newline = scan::line_ending(source);
                let indent = decl_line.indent().to_string();
                let inner = format!(
                    "{} {} {{{newline}{indent}  {}: {value}{newline}{indent}}}",
                    node.kind.token(),
                    node.name,
                    field_display_key(&canonical)
                );
                let (content_range, _) = statement_span(decl_line);
                SourceEdit {
                    range: content_range,
                    replacement: inner,
                }
            } else {
                return Err(EditorError::invalid(format!(
                    "node '{name}' has no block to add field '{key}'"
                )));
            };
            let expected_key = canonical.clone();
            let expected_value = value.clone();
            let node_name = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let node = view
                        .nodes
                        .iter()
                        .find(|node| node.name == node_name)
                        .ok_or_else(|| EditorError::invalid("the node disappeared"))?;
                    let found = node
                        .fields
                        .iter()
                        .find(|(k, _)| k == &expected_key)
                        .map(|(_, v)| v.as_str());
                    if found != Some(expected_value.as_str()) {
                        return Err(EditorError::invalid("the field did not change"));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::SetRequirementKind { name, kind } => {
            validate_name(name)?;
            let node = find_node(&scanned, name)
                .ok_or_else(|| EditorError::not_found(format!("node '{name}' was not found")))?;
            if node.kind == *kind {
                return Err(EditorError::invalid("the requirement kind is unchanged"));
            }
            if node.kind_range.start == node.kind_range.end {
                return Err(EditorError::unsupported(format!(
                    "node '{name}' is implicit and has no header to change"
                )));
            }
            let source_edit = SourceEdit {
                range: node.kind_range.clone(),
                replacement: kind.token().to_string(),
            };
            let expected = kind.token().to_string();
            let node_name = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let node = view
                        .nodes
                        .iter()
                        .find(|node| node.name == node_name)
                        .ok_or_else(|| EditorError::invalid("the node disappeared"))?;
                    if node.kind != expected {
                        return Err(EditorError::invalid("the requirement kind did not change"));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::AddRelation { from, to, kind } => {
            validate_name(from)?;
            validate_name(to)?;
            if find_node(&scanned, from).is_none() && before.node(from).is_none() {
                return Err(EditorError::not_found(format!(
                    "requirement '{from}' was not found"
                )));
            }
            if find_node(&scanned, to).is_none() && before.node(to).is_none() {
                return Err(EditorError::not_found(format!(
                    "requirement '{to}' was not found"
                )));
            }
            let indent = first_indent(source);
            let line = format!("{indent}{from} - {} -> {to}", kind.token());
            let source_edit = if source.ends_with('\n') {
                let newline = scan::line_ending(source);
                SourceEdit {
                    range: source.len()..source.len(),
                    replacement: format!("{line}{newline}"),
                }
            } else {
                let newline = scan::line_ending(source);
                SourceEdit {
                    range: source.len()..source.len(),
                    replacement: format!("{newline}{line}"),
                }
            };
            let expected_from = from.clone();
            let expected_to = to.clone();
            let expected_kind = kind.token().to_string();
            let new_index = scanned.relations.len();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let relation = view
                        .relations
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new relation did not appear"))?;
                    if relation.from != expected_from
                        || relation.to != expected_to
                        || relation.kind != expected_kind
                    {
                        return Err(EditorError::invalid(
                            "the relation fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::DeleteRelation { index } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            let before_count = scanned.relations.len();
            let source_edit = SourceEdit {
                range: relation.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Requirement(view) = after.details() else {
                    return Err(EditorError::internal("requirement view missing after edit"));
                };
                if view.relations.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the relation changed the wrong count",
                    ));
                }
                Ok(())
            })
        }
        RequirementEdit::SetRelationKind { index, kind } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            if relation.kind == *kind {
                return Err(EditorError::invalid("the relation kind is unchanged"));
            }
            let source_edit = SourceEdit {
                range: relation.kind_range.clone(),
                replacement: kind.token().to_string(),
            };
            let expected = kind.token().to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Requirement(view) = after.details() else {
                        return Err(EditorError::internal("requirement view missing after edit"));
                    };
                    let relation = view
                        .relations
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the relation disappeared"))?;
                    if relation.kind != expected {
                        return Err(EditorError::invalid("the relation kind did not change"));
                    }
                    Ok(())
                },
            )
        }
        RequirementEdit::SetDirection { direction } => {
            super::apply_set_direction(before, *direction, source)
        }
    }
}

pub(crate) fn apply_generic(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { id, label, shape } => {
            let _ = shape;
            let name = id.clone();
            let text = if label.is_empty() || label == id {
                name.clone()
            } else {
                label.clone()
            };
            apply(
                before,
                &RequirementEdit::AddRequirement {
                    kind: RequirementKind::Requirement,
                    name,
                    id: id.clone(),
                    text,
                    risk: Risk::Medium,
                    verify_method: VerifyMethod::Inspection,
                },
                source,
            )
        }
        Edit::DeleteNode { id } => apply(
            before,
            &RequirementEdit::DeleteNode {
                name: id.clone(),
                cascade: true,
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "requirement diagrams do not have node shapes",
        )),
        Edit::AddEdge { from, to, .. } => apply(
            before,
            &RequirementEdit::AddRelation {
                from: from.clone(),
                to: to.clone(),
                kind: RequirementRelation::Traces,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Requirement(view) = before.details() else {
                return Err(EditorError::internal("requirement view missing"));
            };
            let relation = view
                .relations
                .iter()
                .find(|relation| relation.from == *from && relation.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("relation {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &RequirementEdit::DeleteRelation {
                    index: relation.index,
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for requirement diagrams",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Requirement(view) = diagram.details() else {
        return None;
    };
    if let Some(node) = view
        .nodes
        .iter()
        .find(|node| node.key == key || node.name == key)
    {
        let mut fields = vec![FieldSpec {
            key: "kind".to_string(),
            label: "Kind".to_string(),
            value: node.kind.clone(),
            kind: FieldKind::Choice(
                [
                    "Requirement",
                    "Functional",
                    "Interface",
                    "Performance",
                    "Physical",
                    "DesignConstraint",
                    "Element",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ),
            required: true,
        }];
        for key in ["id", "text", "risk", "verifyMethod", "type", "docref"] {
            let value = node
                .fields
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            let kind = match key {
                "risk" => FieldKind::Choice(
                    ["low", "medium", "high"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                ),
                "verifyMethod" => FieldKind::Choice(
                    ["analysis", "demonstration", "inspection", "test"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                ),
                _ => FieldKind::Text,
            };
            fields.push(FieldSpec {
                key: key.to_string(),
                label: key.to_string(),
                value,
                kind,
                required: false,
            });
        }
        return Some(FormSpec {
            target: node.key.clone(),
            title: format!("Requirement {}", node.name),
            fields,
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(relation) = view.relations.iter().find(|relation| relation.key == key) {
        return Some(FormSpec {
            target: relation.key.clone(),
            title: format!("Relation {} -> {}", relation.from, relation.to),
            fields: vec![FieldSpec {
                key: "kind".to_string(),
                label: "Kind".to_string(),
                value: relation.kind.clone(),
                kind: FieldKind::Choice(
                    [
                        "contains",
                        "copies",
                        "derives",
                        "satisfies",
                        "verifies",
                        "refines",
                        "traces",
                    ]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                ),
                required: true,
            }],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Requirement(view) = diagram.details() else {
        return Err(EditorError::internal("requirement view missing"));
    };
    if let Some(node) = view
        .nodes
        .iter()
        .find(|node| node.key == key || node.name == key)
    {
        if let Some(kind_text) = optional_form_value(values, "kind") {
            if let Some(kind) = RequirementKind::parse(&kind_text) {
                if node.kind != kind.token() {
                    return Ok(Edit::Kind(KindEdit::Requirement(
                        RequirementEdit::SetRequirementKind {
                            name: node.name.clone(),
                            kind,
                        },
                    )));
                }
            }
        }
        for field in &node.fields {
            if let Some(new_value) = optional_form_value(values, &field.0) {
                if new_value != field.1 {
                    return Ok(Edit::Kind(KindEdit::Requirement(
                        RequirementEdit::EditField {
                            name: node.name.clone(),
                            key: field.0.clone(),
                            value: new_value,
                        },
                    )));
                }
            }
        }
        return Err(EditorError::invalid("the requirement did not change"));
    }
    if let Some(relation) = view.relations.iter().find(|relation| relation.key == key) {
        let kind_text = form_value(values, "kind")?;
        let kind = RequirementRelation::parse(&kind_text).ok_or_else(|| {
            EditorError::invalid(format!("unknown requirement relation kind '{kind_text}'"))
        })?;
        return Ok(Edit::Kind(KindEdit::Requirement(
            RequirementEdit::SetRelationKind {
                index: relation.index,
                kind,
            },
        )));
    }
    Err(EditorError::not_found(format!(
        "requirement selection '{key}' was not found"
    )))
}
