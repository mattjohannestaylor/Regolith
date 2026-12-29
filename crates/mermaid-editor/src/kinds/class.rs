//! Mermaid class-diagram scanner and edits.

use std::collections::BTreeMap;
use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    ClassItem, ClassRelationItem, ClassView, DiagramDetails, FieldKind, FieldSpec, FormSpec,
    SourceSpan,
};

const RELATION_TOKENS: [&str; 13] = [
    "<|..", "..|>", "<|--", "--|>", "*--", "--*", "o--", "--o", "<..", "..>", "<--", "-->", "--",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberKind {
    Attribute,
    Method,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassRelationKind {
    Inheritance,
    Composition,
    Aggregation,
    Association,
    Dependency,
    Realization,
}

impl ClassRelationKind {
    pub fn token(&self) -> &'static str {
        match self {
            ClassRelationKind::Inheritance => "<|--",
            ClassRelationKind::Composition => "*--",
            ClassRelationKind::Aggregation => "o--",
            ClassRelationKind::Association => "--",
            ClassRelationKind::Dependency => "..>",
            ClassRelationKind::Realization => "<|..",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        let normalized = match token {
            "<|--" | "--|>" => "<|--",
            "*--" | "--*" => "*--",
            "o--" | "--o" => "o--",
            "--" => "--",
            "..>" | "<.." => "..>",
            "<|.." | "..|>" => "<|..",
            _ => return None,
        };
        Some(match normalized {
            "<|--" => ClassRelationKind::Inheritance,
            "*--" => ClassRelationKind::Composition,
            "o--" => ClassRelationKind::Aggregation,
            "--" => ClassRelationKind::Association,
            "..>" => ClassRelationKind::Dependency,
            _ => ClassRelationKind::Realization,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassEdit {
    AddClass {
        id: String,
        label: String,
    },
    DeleteClass {
        id: String,
    },
    RenameClassLabel {
        id: String,
        label: String,
    },
    SetClassAnnotation {
        id: String,
        annotation: String,
    },
    AddMember {
        class: String,
        member: String,
        kind: MemberKind,
    },
    EditMember {
        class: String,
        index: usize,
        member: String,
    },
    DeleteMember {
        class: String,
        index: usize,
    },
    AddRelation {
        from: String,
        to: String,
        kind: ClassRelationKind,
        label: Option<String>,
        from_multiplicity: Option<String>,
        to_multiplicity: Option<String>,
    },
    DeleteRelation {
        index: usize,
    },
    SetRelationLabel {
        index: usize,
        label: Option<String>,
    },
    SetRelationKind {
        index: usize,
        kind: ClassRelationKind,
    },
    SetRelationMultiplicity {
        index: usize,
        from: Option<String>,
        to: Option<String>,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
}

pub fn describe(edit: &ClassEdit) -> String {
    match edit {
        ClassEdit::AddClass { id, .. } => format!("add class {id}"),
        ClassEdit::DeleteClass { id } => format!("delete class {id}"),
        ClassEdit::RenameClassLabel { id, label } => format!("rename class {id} to {label}"),
        ClassEdit::SetClassAnnotation { id, annotation } => {
            if annotation.is_empty() {
                format!("clear annotation of class {id}")
            } else {
                format!("set annotation of class {id} to {annotation}")
            }
        }
        ClassEdit::AddMember { class, .. } => format!("add member to class {class}"),
        ClassEdit::EditMember { class, index, .. } => {
            format!("edit member {index} of class {class}")
        }
        ClassEdit::DeleteMember { class, index } => {
            format!("delete member {index} of class {class}")
        }
        ClassEdit::AddRelation { from, to, kind, .. } => {
            format!("add {} relation {from} -> {to}", kind.token())
        }
        ClassEdit::DeleteRelation { index } => format!("delete relation {index}"),
        ClassEdit::SetRelationLabel { index, .. } => format!("set label of relation {index}"),
        ClassEdit::SetRelationKind { index, kind } => {
            format!("set relation {index} to {}", kind.token())
        }
        ClassEdit::SetRelationMultiplicity { index, .. } => {
            format!("set multiplicity of relation {index}")
        }
        ClassEdit::SetDirection { direction } => {
            format!("set direction {direction:?}")
        }
    }
}

#[derive(Debug, Clone)]
struct MemberEntry {
    class_id: String,
    value: String,
    is_annotation: bool,
    /// Range of the member text itself.
    value_range: Range<usize>,
    /// Whole item for deletion: either the physical line (line_start..full_end) or an inline
    /// segment that includes its separator handled separately.
    line_range: Range<usize>,
    inline: bool,
}

#[derive(Debug, Clone)]
struct RelationScan {
    line_index: usize,
    line_range: Range<usize>,
    left_range: Range<usize>,
    right_range: Range<usize>,
    token_range: Range<usize>,
    from: String,
    to: String,
    token: String,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    from_multiplicity: Option<String>,
    from_mult_range: Option<Range<usize>>,
    to_multiplicity: Option<String>,
    to_mult_range: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
struct ClassScan {
    /// Declared or referenced class ids in first-seen order.
    ids: Vec<String>,
    labels: BTreeMap<String, String>,
    annotations: BTreeMap<String, String>,
    decl_headers: BTreeMap<String, Range<usize>>,
    decl_lines: BTreeMap<String, Range<usize>>,
    decl_block_open: BTreeMap<String, (usize, Option<usize>)>,
    members: Vec<MemberEntry>,
    relations: Vec<RelationScan>,
}

impl ClassScan {
    fn ensure_class(&mut self, id: &str) {
        if !self.ids.iter().any(|existing| existing == id) {
            self.ids.push(id.to_string());
        }
    }

    fn members_for(&self, id: &str) -> Vec<&MemberEntry> {
        self.members
            .iter()
            .filter(|entry| entry.class_id == id && !entry.is_annotation)
            .collect()
    }
}

fn header_code_lines(source: &str) -> Vec<Line<'_>> {
    scan::code_lines(source, CommentStyle::PercentPercent)
}

fn scan(source: &str) -> ClassScan {
    let lines = header_code_lines(source);
    let mut out = ClassScan {
        ids: Vec::new(),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        decl_headers: BTreeMap::new(),
        decl_lines: BTreeMap::new(),
        decl_block_open: BTreeMap::new(),
        members: Vec::new(),
        relations: Vec::new(),
    };
    let mut skip_header = true;
    let mut open_block: Option<String> = None;
    for line in &lines {
        let trimmed = line.text.trim();
        if skip_header && trimmed.to_ascii_lowercase().starts_with("classdiagram") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if trimmed.is_empty() {
            continue;
        }
        if let Some(active) = open_block.clone() {
            if let Some(close_rel) = line.text.find('}') {
                let fragment = line.text[..close_rel].trim();
                if !fragment.is_empty() {
                    let frag_start =
                        line.start + line.text[..close_rel].find(fragment).unwrap_or(0);
                    push_member_entry(
                        &mut out,
                        &active,
                        fragment,
                        line.start..line.full_end,
                        frag_start..frag_start + fragment.len(),
                        false,
                    );
                }
                if let Some(entry) = out.decl_block_open.get_mut(&active) {
                    entry.1 = Some(line.index);
                } else {
                    out.decl_block_open
                        .insert(active.clone(), (line.index, Some(line.index)));
                }
                open_block = None;
            } else {
                let value = trimmed.starts_with("<<") && trimmed.ends_with(">>");
                let content = line.trimmed();
                let start = line.content_start();
                if !content.is_empty() {
                    push_member_entry(
                        &mut out,
                        &active,
                        content,
                        line.start..line.full_end,
                        start..start + content.len(),
                        value,
                    );
                }
            }
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("direction ")
            || lower.starts_with("classdef ")
            || lower.starts_with("cssclass ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("note ")
            || lower.starts_with("namespace ")
            || lower.starts_with("click ")
            || lower.starts_with("acc")
        {
            continue;
        }
        if let Some((relation, left_offset, token_offset)) = parse_relation(line) {
            out.ensure_class(&relation.from);
            out.ensure_class(&relation.to);
            let _ = (left_offset, token_offset);
            out.relations.push(relation);
            continue;
        }
        if let Some(rest) = line.text.trim_start().strip_prefix("class ") {
            let rest_start = line.start + (line.text.len() - line.text.trim_start().len()) + 6;
            let rest_trim = rest.trim_start();
            let rest_abs = rest_start + (rest.len() - rest_trim.len());
            if let Some(decl) = parse_class_declaration(line, rest_trim, rest_abs, &mut out) {
                out.decl_headers
                    .insert(decl.id.clone(), decl.header_range.clone());
                out.decl_lines
                    .insert(decl.id.clone(), line.start..line.full_end);
                if let Some(label) = decl.label {
                    out.labels.insert(decl.id.clone(), label);
                }
                if let Some(annotation) = decl.annotation {
                    out.annotations.insert(decl.id.clone(), annotation);
                }
                out.ensure_class(&decl.id);
                if decl.open_block {
                    open_block = Some(decl.id.clone());
                    out.decl_block_open
                        .entry(decl.id.clone())
                        .or_insert((line.index, None));
                }
                for entry in decl.inline_entries {
                    push_member_entry(
                        &mut out,
                        &decl.id,
                        &entry.value,
                        line.start..line.full_end,
                        entry.range,
                        entry.is_annotation,
                    );
                }
            } else if let Some(decl) = parse_class_declaration_fallback(line, rest_trim, rest_abs) {
                out.ensure_class(&decl.0);
                out.labels
                    .entry(decl.0.clone())
                    .or_insert_with(|| decl.0.clone());
                out.decl_headers.insert(decl.0.clone(), decl.1);
                out.decl_lines
                    .insert(decl.0.clone(), line.start..line.full_end);
            }
            continue;
        }
        if let Some(colon) = line.text.find(':') {
            let id = line.text[..colon].trim();
            if !id.is_empty() && !id.contains(char::is_whitespace) {
                let member = line.text[colon + 1..].trim();
                if !member.is_empty() {
                    let base = line.start + line.text[..colon + 1].len();
                    let member_start = base
                        + (line.text[colon + 1..].len()
                            - line.text[colon + 1..].trim_start().len());
                    let is_annotation = member.starts_with("<<") && member.ends_with(">>");
                    out.ensure_class(id);
                    if is_annotation {
                        out.annotations
                            .insert(id.to_string(), member[2..member.len() - 2].to_string());
                    }
                    push_member_entry(
                        &mut out,
                        id,
                        member,
                        line.start..line.full_end,
                        member_start..member_start + member.len(),
                        is_annotation,
                    );
                }
            }
        }
    }
    out
}

struct InlineEntry {
    value: String,
    range: Range<usize>,
    is_annotation: bool,
}

struct ParsedDecl {
    id: String,
    label: Option<String>,
    annotation: Option<String>,
    header_range: Range<usize>,
    open_block: bool,
    inline_entries: Vec<InlineEntry>,
}

fn parse_class_declaration(
    line: &Line<'_>,
    rest: &str,
    rest_abs: usize,
    out: &mut ClassScan,
) -> Option<ParsedDecl> {
    let mut header_end = rest.len();
    let mut open_block = false;
    let mut inline: Vec<InlineEntry> = Vec::new();
    if let Some(open_rel) = rest.find('{') {
        header_end = open_rel;
        let tail = &rest[open_rel + 1..];
        if let Some(close_rel) = tail.find('}') {
            let body_start = rest_abs + open_rel + 1;
            let body = &tail[..close_rel];
            if !body.trim().is_empty() {
                let mut seg_start = 0usize;
                for (idx, ch) in body.char_indices() {
                    if ch == ';' {
                        add_inline_segment(&mut inline, body, seg_start, idx, body_start);
                        seg_start = idx + 1;
                    }
                }
                add_inline_segment(&mut inline, body, seg_start, body.len(), body_start);
            }
        } else {
            open_block = true;
        }
    }
    let header = rest[..header_end].trim();
    if header.is_empty() {
        return None;
    }
    let header_lead = rest[..header_end].len() - rest[..header_end].trim_start().len();
    let header_range = rest_abs + header_lead..rest_abs + header_lead + header.len();
    let lower = header.to_ascii_lowercase();
    let (id, label) = if let Some(as_idx) = lower.find(" as ") {
        let label_part = header[..as_idx].trim();
        let id_part = header[as_idx + 4..].trim();
        if id_part.is_empty() {
            return None;
        }
        (
            id_part.to_string(),
            Some(scan::unquote(label_part).to_string()),
        )
    } else if header.starts_with('"') && header.ends_with('"') {
        let label = scan::unquote(header).to_string();
        (label.clone(), Some(label))
    } else {
        (scan::unquote(header).to_string(), None)
    };
    if id.is_empty() {
        return None;
    }
    let annotation = inline
        .iter()
        .find(|entry| entry.is_annotation)
        .map(|entry| entry.value[2..entry.value.len() - 2].to_string());
    let _ = (&line, out);
    Some(ParsedDecl {
        id,
        label,
        annotation,
        header_range,
        open_block,
        inline_entries: inline,
    })
}

fn add_inline_segment(
    inline: &mut Vec<InlineEntry>,
    body: &str,
    start: usize,
    end: usize,
    body_start: usize,
) {
    let raw = &body[start..end];
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let lead = raw.len() - raw.trim_start().len();
    let abs_start = body_start + start + lead;
    let is_annotation = trimmed.starts_with("<<") && trimmed.ends_with(">>");
    inline.push(InlineEntry {
        value: trimmed.to_string(),
        range: abs_start..abs_start + trimmed.len(),
        is_annotation,
    });
}

fn parse_class_declaration_fallback(
    line: &Line<'_>,
    rest: &str,
    rest_abs: usize,
) -> Option<(String, Range<usize>)> {
    let header = rest.split('{').next().unwrap_or(rest).trim();
    if header.is_empty() {
        return None;
    }
    let id = match header.to_ascii_lowercase().find(" as ") {
        Some(idx) => header[idx + 4..].trim().to_string(),
        None => scan::unquote(header).to_string(),
    };
    if id.is_empty() {
        return None;
    }
    let lead = rest.len() - rest.trim_start().len();
    let range = rest_abs + lead..rest_abs + lead + header.len();
    let _ = line;
    Some((id, range))
}

fn push_member_entry(
    out: &mut ClassScan,
    class_id: &str,
    value: &str,
    line_range: Range<usize>,
    value_range: Range<usize>,
    is_annotation: bool,
) {
    if is_annotation && value.starts_with("<<") && value.ends_with(">>") && value.len() >= 4 {
        let annotation = value[2..value.len() - 2].trim().to_string();
        out.annotations.insert(class_id.to_string(), annotation);
    }
    let inline = line_range.start == value_range.start
        && line_range.end == value_range.end
        && line_range.end > line_range.start;
    out.members.push(MemberEntry {
        class_id: class_id.to_string(),
        value: value.to_string(),
        is_annotation,
        value_range,
        line_range,
        inline,
    });
}

fn parse_relation(line: &Line<'_>) -> Option<(RelationScan, usize, usize)> {
    let content = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    let content = content.trim_end();
    if content.is_empty() || content.to_ascii_lowercase().starts_with("class ") {
        return None;
    }
    for token in RELATION_TOKENS {
        let Some(pos) = content.find(token) else {
            continue;
        };
        let left_raw = &content[..pos];
        let right_raw = &content[pos + token.len()..];
        if left_raw.trim().is_empty() || right_raw.trim().is_empty() {
            continue;
        }
        let base = line.start;
        let left_abs_start = base + (left_raw.len() - left_raw.trim_start().len());
        let left_trim = left_raw.trim();
        let _left_abs_end = left_abs_start + left_trim.len();
        let token_start = base + pos;
        let token_end = token_start + token.len();
        let right_base = base + pos + token.len();
        let right_lead = right_raw.len() - right_raw.trim_start().len();
        let right_abs_start = right_base + right_lead;
        let right_trimmed = right_raw.trim();

        // Left multiplicity: trailing quoted string.
        let (left_entity, from_mult, from_range) =
            split_left_multiplicity(left_trim, left_abs_start);
        // Right: split label at first ':'.
        let (right_part, label, label_range) = match right_trimmed.find(':') {
            Some(colon) => {
                let before = right_trimmed[..colon].trim_end();
                let after = right_trimmed[colon + 1..].trim();
                let after_start = right_abs_start + right_trimmed[..colon].len() + 1;
                let after_lead = right_trimmed[colon + 1..].len()
                    - right_trimmed[colon + 1..].trim_start().len();
                let after_range = if after.is_empty() {
                    None
                } else {
                    Some(after_start + after_lead..after_start + after_lead + after.len())
                };
                (
                    before.trim(),
                    (if after.is_empty() {
                        None
                    } else {
                        Some(after.to_string())
                    }),
                    after_range,
                )
            }
            None => (right_trimmed, None, None),
        };
        let (right_entity, to_mult, to_range) =
            split_right_multiplicity(right_part, right_abs_start);
        if left_entity.is_empty() || right_entity.is_empty() {
            continue;
        }
        let left_quoted = left_entity.starts_with('"') && left_entity.ends_with('"');
        let right_quoted = right_entity.starts_with('"') && right_entity.ends_with('"');
        let from = scan::unquote(left_entity);
        let to = scan::unquote(right_entity);
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let left_trim_offset = left_abs_start;
        let from_start = if left_quoted {
            left_trim_offset + 1
        } else {
            left_trim_offset
        };
        let from_end = from_start + from.len();
        let to_offset = right_part
            .rfind(right_entity)
            .unwrap_or(right_part.len().saturating_sub(right_entity.len()));
        let to_base = right_abs_start + to_offset;
        let to_start = if right_quoted { to_base + 1 } else { to_base };
        let to_end = to_start + to.len();
        let relation = RelationScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            left_range: from_start..from_end,
            right_range: to_start..to_end,
            token_range: token_start..token_end,
            from: from.to_string(),
            to: to.to_string(),
            token: token.to_string(),
            label,
            label_range,
            from_multiplicity: from_mult.map(|(value, _)| value),
            from_mult_range: from_range.map(|(_, range)| range),
            to_multiplicity: to_mult.map(|(value, _)| value),
            to_mult_range: to_range.map(|(_, range)| range),
        };
        return Some((relation, left_abs_start, token_start));
    }
    None
}

fn split_left_multiplicity(
    text: &str,
    base: usize,
) -> (
    &str,
    Option<(String, Range<usize>)>,
    Option<(String, Range<usize>)>,
) {
    let trimmed = text.trim();
    let trimmed_start = base + (text.len() - text.trim_start().len());
    if let Some(rel) = trimmed.rfind('"') {
        if rel > 0 {
            let before = &trimmed[..rel];
            if let Some(open) = before.rfind('"') {
                let after_quote = &trimmed[rel + 1..];
                if after_quote.trim().is_empty() {
                    let entity = trimmed[..open].trim_end();
                    if !entity.is_empty() {
                        let value = trimmed[open + 1..rel].to_string();
                        let range = trimmed_start + open..trimmed_start + rel + 1;
                        return (
                            entity,
                            Some((value.clone(), range.clone())),
                            Some((value, range)),
                        );
                    }
                }
            }
        }
    }
    (trimmed, None, None)
}

fn split_right_multiplicity(
    text: &str,
    base: usize,
) -> (
    &str,
    Option<(String, Range<usize>)>,
    Option<(String, Range<usize>)>,
) {
    let trimmed = text.trim();
    let trimmed_start = base + (text.len() - text.trim_start().len());
    if trimmed.starts_with('"') {
        if let Some(close) = trimmed[1..].find('"').map(|i| i + 1) {
            let rest = trimmed[close + 1..].trim_start();
            if !rest.is_empty() {
                let value = trimmed[1..close].to_string();
                let range = trimmed_start..trimmed_start + close + 1;
                return (
                    rest,
                    Some((value.clone(), range.clone())),
                    Some((value, range)),
                );
            }
        }
    }
    (trimmed, None, None)
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> ClassView {
    let scanned = scan(source);
    let mut classes = Vec::new();
    let mut seen = Vec::new();
    for id in &scanned.ids {
        seen.push(id.clone());
    }
    for id in graph.nodes.keys() {
        if !seen.iter().any(|existing| existing == id) {
            seen.push(id.clone());
        }
    }
    for id in seen {
        let label = scanned
            .labels
            .get(&id)
            .cloned()
            .unwrap_or_else(|| id.clone());
        let members = scanned
            .members_for(&id)
            .into_iter()
            .map(|entry| entry.value.clone())
            .collect::<Vec<_>>();
        let geometry = layout.nodes.get(&id).map(|node| crate::view::ItemGeometry {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        });
        let span = scanned.decl_lines.get(&id).map(|range| {
            SourceSpan::new(range.start, range.end, line_number_at(source, range.start))
        });
        classes.push(ClassItem {
            key: id.clone(),
            id: id.clone(),
            label,
            annotation: scanned.annotations.get(&id).cloned(),
            members,
            span,
            geometry,
        });
    }
    let relations = scanned
        .relations
        .iter()
        .enumerate()
        .map(|(index, relation)| ClassRelationItem {
            key: format!("relation:{index}"),
            index,
            from: relation.from.clone(),
            to: relation.to.clone(),
            token: relation.token.clone(),
            label: relation.label.clone(),
            from_multiplicity: relation.from_multiplicity.clone(),
            to_multiplicity: relation.to_multiplicity.clone(),
            span: Some(SourceSpan::new(
                relation.line_range.start,
                relation.line_range.end,
                relation.line_index,
            )),
        })
        .collect();
    ClassView { classes, relations }
}

pub(crate) fn line_number_at(source: &str, byte: usize) -> usize {
    source[..byte.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("classdiagram") {
            continue;
        }
        let indent = line.indent();
        if !indent.is_empty() {
            return indent.to_string();
        }
    }
    "  ".to_string()
}

fn append_line(source: &str, text: &str) -> SourceEdit {
    let suffix = format!("{}{}", first_indent(source), text);
    if source.is_empty() {
        return SourceEdit {
            range: 0..0,
            replacement: format!("{}{}", "classDiagram\n", suffix),
        };
    }
    if source.ends_with('\n') {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{suffix}{newline}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{suffix}"),
        }
    }
}

fn class_exists(scanned: &ClassScan, id: &str) -> bool {
    scanned.ids.iter().any(|existing| existing == id)
}

fn validate_id(id: &str) -> Result<(), EditorError> {
    if id.is_empty()
        || id
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '{' | '}' | ':'))
    {
        return Err(EditorError::invalid(
            "a class id must be a non-empty single word without braces or colons",
        ));
    }
    Ok(())
}

fn validate_label(label: &str) -> Result<(), EditorError> {
    scan::require_one_line(label, "a class label")
}

fn validate_member(member: &str) -> Result<(), EditorError> {
    scan::require_one_line(member, "a class member")
}

fn class_line_source(
    id: &str,
    label: &str,
    annotation: Option<&str>,
) -> Result<String, EditorError> {
    validate_id(id)?;
    validate_label(label)?;
    let head = if label == id {
        format!("class {id}")
    } else {
        let quoted = scan::double_quoted(label, "a class label")?;
        format!("class {quoted} as {id}")
    };
    let _ = annotation;
    Ok(head)
}

fn find_decl<'a>(scanned: &'a ClassScan, id: &str) -> Option<&'a Range<usize>> {
    scanned.decl_headers.get(id)
}

fn plan_block_insertion(source: &str, scanned: &ClassScan, id: &str, text: String) -> SourceEdit {
    if let Some((_open_line, close_line)) = scanned.decl_block_open.get(id) {
        if let Some(close_index) = close_line {
            let lines = scan::lines_with_spans(source);
            if let Some(line) = lines.iter().find(|line| line.index == *close_index) {
                let indent = if line.indent().is_empty() {
                    format!("{}  ", first_indent(source))
                } else {
                    line.indent().to_string()
                };
                return scan::insert_before_line(source, line, &[format!("{indent}{text}")]);
            }
        }
    }
    append_line(source, &format!("{id} : {text}"))
}

fn first_existing_annotation<'a>(scanned: &'a ClassScan, id: &str) -> Option<&'a MemberEntry> {
    scanned
        .members
        .iter()
        .find(|entry| entry.class_id == id && entry.is_annotation)
}

fn annotation_inner(source: &str, entry: &MemberEntry) -> Option<Range<usize>> {
    let text = source.get(entry.value_range.clone())?;
    let open = text.find("<<")?;
    let close = text.rfind(">>")?;
    if close <= open + 2 {
        return None;
    }
    Some(entry.value_range.start + open + 2..entry.value_range.start + close)
}

fn plan_delete_member(source: &str, entry: &MemberEntry) -> Vec<SourceEdit> {
    if !entry.inline {
        vec![SourceEdit {
            range: entry.line_range.clone(),
            replacement: String::new(),
        }]
    } else {
        // Inline body: remove the segment and one adjacent `;`.
        let range = entry.value_range.clone();
        let before = source.get(..range.start).unwrap_or("");
        let after = source.get(range.end..).unwrap_or("");
        let mut start = range.start;
        let mut end = range.end;
        if after.trim_start().starts_with(';') {
            let offset = after.len() - after.trim_start().len();
            end = end + offset + 1;
        } else if before.trim_end().ends_with(';') {
            let offset = before.len() - before.trim_end().len();
            start = start.saturating_sub(offset + 1);
        }
        vec![SourceEdit {
            range: start..end,
            replacement: String::new(),
        }]
    }
}

fn plan_member_replacement(_source: &str, entry: &MemberEntry, new_value: &str) -> SourceEdit {
    SourceEdit {
        range: entry.value_range.clone(),
        replacement: new_value.to_string(),
    }
}

fn find_class_members(scanned: &ClassScan, id: &str) -> Vec<MemberEntry> {
    scanned
        .members
        .iter()
        .filter(|entry| entry.class_id == id && !entry.is_annotation)
        .cloned()
        .collect()
}

fn validate_annotation(annotation: &str) -> Result<String, EditorError> {
    let trimmed = annotation.trim();
    let cleaned = trimmed
        .strip_prefix("<<")
        .and_then(|rest| rest.strip_suffix(">>"))
        .unwrap_or(trimmed)
        .trim();
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    scan::require_one_line(cleaned, "a class annotation")?;
    if cleaned.contains("<<") || cleaned.contains(">>") {
        return Err(EditorError::invalid(
            "a class annotation cannot contain '<<' or '>>'",
        ));
    }
    Ok(cleaned.to_string())
}

pub(crate) fn apply(
    before: &Diagram,
    class_edit: &ClassEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Class {
        return Err(EditorError::unsupported(format!(
            "{} is not a class diagram edit",
            describe(class_edit)
        )));
    }
    let scanned = scan(source);
    match class_edit {
        ClassEdit::AddClass { id, label } => {
            validate_id(id)?;
            validate_label(label)?;
            if class_exists(&scanned, id) {
                return Err(EditorError::invalid(format!("class '{id}' already exists")));
            }
            let line = class_line_source(id, label, None)?;
            let source_edit = append_line(source, &line);
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let details = after.details();
                    let DiagramDetails::Class(view) = details else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let class = view
                        .classes
                        .iter()
                        .find(|c| c.id == *id)
                        .ok_or_else(|| EditorError::invalid("the new class did not appear"))?;
                    if &class.label != label {
                        return Err(EditorError::invalid(format!(
                            "class '{id}' label did not become '{label}'"
                        )));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::DeleteClass { id } => {
            validate_id(id)?;
            if !class_exists(&scanned, id) {
                return Err(EditorError::not_found(format!(
                    "class '{id}' was not found"
                )));
            }
            let mut edits: Vec<SourceEdit> = Vec::new();
            if let Some(line_range) = scanned.decl_lines.get(id) {
                edits.push(SourceEdit {
                    range: line_range.clone(),
                    replacement: String::new(),
                });
            }
            for entry in &scanned.members {
                if entry.class_id == *id && !entry.inline {
                    edits.push(SourceEdit {
                        range: entry.line_range.clone(),
                        replacement: String::new(),
                    });
                }
            }
            // Inline members disappear with the declaration line above.
            for relation in &scanned.relations {
                if relation.from == *id || relation.to == *id {
                    edits.push(SourceEdit {
                        range: relation.line_range.clone(),
                        replacement: String::new(),
                    });
                }
            }
            // Deduplicate line deletions (declaration may also be referenced).
            edits.sort_by_key(|edit| edit.range.start);
            edits.dedup_by(|a, b| a.range == b.range);
            if edits.is_empty() {
                return Err(EditorError::unsupported(format!(
                    "class '{id}' is only referenced implicitly and has no source statement to delete"
                )));
            }
            finish_edit(source, edits, describe(class_edit), |after, _| {
                let DiagramDetails::Class(view) = after.details() else {
                    return Err(EditorError::internal("class view missing after edit"));
                };
                if view.classes.iter().any(|c| c.id == *id) {
                    return Err(EditorError::invalid("the deleted class is still present"));
                }
                if view.relations.iter().any(|r| r.from == *id || r.to == *id) {
                    return Err(EditorError::invalid(
                        "a relation touching the deleted class is still present",
                    ));
                }
                Ok(())
            })
        }
        ClassEdit::RenameClassLabel { id, label } => {
            validate_id(id)?;
            validate_label(label)?;
            if !class_exists(&scanned, id) {
                return Err(EditorError::not_found(format!(
                    "class '{id}' was not found"
                )));
            }
            let declaration = class_line_source(id, label, None)?;
            let header_text = declaration
                .strip_prefix("class ")
                .unwrap_or(&declaration)
                .to_string();
            let edits = if let Some(header) = find_decl(&scanned, id) {
                vec![SourceEdit {
                    range: header.clone(),
                    replacement: header_text,
                }]
            } else {
                vec![append_line(source, &declaration)]
            };
            finish_edit(source, edits, describe(class_edit), |after, _| {
                let DiagramDetails::Class(view) = after.details() else {
                    return Err(EditorError::internal("class view missing after edit"));
                };
                let class = view
                    .classes
                    .iter()
                    .find(|c| c.id == *id)
                    .ok_or_else(|| EditorError::invalid("the renamed class disappeared"))?;
                if &class.label != label {
                    return Err(EditorError::invalid(format!(
                        "class '{id}' label did not change to '{label}'"
                    )));
                }
                Ok(())
            })
        }
        ClassEdit::SetClassAnnotation { id, annotation } => {
            validate_id(id)?;
            if !class_exists(&scanned, id) {
                return Err(EditorError::not_found(format!(
                    "class '{id}' was not found"
                )));
            }
            let cleaned = validate_annotation(annotation)?;
            let existing = first_existing_annotation(&scanned, id);
            let edits = if cleaned.is_empty() {
                match existing {
                    Some(entry) => plan_delete_member(source, entry),
                    None => {
                        return Err(EditorError::invalid(format!(
                            "class '{id}' has no annotation to remove"
                        )));
                    }
                }
            } else {
                let replacement = format!("<<{cleaned}>>");
                match existing {
                    Some(entry) => {
                        if let Some(inner) = annotation_inner(source, entry) {
                            vec![SourceEdit {
                                range: inner.start..inner.end.max(inner.start),
                                replacement: if inner.start == inner.end {
                                    replacement
                                } else {
                                    cleaned.clone()
                                },
                            }]
                        } else {
                            vec![plan_member_replacement(source, entry, &replacement)]
                        }
                    }
                    None => vec![plan_block_insertion(
                        source,
                        &scanned,
                        id,
                        format!("<<{cleaned}>>"),
                    )],
                }
            };
            finish_edit(source, edits, describe(class_edit), |after, _| {
                let DiagramDetails::Class(view) = after.details() else {
                    return Err(EditorError::internal("class view missing after edit"));
                };
                let class = view
                    .classes
                    .iter()
                    .find(|c| c.id == *id)
                    .ok_or_else(|| EditorError::invalid("the class disappeared"))?;
                if cleaned.is_empty() {
                    if class.annotation.is_some() {
                        return Err(EditorError::invalid("the annotation was not removed"));
                    }
                } else if class.annotation.as_deref() != Some(cleaned.as_str()) {
                    return Err(EditorError::invalid("the annotation did not change"));
                }
                Ok(())
            })
        }
        ClassEdit::AddMember { class, member, .. } => {
            validate_id(class)?;
            validate_member(member)?;
            if !class_exists(&scanned, class) {
                return Err(EditorError::not_found(format!(
                    "class '{class}' was not found"
                )));
            }
            let trimmed = member.trim();
            let source_edit = plan_block_insertion(source, &scanned, class, trimmed.to_string());
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let found = view
                        .classes
                        .iter()
                        .find(|c| c.id == *class)
                        .ok_or_else(|| EditorError::invalid("the class disappeared"))?;
                    if !found.members.iter().any(|m| m.trim() == trimmed) {
                        return Err(EditorError::invalid(format!(
                            "member '{trimmed}' did not appear in class '{class}'"
                        )));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::EditMember {
            class,
            index,
            member,
        } => {
            validate_id(class)?;
            validate_member(member)?;
            let members = find_class_members(&scanned, class);
            let entry = members.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("class '{class}' has no member at index {index}"))
            })?;
            let trimmed = member.trim();
            let source_edit = plan_member_replacement(source, entry, trimmed);
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let found = view
                        .classes
                        .iter()
                        .find(|c| c.id == *class)
                        .ok_or_else(|| EditorError::invalid("the class disappeared"))?;
                    if found.members.get(*index).map(|m| m.trim()) != Some(trimmed) {
                        return Err(EditorError::invalid("the member did not change"));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::DeleteMember { class, index } => {
            validate_id(class)?;
            let members = find_class_members(&scanned, class);
            let entry = members.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("class '{class}' has no member at index {index}"))
            })?;
            let edits = plan_delete_member(source, entry);
            finish_edit(source, edits, describe(class_edit), |after, _| {
                let DiagramDetails::Class(view) = after.details() else {
                    return Err(EditorError::internal("class view missing after edit"));
                };
                let found = view
                    .classes
                    .iter()
                    .find(|c| c.id == *class)
                    .ok_or_else(|| EditorError::invalid("the class disappeared"))?;
                if found.members.len() != members.len() - 1 {
                    return Err(EditorError::invalid(
                        "deleting the member changed the wrong number of members",
                    ));
                }
                Ok(())
            })
        }
        ClassEdit::AddRelation {
            from,
            to,
            kind,
            label,
            from_multiplicity,
            to_multiplicity,
        } => {
            validate_id(from)?;
            validate_id(to)?;
            if !class_exists(&scanned, from) {
                return Err(EditorError::not_found(format!(
                    "class '{from}' was not found"
                )));
            }
            if !class_exists(&scanned, to) {
                return Err(EditorError::not_found(format!(
                    "class '{to}' was not found"
                )));
            }
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a relation label")?;
            }
            if let Some(mult) = from_multiplicity {
                scan::require_single_line_if_present(mult, "a relation multiplicity")?;
            }
            if let Some(mult) = to_multiplicity {
                scan::require_single_line_if_present(mult, "a relation multiplicity")?;
            }
            let expected_label = label.clone();
            let expected_from_mult = from_multiplicity.clone();
            let expected_to_mult = to_multiplicity.clone();
            let mut text = String::new();
            text.push_str(from);
            if let Some(mult) = from_multiplicity {
                let quoted = scan::double_quoted(mult, "a relation multiplicity")?;
                text.push_str(&format!(" {quoted}"));
            }
            text.push(' ');
            text.push_str(kind.token());
            text.push(' ');
            if let Some(mult) = to_multiplicity {
                let quoted = scan::double_quoted(mult, "a relation multiplicity")?;
                text.push_str(&format!("{quoted} "));
            }
            text.push_str(to);
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a relation label")?;
                text.push_str(&format!(" : {label}"));
            }
            let source_edit = append_line(source, &text);
            let relation_index = scanned.relations.len();
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                move |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let relation = view
                        .relations
                        .get(relation_index)
                        .ok_or_else(|| EditorError::invalid("the new relation did not appear"))?;
                    if relation.from != *from || relation.to != *to {
                        return Err(EditorError::invalid("the relation endpoints are wrong"));
                    }
                    if relation.label != expected_label
                        || relation.from_multiplicity != expected_from_mult
                        || relation.to_multiplicity != expected_to_mult
                    {
                        return Err(EditorError::invalid(
                            "the relation label or multiplicity did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::DeleteRelation { index } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            let source_edit = SourceEdit {
                range: relation.line_range.clone(),
                replacement: String::new(),
            };
            let before_count = scanned.relations.len();
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    if view.relations.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the relation changed the wrong number of relations",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::SetRelationLabel { index, label } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a relation label")?;
            }
            let source_edit = match (&relation.label_range, label) {
                (Some(range), Some(label)) => SourceEdit {
                    range: range.clone(),
                    replacement: label.clone(),
                },
                (Some(range), None) => {
                    // Remove the `:` and its value, plus preceding spaces.
                    let before = source.get(..range.start).unwrap_or("");
                    let trim = before.len() - before.trim_end().len();
                    let mut start = range.start.saturating_sub(trim);
                    let before_trimmed = source.get(..start).unwrap_or("").trim_end();
                    if before_trimmed.ends_with(':') {
                        start = before_trimmed.len() - 1;
                        while start > 0 {
                            let prev = source.as_bytes()[start - 1];
                            if prev == b' ' || prev == b'\t' {
                                start -= 1;
                            } else {
                                break;
                            }
                        }
                    }
                    SourceEdit {
                        range: start..range.end,
                        replacement: String::new(),
                    }
                }
                (None, Some(label)) => {
                    let end = relation.line_range.end;
                    SourceEdit {
                        range: end..end,
                        replacement: format!(" : {label}"),
                    }
                }
                (None, None) => {
                    return Err(EditorError::invalid("the relation has no label to remove"));
                }
            };
            let expected = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let relation = view
                        .relations
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the relation disappeared"))?;
                    if relation.label != expected {
                        return Err(EditorError::invalid("the relation label did not change"));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::SetRelationKind { index, kind } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            let source_edit = SourceEdit {
                range: relation.token_range.clone(),
                replacement: kind.token().to_string(),
            };
            let expected = kind.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(class_edit),
                |after, _| {
                    let DiagramDetails::Class(view) = after.details() else {
                        return Err(EditorError::internal("class view missing after edit"));
                    };
                    let relation = view
                        .relations
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the relation disappeared"))?;
                    if ClassRelationKind::from_token(&relation.token) != Some(expected.clone()) {
                        return Err(EditorError::invalid("the relation kind did not change"));
                    }
                    Ok(())
                },
            )
        }
        ClassEdit::SetRelationMultiplicity { index, from, to } => {
            let relation = scanned
                .relations
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("relation {index} was not found")))?;
            if let Some(text) = from {
                scan::require_single_line_if_present(text, "a relation multiplicity")?;
            }
            if let Some(text) = to {
                scan::require_single_line_if_present(text, "a relation multiplicity")?;
            }
            let mut edits = Vec::new();
            plan_multiplicity_edit(
                source,
                &mut edits,
                &relation.left_range,
                relation.from_mult_range.as_ref(),
                from.as_deref(),
            )?;
            plan_multiplicity_edit(
                source,
                &mut edits,
                &relation.right_range,
                relation.to_mult_range.as_ref(),
                to.as_deref(),
            )?;
            let expected_from = from.clone();
            let expected_to = to.clone();
            finish_edit(source, edits, describe(class_edit), |after, _| {
                let DiagramDetails::Class(view) = after.details() else {
                    return Err(EditorError::internal("class view missing after edit"));
                };
                let relation = view
                    .relations
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the relation disappeared"))?;
                if relation.from_multiplicity != expected_from
                    || relation.to_multiplicity != expected_to
                {
                    return Err(EditorError::invalid("the multiplicity did not change"));
                }
                Ok(())
            })
        }
        ClassEdit::SetDirection { direction } => {
            super::apply_set_direction(before, *direction, source)
        }
    }
}

fn plan_multiplicity_edit(
    source: &str,
    edits: &mut Vec<SourceEdit>,
    entity_range: &Range<usize>,
    existing: Option<&Range<usize>>,
    value: Option<&str>,
) -> Result<(), EditorError> {
    match (existing, value) {
        (Some(range), Some(value)) => {
            let quoted = scan::double_quoted(value, "a relation multiplicity")?;
            edits.push(SourceEdit {
                range: range.clone(),
                replacement: quoted,
            });
        }
        (Some(range), None) => {
            let mut start = range.start;
            let before = source.get(..start).unwrap_or("");
            if before.ends_with(' ') || before.ends_with('\t') {
                start -= 1;
            }
            edits.push(SourceEdit {
                range: start..range.end,
                replacement: String::new(),
            });
        }
        (None, Some(value)) => {
            let quoted = scan::double_quoted(value, "a relation multiplicity")?;
            let pos = if entity_range.end < source.len() {
                entity_range.end
            } else {
                entity_range.end
            };
            edits.push(SourceEdit {
                range: pos..pos,
                replacement: format!(" {quoted}"),
            });
        }
        (None, None) => {}
    }
    Ok(())
}

pub(crate) fn apply_generic(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { id, label, shape } => {
            if *shape != mermaid_rs_renderer::NodeShape::Rectangle {
                return Err(EditorError::unsupported(
                    "class diagrams have no node shapes; a class is added with its label",
                ));
            }
            apply(
                before,
                &ClassEdit::AddClass {
                    id: id.clone(),
                    label: label.clone(),
                },
                source,
            )
        }
        Edit::DeleteNode { id } => {
            apply(before, &ClassEdit::DeleteClass { id: id.clone() }, source)
        }
        Edit::RenameNode { id, label } => apply(
            before,
            &ClassEdit::RenameClassLabel {
                id: id.clone(),
                label: label.clone(),
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "class diagrams do not have node shapes; edit members and annotations instead",
        )),
        Edit::AddEdge { from, to, label } => apply(
            before,
            &ClassEdit::AddRelation {
                from: from.clone(),
                to: to.clone(),
                kind: ClassRelationKind::Association,
                label: label.clone(),
                from_multiplicity: None,
                to_multiplicity: None,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Class(view) = before.details() else {
                return Err(EditorError::internal("class view missing"));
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
                &ClassEdit::DeleteRelation {
                    index: relation.index,
                },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let DiagramDetails::Class(view) = before.details() else {
                return Err(EditorError::internal("class view missing"));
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
                &ClassEdit::SetRelationLabel {
                    index: relation.index,
                    label: label.clone(),
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for class diagrams",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Class(view) = diagram.details() else {
        return None;
    };
    if let Some(class) = view.classes.iter().find(|c| c.key == key || c.id == key) {
        return Some(FormSpec {
            target: class.key.clone(),
            title: format!("Class {}", class.id),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: class.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "annotation".to_string(),
                    label: "Annotation".to_string(),
                    value: class.annotation.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(relation) = view.relations.iter().find(|r| r.key == key) {
        let kinds = [
            "Inheritance",
            "Composition",
            "Aggregation",
            "Association",
            "Dependency",
            "Realization",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        return Some(FormSpec {
            target: relation.key.clone(),
            title: format!("Relation {} -> {}", relation.from, relation.to),
            fields: vec![
                FieldSpec {
                    key: "kind".to_string(),
                    label: "Kind".to_string(),
                    value: kind_label(&relation.token),
                    kind: FieldKind::Choice(kinds),
                    required: true,
                },
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: relation.label.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "from_multiplicity".to_string(),
                    label: "From multiplicity".to_string(),
                    value: relation.from_multiplicity.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "to_multiplicity".to_string(),
                    label: "To multiplicity".to_string(),
                    value: relation.to_multiplicity.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

fn kind_label(token: &str) -> String {
    format!(
        "{:?}",
        ClassRelationKind::from_token(token).unwrap_or(ClassRelationKind::Association)
    )
}

pub(crate) fn form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Class(view) = diagram.details() else {
        return Err(EditorError::internal("class view missing"));
    };
    if let Some(class) = view.classes.iter().find(|c| c.key == key || c.id == key) {
        let label = form_value(values, "label")?;
        let annotation = optional_form_value(values, "annotation").unwrap_or_default();
        if class.annotation.clone().unwrap_or_default() != annotation {
            return Ok(Edit::Kind(KindEdit::Class(ClassEdit::SetClassAnnotation {
                id: class.id.clone(),
                annotation,
            })));
        }
        return Ok(Edit::Kind(KindEdit::Class(ClassEdit::RenameClassLabel {
            id: class.id.clone(),
            label,
        })));
    }
    if let Some(relation) = view.relations.iter().find(|r| r.key == key) {
        let kind_text =
            optional_form_value(values, "kind").unwrap_or_else(|| kind_label(&relation.token));
        let kind = match kind_text.trim() {
            "Inheritance" | "inheritance" | "<|--" => ClassRelationKind::Inheritance,
            "Composition" | "composition" | "*--" => ClassRelationKind::Composition,
            "Aggregation" | "aggregation" | "o--" => ClassRelationKind::Aggregation,
            "Association" | "association" | "--" => ClassRelationKind::Association,
            "Dependency" | "dependency" | "..>" => ClassRelationKind::Dependency,
            "Realization" | "realization" | "<|.." => ClassRelationKind::Realization,
            other => {
                return Err(EditorError::invalid(format!(
                    "unknown class relation kind '{other}'"
                )));
            }
        };
        let label = optional_form_value(values, "label").filter(|value| !value.is_empty());
        let from_mult =
            optional_form_value(values, "from_multiplicity").filter(|value| !value.is_empty());
        let to_mult =
            optional_form_value(values, "to_multiplicity").filter(|value| !value.is_empty());
        let label_changed = relation.label != label;
        let kind_changed = ClassRelationKind::from_token(&relation.token) != Some(kind.clone());
        let mult_changed =
            relation.from_multiplicity != from_mult || relation.to_multiplicity != to_mult;
        if kind_changed {
            return Ok(Edit::Kind(KindEdit::Class(ClassEdit::SetRelationKind {
                index: relation.index,
                kind,
            })));
        }
        if mult_changed {
            return Ok(Edit::Kind(KindEdit::Class(
                ClassEdit::SetRelationMultiplicity {
                    index: relation.index,
                    from: from_mult,
                    to: to_mult,
                },
            )));
        }
        if label_changed {
            return Ok(Edit::Kind(KindEdit::Class(ClassEdit::SetRelationLabel {
                index: relation.index,
                label,
            })));
        }
        return Err(EditorError::invalid("the relation did not change"));
    }
    Err(EditorError::not_found(format!(
        "class selection '{key}' was not found"
    )))
}
