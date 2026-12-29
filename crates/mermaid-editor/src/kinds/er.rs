//! Mermaid ER diagram scanner and edits.

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, ErAttribute, ErEntityItem, ErRelationshipItem, ErView, FieldKind, FieldSpec,
    FormSpec, SourceSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErCardinality {
    One,
    ZeroOrOne,
    OneOrMany,
    ZeroOrMany,
}

impl ErCardinality {
    pub fn token(self) -> &'static str {
        match self {
            ErCardinality::One => "||",
            ErCardinality::ZeroOrOne => "o|",
            ErCardinality::OneOrMany => "|{",
            ErCardinality::ZeroOrMany => "o{",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim() {
            "||" | "|" => Some(ErCardinality::One),
            "o|" | "|o" | "o" => Some(ErCardinality::ZeroOrOne),
            "|{" | "}|" | "{" => Some(ErCardinality::OneOrMany),
            "o{" | "}o" | "}" => Some(ErCardinality::ZeroOrMany),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErEdit {
    AddEntity {
        name: String,
    },
    DeleteEntity {
        name: String,
    },
    RenameEntity {
        old: String,
        new: String,
    },
    AddAttribute {
        entity: String,
        attr_type: String,
        name: String,
        keys: Vec<String>,
        comment: Option<String>,
    },
    EditAttribute {
        entity: String,
        index: usize,
        attr_type: String,
        name: String,
        keys: Vec<String>,
        comment: Option<String>,
    },
    DeleteAttribute {
        entity: String,
        index: usize,
    },
    AddRelationship {
        left: String,
        right: String,
        left_cardinality: ErCardinality,
        right_cardinality: ErCardinality,
        identifying: bool,
        label: Option<String>,
    },
    DeleteRelationship {
        index: usize,
    },
    EditRelationship {
        index: usize,
        left: Option<String>,
        right: Option<String>,
        left_cardinality: Option<ErCardinality>,
        right_cardinality: Option<ErCardinality>,
        identifying: Option<bool>,
        label: Option<Option<String>>,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
}

pub fn describe(edit: &ErEdit) -> String {
    match edit {
        ErEdit::AddEntity { name } => format!("add entity {name}"),
        ErEdit::DeleteEntity { name } => format!("delete entity {name}"),
        ErEdit::RenameEntity { old, new } => format!("rename entity {old} to {new}"),
        ErEdit::AddAttribute { entity, name, .. } => {
            format!("add attribute {name} to entity {entity}")
        }
        ErEdit::EditAttribute { entity, index, .. } => {
            format!("edit attribute {index} of entity {entity}")
        }
        ErEdit::DeleteAttribute { entity, index } => {
            format!("delete attribute {index} of entity {entity}")
        }
        ErEdit::AddRelationship { left, right, .. } => {
            format!("add relationship {left} -> {right}")
        }
        ErEdit::DeleteRelationship { index } => format!("delete relationship {index}"),
        ErEdit::EditRelationship { index, .. } => format!("edit relationship {index}"),
        ErEdit::SetDirection { direction } => format!("set direction {direction:?}"),
    }
}

#[derive(Debug, Clone)]
struct AttrScan {
    line_range: Range<usize>,
    content_range: Range<usize>,
    raw: String,
    attr_type: String,
    name: String,
    keys: Vec<String>,
    comment: Option<String>,
}

#[derive(Debug, Clone)]
struct EntityScan {
    name: String,
    name_range: Option<Range<usize>>,
    decl_line: Option<LineSpan>,
    block_open_line: Option<usize>,
    block_close_line: Option<usize>,
    inline_block: bool,
    attributes: Vec<AttrScan>,
}

#[derive(Debug, Clone, Copy)]
struct LineSpan {
    index: usize,
    start: usize,
    end: usize,
    full_end: usize,
    content_start: usize,
    content_end: usize,
}

#[derive(Debug, Clone)]
struct RelationScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    left: String,
    right: String,
    left_range: Range<usize>,
    right_range: Range<usize>,
    sep_range: Range<usize>,
    left_card_range: Option<Range<usize>>,
    right_card_range: Option<Range<usize>>,
    left_card_token: Option<String>,
    right_card_token: Option<String>,
    identifying: bool,
    label: Option<String>,
    label_range: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
struct ErScan {
    entities: Vec<EntityScan>,
    relations: Vec<RelationScan>,
}

fn effective<'a>(source_line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(source_line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), source_line.start)
}

fn statement_span(line: &Line<'_>) -> (Range<usize>, String) {
    let (effective, base) = effective(line);
    let trimmed = effective.trim();
    if trimmed.is_empty() {
        return (base..base, String::new());
    }
    let lead = effective.len() - effective.trim_start().len();
    (
        base + lead..base + lead + trimmed.len(),
        trimmed.to_string(),
    )
}

fn line_span(line: &Line<'_>) -> LineSpan {
    let (range, _) = statement_span(line);
    LineSpan {
        index: line.index,
        start: line.start,
        end: line.end,
        full_end: line.full_end,
        content_start: range.start,
        content_end: range.end,
    }
}

fn scan(source: &str) -> ErScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut entities: Vec<EntityScan> = Vec::new();
    let mut relations: Vec<RelationScan> = Vec::new();
    let mut open: Option<usize> = None;
    let mut skip_header = true;

    for line in &lines {
        let lower = line.trimmed().to_ascii_lowercase();
        if skip_header && lower.starts_with("erdiagram") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        let (effective_text, base) = effective(line);
        let trimmed = effective_text.trim();
        let trim_base = base + (effective_text.len() - effective_text.trim_start().len());
        if trimmed.is_empty() {
            continue;
        }
        if let Some(active) = open {
            if let Some(close_rel) = effective_text.find('}') {
                let fragment = effective_text[..close_rel].trim();
                if !fragment.is_empty() {
                    let frag_start = base + effective_text[..close_rel].find(fragment).unwrap_or(0);
                    let content_range = frag_start..frag_start + fragment.len();
                    let parsed = parse_attribute(fragment);
                    entities[active].attributes.push(AttrScan {
                        line_range: line.start..line.full_end,
                        content_range,
                        raw: fragment.to_string(),
                        attr_type: parsed.attr_type,
                        name: parsed.name,
                        keys: parsed.keys,
                        comment: parsed.comment,
                    });
                }
                entities[active].block_close_line = Some(line.index);
                open = None;
            } else {
                let content_range = base + (effective_text.len() - trimmed.len())
                    ..base + (effective_text.len() - trimmed.len()) + trimmed.len();
                let parsed = parse_attribute(trimmed);
                entities[active].attributes.push(AttrScan {
                    line_range: line.start..line.full_end,
                    content_range,
                    raw: trimmed.to_string(),
                    attr_type: parsed.attr_type,
                    name: parsed.name,
                    keys: parsed.keys,
                    comment: parsed.comment,
                });
            }
            continue;
        }
        if lower.starts_with("direction ") || lower.starts_with("erdiagram") {
            continue;
        }
        if lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("click ")
            || lower.starts_with("acc")
            || lower.starts_with("note ")
        {
            continue;
        }
        if let Some(relation) = parse_relation(line, trimmed, trim_base) {
            ensure_entity(&mut entities, &relation.left, None);
            ensure_entity(&mut entities, &relation.right, None);
            relations.push(relation);
            continue;
        }
        if let Some(open_rel) = effective_text.find('{') {
            let name = scan::unquote(effective_text[..open_rel].trim()).to_string();
            if name.is_empty() {
                continue;
            }
            let tail = &effective_text[open_rel + 1..];
            let content_start = base + effective_text[..open_rel].len()
                - effective_text[..open_rel].trim_start().len();
            let name_range = content_start..content_start + name.len();
            let idx = ensure_entity(&mut entities, &name, Some(line_span(line)));
            entities[idx].name_range = Some(name_range);
            if let Some(close_rel) = tail.find('}') {
                let fragment = tail[..close_rel].trim();
                if !fragment.is_empty() {
                    let frag_start =
                        base + open_rel + 1 + tail[..close_rel].find(fragment).unwrap_or(0);
                    let parsed = parse_attribute(fragment);
                    entities[idx].attributes.push(AttrScan {
                        line_range: line.start..line.full_end,
                        content_range: frag_start..frag_start + fragment.len(),
                        raw: fragment.to_string(),
                        attr_type: parsed.attr_type,
                        name: parsed.name,
                        keys: parsed.keys,
                        comment: parsed.comment,
                    });
                }
                entities[idx].block_close_line = Some(line.index);
                entities[idx].inline_block = true;
            } else {
                entities[idx].block_open_line = Some(line.index);
                open = Some(idx);
            }
            continue;
        }
        let name = scan::unquote(trimmed).to_string();
        if name.is_empty() {
            continue;
        }
        let line_span_value = line_span(line);
        let (range, _) = statement_span(line);
        let idx = ensure_entity(&mut entities, &name, Some(line_span_value));
        entities[idx].name_range = Some(range);
    }
    ErScan {
        entities,
        relations,
    }
}

fn ensure_entity(entities: &mut Vec<EntityScan>, name: &str, decl: Option<LineSpan>) -> usize {
    if let Some(idx) = entities.iter().position(|entity| entity.name == name) {
        if decl.is_some() && entities[idx].decl_line.is_none() {
            entities[idx].decl_line = decl;
        }
        return idx;
    }
    entities.push(EntityScan {
        name: name.to_string(),
        name_range: None,
        decl_line: decl,
        block_open_line: None,
        block_close_line: None,
        inline_block: false,
        attributes: Vec::new(),
    });
    entities.len() - 1
}

fn split_card_left(text: &str) -> (&str, Option<&str>, usize) {
    let trimmed = text.trim();
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    if chars.len() >= 2 {
        let last_two_start = chars[chars.len() - 2].0;
        let last_two = &trimmed[last_two_start..];
        if last_two.chars().count() == 2
            && last_two
                .chars()
                .all(|ch| matches!(ch, '|' | 'o' | '{' | '}'))
        {
            let entity = trimmed[..last_two_start].trim_end();
            return (entity, Some(last_two), last_two_start);
        }
    }
    if let Some(&(idx, ch)) = chars.last() {
        if matches!(ch, '|' | 'o' | '{' | '}') {
            let entity = trimmed[..idx].trim_end();
            return (entity, Some(&trimmed[idx..]), idx);
        }
    }
    (trimmed, None, trimmed.len())
}

fn split_card_right(text: &str) -> (&str, Option<&str>, usize) {
    let trimmed = text.trim_start();
    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    if chars.len() >= 2 {
        let first_two_end = chars[1].0 + chars[1].1.len_utf8();
        let first_two = &trimmed[..first_two_end];
        if first_two
            .chars()
            .all(|ch| matches!(ch, '|' | 'o' | '{' | '}'))
            && first_two.chars().count() == 2
        {
            let rest = trimmed[first_two.len()..].trim_start();
            return (rest, Some(first_two), 0);
        }
    }
    if let Some(&(_, ch)) = chars.first() {
        if matches!(ch, '|' | 'o' | '{' | '}') {
            let rest = trimmed[ch.len_utf8()..].trim_start();
            return (rest, Some(&trimmed[..ch.len_utf8()]), 0);
        }
    }
    (trimmed, None, 0)
}

fn parse_relation(line: &Line<'_>, trimmed: &str, base: usize) -> Option<RelationScan> {
    let (relation_part_raw, label_raw, colon_pos) = match trimmed.find(':') {
        Some(colon) => {
            let label_part = trimmed[colon + 1..].trim();
            (
                trimmed[..colon].trim_end(),
                if label_part.is_empty() {
                    None
                } else {
                    Some(label_part.to_string())
                },
                Some(colon),
            )
        }
        None => (trimmed, None, None),
    };
    let relation_lead = trimmed.len() - trimmed.trim_start().len();
    let relation_base = base + relation_lead;
    let relation_part = relation_part_raw.trim_start();
    let relation_offset = relation_part_raw.len() - relation_part.trim_start().len();
    let relation_start = relation_base + relation_offset;
    let (sep_pos, identifying) = if let Some(idx) = relation_part.find("--") {
        (idx, true)
    } else if let Some(idx) = relation_part.find("..") {
        (idx, false)
    } else {
        return None;
    };
    let left_part = &relation_part[..sep_pos];
    let right_part = &relation_part[sep_pos + 2..];
    if left_part.trim().is_empty() || right_part.trim().is_empty() {
        return None;
    }
    let left_lead = left_part.len() - left_part.trim_start().len();
    let left_trim = left_part.trim();
    let (left_entity_raw, left_card, left_card_off) = split_card_left(left_trim);
    let left_entity = scan::unquote(left_entity_raw.trim());
    if left_entity.is_empty() {
        return None;
    }
    let left_abs = relation_start + left_lead;
    let entity_lead = left_trim.len() - left_trim.trim_start().len();
    let (left_entity_quote, _) = if left_entity_raw.trim().starts_with('"') {
        (1usize, 0usize)
    } else {
        (0usize, 0usize)
    };
    let left_range = left_abs + entity_lead + left_entity_quote
        ..left_abs + entity_lead + left_entity_quote + left_entity.len();
    let left_card_range = left_card.map(|token| {
        let start = left_abs + left_card_off;
        start..start + token.len()
    });
    let right_lead = right_part.len() - right_part.trim_start().len();
    let right_trim = right_part.trim();
    let (right_entity_raw, right_card, right_card_off) = split_card_right(right_trim);
    let right_entity = scan::unquote(right_entity_raw.trim());
    if right_entity.is_empty() {
        return None;
    }
    let sep_start = relation_start + sep_pos;
    let sep_range = sep_start..sep_start + 2;
    let right_abs = sep_start + 2 + right_lead;
    let right_lead_trim = right_trim.len() - right_trim.trim_start().len();
    let right_card_range = right_card.map(|token| {
        let start = right_abs + right_card_off;
        start..start + token.len()
    });
    let right_entity_raw_start = right_trim
        .find(right_entity_raw)
        .map(|offset| right_abs + offset)
        .unwrap_or(right_abs + right_lead_trim);
    let quote_len = if right_entity_raw.starts_with('"') {
        1
    } else {
        0
    };
    let right_range =
        right_entity_raw_start + quote_len..right_entity_raw_start + quote_len + right_entity.len();
    let label_range = colon_pos.map(|colon| {
        let value = trimmed[colon + 1..].trim();
        let lead = trimmed[colon + 1..].len() - trimmed[colon + 1..].trim_start().len();
        let start = base + colon + 1 + lead;
        start..start + value.len()
    });
    let _ = (left_range.end, left_card_range.is_some());
    Some(RelationScan {
        line_index: line.index,
        line_range: line.start..line.full_end,
        content_range: base + (trimmed.len() - trimmed.trim_start().len())
            ..base + (trimmed.len() - trimmed.trim_start().len()) + trimmed.len(),
        left: left_entity.to_string(),
        right: right_entity.to_string(),
        left_range,
        right_range,
        sep_range,
        left_card_range,
        right_card_range,
        left_card_token: left_card.map(str::to_string),
        right_card_token: right_card.map(str::to_string),
        identifying,
        label: label_raw,
        label_range,
    })
}

#[derive(Debug, Clone, Default)]
struct ParsedAttr {
    attr_type: String,
    name: String,
    keys: Vec<String>,
    comment: Option<String>,
}

fn tokenize_attr(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            current.push(ch);
            continue;
        }
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn parse_attribute(text: &str) -> ParsedAttr {
    let mut tokens = tokenize_attr(text);
    if tokens.is_empty() {
        return ParsedAttr::default();
    }
    let mut comment = None;
    if let Some(last) = tokens.last().cloned() {
        if last.len() >= 2
            && ((last.starts_with('"') && last.ends_with('"'))
                || (last.starts_with('\'') && last.ends_with('\'')))
        {
            comment = Some(scan::unquote(&last).to_string());
            tokens.pop();
        }
    }
    if tokens.len() < 2 {
        return ParsedAttr {
            attr_type: tokens.first().cloned().unwrap_or_default(),
            name: String::new(),
            keys: Vec::new(),
            comment,
        };
    }
    let attr_type = tokens.remove(0);
    let name = tokens.remove(0);
    let mut keys = Vec::new();
    for token in tokens {
        for part in token.split(',') {
            let part = part.trim();
            if !part.is_empty() {
                keys.push(part.to_ascii_uppercase());
            }
        }
    }
    ParsedAttr {
        attr_type,
        name,
        keys,
        comment,
    }
}

fn attr_display_text(attr: &AttrScan) -> String {
    if !attr.attr_type.is_empty() && !attr.name.is_empty() {
        let mut text = format!("{} {}", attr.attr_type, attr.name);
        if !attr.keys.is_empty() {
            text.push(' ');
            text.push_str(&attr.keys.join(", "));
        }
        if let Some(comment) = &attr.comment {
            text.push_str(&format!(" \"{comment}\""));
        }
        text
    } else {
        attr.raw.clone()
    }
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> ErView {
    let scanned = scan(source);
    let mut entities = Vec::new();
    let mut seen = Vec::new();
    for entity in &scanned.entities {
        seen.push(entity.name.clone());
        entities.push(entity_view(source, entity, layout));
    }
    for name in graph.nodes.keys() {
        if !seen.iter().any(|existing| existing == name) {
            entities.push(ErEntityItem {
                key: name.clone(),
                name: name.clone(),
                attributes: Vec::new(),
                span: None,
                geometry: layout
                    .nodes
                    .get(name)
                    .map(|node| crate::view::ItemGeometry {
                        x: node.x,
                        y: node.y,
                        width: node.width,
                        height: node.height,
                    }),
            });
        }
    }
    let relationships = scanned
        .relations
        .iter()
        .enumerate()
        .map(|(index, relation)| ErRelationshipItem {
            key: format!("relationship:{index}"),
            index,
            left: relation.left.clone(),
            right: relation.right.clone(),
            left_cardinality: relation.left_card_token.clone().unwrap_or_default(),
            right_cardinality: relation.right_card_token.clone().unwrap_or_default(),
            identifying: relation.identifying,
            label: relation.label.clone(),
            span: Some(SourceSpan::new(
                relation.line_range.start,
                relation.line_range.end,
                relation.line_index,
            )),
        })
        .collect();
    ErView {
        entities,
        relationships,
    }
}

fn entity_view(
    source: &str,
    entity: &EntityScan,
    layout: &mermaid_rs_renderer::Layout,
) -> ErEntityItem {
    let attributes = entity
        .attributes
        .iter()
        .map(|attr| ErAttribute {
            attr_type: attr.attr_type.clone(),
            name: attr.name.clone(),
            keys: attr.keys.clone(),
            comment: attr.comment.clone(),
            raw: attr_display_text(attr),
        })
        .collect();
    let span = entity.decl_line.and_then(|decl| {
        let line = source
            .get(decl.content_start..decl.content_end)
            .unwrap_or("");
        let _ = line;
        Some(SourceSpan::new(
            decl.start,
            decl.end,
            line_number_at(source, decl.start),
        ))
    });
    ErEntityItem {
        key: entity.name.clone(),
        name: entity.name.clone(),
        attributes,
        span,
        geometry: layout
            .nodes
            .get(&entity.name)
            .map(|node| crate::view::ItemGeometry {
                x: node.x,
                y: node.y,
                width: node.width,
                height: node.height,
            }),
    }
}

fn line_number_at(source: &str, byte: usize) -> usize {
    source[..byte.min(source.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

fn validate_entity_name(name: &str) -> Result<(), EditorError> {
    scan::require_one_line(name, "an entity name")?;
    if name
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '{' | '}' | ':' | '"' | '\'' | ',' | '|'))
    {
        return Err(EditorError::invalid(
            "an entity name must be a single word without braces, colons, quotes or bars",
        ));
    }
    Ok(())
}

fn validate_attr_name(name: &str, what: &str) -> Result<(), EditorError> {
    scan::require_one_line(name, what)?;
    if name
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || ch == ':')
    {
        return Err(EditorError::invalid(format!(
            "{what} must be a single word without whitespace or colons"
        )));
    }
    Ok(())
}

fn validate_keys(keys: &[String]) -> Result<Vec<String>, EditorError> {
    let mut out = Vec::new();
    for key in keys {
        let upper = key.trim().to_ascii_uppercase();
        if upper.is_empty() {
            continue;
        }
        if !matches!(upper.as_str(), "PK" | "FK" | "UK") {
            return Err(EditorError::invalid(format!(
                "attribute key '{key}' is not one of PK, FK or UK"
            )));
        }
        if !out.contains(&upper) {
            out.push(upper);
        }
    }
    Ok(out)
}

fn attribute_line(
    attr_type: &str,
    name: &str,
    keys: &[String],
    comment: Option<&str>,
) -> Result<String, EditorError> {
    validate_attr_name(attr_type, "an attribute type")?;
    validate_attr_name(name, "an attribute name")?;
    let keys = validate_keys(keys)?;
    let mut line = format!("{attr_type} {name}");
    if !keys.is_empty() {
        line.push(' ');
        line.push_str(&keys.join(", "));
    }
    if let Some(comment) = comment {
        if !comment.trim().is_empty() {
            scan::require_one_line(comment, "an attribute comment")?;
            if comment.contains('"') {
                return Err(EditorError::invalid(
                    "an attribute comment cannot contain a double quote",
                ));
            }
            line.push_str(&format!(" \"{comment}\""));
        }
    }
    Ok(line)
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("erdiagram") {
            continue;
        }
        if !line.indent().is_empty() {
            return line.indent().to_string();
        }
    }
    "  ".to_string()
}

fn append_line(source: &str, text: &str) -> SourceEdit {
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
            replacement: format!("erdiagram\n{line}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{line}"),
        }
    }
}

fn find_entity<'a>(scanned: &'a ErScan, name: &str) -> Option<&'a EntityScan> {
    scanned.entities.iter().find(|entity| entity.name == name)
}

pub(crate) fn apply(
    before: &Diagram,
    edit: &ErEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Er {
        return Err(EditorError::unsupported(format!(
            "{} is not an ER diagram edit",
            describe(edit)
        )));
    }
    let scanned = scan(source);
    match edit {
        ErEdit::AddEntity { name } => {
            validate_entity_name(name)?;
            if find_entity(&scanned, name).is_some() {
                return Err(EditorError::invalid(format!(
                    "entity '{name}' already exists"
                )));
            }
            let source_edit = append_line(source, name);
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                if !view.entities.iter().any(|entity| entity.name == *name) {
                    return Err(EditorError::invalid("the new entity did not appear"));
                }
                Ok(())
            })
        }
        ErEdit::DeleteEntity { name } => {
            validate_entity_name(name)?;
            let entity = find_entity(&scanned, name)
                .ok_or_else(|| EditorError::not_found(format!("entity '{name}' was not found")))?;
            let mut edits: Vec<SourceEdit> = Vec::new();
            let mut ranges: Vec<Range<usize>> = Vec::new();
            let mut block_range: Option<Range<usize>> = None;
            if let Some(decl) = entity.decl_line {
                if let (Some(open), Some(close)) = (entity.block_open_line, entity.block_close_line)
                {
                    let lines = scan::lines_with_spans(source);
                    let start = lines
                        .iter()
                        .find(|line| line.index == open)
                        .map(|line| line.start)
                        .unwrap_or(decl.start);
                    let end = lines
                        .iter()
                        .find(|line| line.index == close)
                        .map(|line| line.full_end)
                        .unwrap_or(decl.full_end);
                    block_range = Some(start..end);
                    ranges.push(start..end);
                } else {
                    ranges.push(decl.start..decl.full_end);
                }
            }
            if block_range.is_none() {
                for attr in &entity.attributes {
                    ranges.push(attr.line_range.clone());
                }
            }
            for relation in &scanned.relations {
                if relation.left == *name || relation.right == *name {
                    ranges.push(relation.line_range.clone());
                }
            }
            ranges.sort_by_key(|range| range.start);
            ranges.dedup_by(|a, b| a == b);
            for range in ranges {
                edits.push(SourceEdit {
                    range,
                    replacement: String::new(),
                });
            }
            if edits.is_empty() {
                return Err(EditorError::invalid(format!(
                    "entity '{name}' is only implicit and has no source line to delete"
                )));
            }
            finish_edit(source, edits, describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                if view.entities.iter().any(|entity| entity.name == *name) {
                    return Err(EditorError::invalid("the deleted entity is still present"));
                }
                if view
                    .relationships
                    .iter()
                    .any(|rel| rel.left == *name || rel.right == *name)
                {
                    return Err(EditorError::invalid(
                        "a relationship touching the deleted entity is still present",
                    ));
                }
                Ok(())
            })
        }
        ErEdit::RenameEntity { old, new } => {
            validate_entity_name(old)?;
            validate_entity_name(new)?;
            if old == new {
                return Err(EditorError::invalid("the new entity name is unchanged"));
            }
            if find_entity(&scanned, old).is_none() {
                return Err(EditorError::not_found(format!(
                    "entity '{old}' was not found"
                )));
            }
            if find_entity(&scanned, new).is_some() {
                return Err(EditorError::invalid(format!(
                    "entity '{new}' already exists"
                )));
            }
            let mut edits = Vec::new();
            for entity in &scanned.entities {
                if entity.name == *old {
                    if let Some(range) = entity.name_range.clone() {
                        edits.push(SourceEdit {
                            range,
                            replacement: new.clone(),
                        });
                    }
                }
            }
            for relation in &scanned.relations {
                if relation.left == *old {
                    edits.push(SourceEdit {
                        range: relation.left_range.clone(),
                        replacement: new.clone(),
                    });
                }
                if relation.right == *old {
                    edits.push(SourceEdit {
                        range: relation.right_range.clone(),
                        replacement: new.clone(),
                    });
                }
            }
            finish_edit(source, edits, describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                if view.entities.iter().any(|entity| entity.name == *old) {
                    return Err(EditorError::invalid("the old entity name is still present"));
                }
                if !view.entities.iter().any(|entity| entity.name == *new) {
                    return Err(EditorError::invalid("the new entity name did not appear"));
                }
                if view
                    .relationships
                    .iter()
                    .any(|rel| rel.left == *old || rel.right == *old)
                {
                    return Err(EditorError::invalid(
                        "a relationship still refers to the old entity name",
                    ));
                }
                Ok(())
            })
        }
        ErEdit::AddAttribute {
            entity,
            attr_type,
            name,
            keys,
            comment,
        } => {
            validate_entity_name(entity)?;
            let target = find_entity(&scanned, entity).ok_or_else(|| {
                EditorError::not_found(format!("entity '{entity}' was not found"))
            })?;
            let attr_line = attribute_line(attr_type, name, keys, comment.as_deref())?;
            if target.inline_block {
                return Err(EditorError::unsupported(
                    "attributes cannot be added to a single-line inline entity block; edit the source",
                ));
            }
            let source_edit = if let (Some(open), Some(close)) =
                (target.block_open_line, target.block_close_line)
            {
                if open == close {
                    return Err(EditorError::unsupported(
                        "attributes cannot be added to a single-line inline entity block; edit the source",
                    ));
                }
                let lines = scan::lines_with_spans(source);
                let close_line = lines
                    .iter()
                    .find(|line| line.index == close)
                    .ok_or_else(|| EditorError::internal("entity closing line missing"))?;
                let base_indent = if close_line.indent().is_empty() {
                    first_indent(source)
                } else {
                    close_line.indent().to_string()
                };
                scan::insert_before_line(
                    source,
                    close_line,
                    &[format!("{base_indent}  {attr_line}")],
                )
            } else if let Some(decl) = target.decl_line {
                let line = scan::lines_with_spans(source)
                    .into_iter()
                    .find(|line| line.index == decl.index)
                    .ok_or_else(|| EditorError::internal("entity declaration line missing"))?;
                let newline = scan::line_ending(source);
                let indent = line.indent().to_string();
                let inner = format!("{entity} {{{newline}{indent}  {attr_line}{newline}{indent}}}");
                let content_range = statement_span(&line).0;
                SourceEdit {
                    range: content_range,
                    replacement: inner,
                }
            } else {
                let newline = scan::line_ending(source);
                let indent = first_indent(source);
                let block =
                    format!("{indent}{entity} {{{newline}{indent}  {attr_line}{newline}{indent}}}");
                scan::insert_lines_edit(source, source.len(), &[block])
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                let found = view
                    .entities
                    .iter()
                    .find(|candidate| candidate.name == *entity)
                    .ok_or_else(|| EditorError::invalid("the entity disappeared"))?;
                if !found.attributes.iter().any(|attr| attr.name == *name) {
                    return Err(EditorError::invalid("the new attribute did not appear"));
                }
                Ok(())
            })
        }
        ErEdit::EditAttribute {
            entity,
            index,
            attr_type,
            name,
            keys,
            comment,
        } => {
            let target = find_entity(&scanned, entity).ok_or_else(|| {
                EditorError::not_found(format!("entity '{entity}' was not found"))
            })?;
            let attr = target.attributes.get(*index).ok_or_else(|| {
                EditorError::not_found(format!(
                    "entity '{entity}' has no attribute at index {index}"
                ))
            })?;
            let new_line = attribute_line(attr_type, name, keys, comment.as_deref())?;
            let source_edit = SourceEdit {
                range: attr.content_range.clone(),
                replacement: new_line,
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                let found = view
                    .entities
                    .iter()
                    .find(|candidate| candidate.name == *entity)
                    .ok_or_else(|| EditorError::invalid("the entity disappeared"))?;
                let updated = found
                    .attributes
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the attribute disappeared"))?;
                if updated.name != *name || updated.attr_type != *attr_type {
                    return Err(EditorError::invalid("the attribute did not change"));
                }
                Ok(())
            })
        }
        ErEdit::DeleteAttribute { entity, index } => {
            let target = find_entity(&scanned, entity).ok_or_else(|| {
                EditorError::not_found(format!("entity '{entity}' was not found"))
            })?;
            let attr = target.attributes.get(*index).ok_or_else(|| {
                EditorError::not_found(format!(
                    "entity '{entity}' has no attribute at index {index}"
                ))
            })?;
            let before_count = target.attributes.len();
            let source_edit = SourceEdit {
                range: attr.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                let found = view
                    .entities
                    .iter()
                    .find(|candidate| candidate.name == *entity)
                    .ok_or_else(|| EditorError::invalid("the entity disappeared"))?;
                if found.attributes.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the attribute changed the wrong number of attributes",
                    ));
                }
                Ok(())
            })
        }
        ErEdit::AddRelationship {
            left,
            right,
            left_cardinality,
            right_cardinality,
            identifying,
            label,
        } => {
            validate_entity_name(left)?;
            validate_entity_name(right)?;
            if find_entity(&scanned, left).is_none() {
                return Err(EditorError::not_found(format!(
                    "entity '{left}' was not found"
                )));
            }
            if find_entity(&scanned, right).is_none() {
                return Err(EditorError::not_found(format!(
                    "entity '{right}' was not found"
                )));
            }
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a relationship label")?;
            }
            let sep = if *identifying { "--" } else { ".." };
            let mut text = format!(
                "{left} {}{sep}{} {right}",
                left_cardinality.token(),
                right_cardinality.token()
            );
            if let Some(label) = label {
                text.push_str(&format!(" : {label}"));
            }
            let expected_label = label.clone();
            let expected_identifying = *identifying;
            let expected_left = left.clone();
            let expected_right = right.clone();
            let expected_lc = *left_cardinality;
            let expected_rc = *right_cardinality;
            let new_index = scanned.relations.len();
            let source_edit = append_line(source, &text);
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Er(view) = after.details() else {
                        return Err(EditorError::internal("ER view missing after edit"));
                    };
                    let relation = view.relationships.get(new_index).ok_or_else(|| {
                        EditorError::invalid("the new relationship did not appear")
                    })?;
                    if relation.left != expected_left || relation.right != expected_right {
                        return Err(EditorError::invalid("the relationship endpoints are wrong"));
                    }
                    if relation.identifying != expected_identifying
                        || ErCardinality::from_token(&relation.left_cardinality)
                            != Some(expected_lc)
                        || ErCardinality::from_token(&relation.right_cardinality)
                            != Some(expected_rc)
                        || relation.label != expected_label
                    {
                        return Err(EditorError::invalid(
                            "the relationship fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        ErEdit::DeleteRelationship { index } => {
            let relation = scanned.relations.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("relationship {index} was not found"))
            })?;
            let before_count = scanned.relations.len();
            let source_edit = SourceEdit {
                range: relation.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                if view.relationships.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the relationship changed the wrong count",
                    ));
                }
                Ok(())
            })
        }
        ErEdit::EditRelationship {
            index,
            left,
            right,
            left_cardinality,
            right_cardinality,
            identifying,
            label,
        } => {
            let relation = scanned.relations.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("relationship {index} was not found"))
            })?;
            let mut edits: Vec<SourceEdit> = Vec::new();
            if let Some(left) = left {
                validate_entity_name(left)?;
                if left != &relation.left {
                    if find_entity(&scanned, left).is_none() {
                        return Err(EditorError::invalid(format!(
                            "entity '{left}' does not exist; add it before linking"
                        )));
                    }
                    edits.push(SourceEdit {
                        range: relation.left_range.clone(),
                        replacement: left.clone(),
                    });
                }
            }
            if let Some(right) = right {
                validate_entity_name(right)?;
                if right != &relation.right {
                    if find_entity(&scanned, right).is_none() {
                        return Err(EditorError::invalid(format!(
                            "entity '{right}' does not exist; add it before linking"
                        )));
                    }
                    edits.push(SourceEdit {
                        range: relation.right_range.clone(),
                        replacement: right.clone(),
                    });
                }
            }
            if let Some(card) = left_cardinality {
                if relation.left_card_token.as_deref() != Some(card.token()) {
                    match &relation.left_card_range {
                        Some(range) => edits.push(SourceEdit {
                            range: range.clone(),
                            replacement: card.token().to_string(),
                        }),
                        None => {
                            let pos = relation.left_range.end;
                            edits.push(SourceEdit {
                                range: pos..pos,
                                replacement: format!(" {}", card.token()),
                            });
                        }
                    }
                }
            }
            if let Some(card) = right_cardinality {
                if relation.right_card_token.as_deref() != Some(card.token()) {
                    match &relation.right_card_range {
                        Some(range) => edits.push(SourceEdit {
                            range: range.clone(),
                            replacement: card.token().to_string(),
                        }),
                        None => {
                            let pos = relation.sep_range.end;
                            edits.push(SourceEdit {
                                range: pos..pos,
                                replacement: card.token().to_string(),
                            });
                        }
                    }
                }
            }
            if let Some(identifying) = identifying {
                if *identifying != relation.identifying {
                    edits.push(SourceEdit {
                        range: relation.sep_range.clone(),
                        replacement: if *identifying { "--" } else { ".." }.to_string(),
                    });
                }
            }
            if let Some(new_label) = label {
                if let Some(new_label) = new_label {
                    scan::require_single_line_if_present(new_label, "a relationship label")?;
                }
                match (&relation.label_range, new_label) {
                    (Some(range), Some(new_label)) => edits.push(SourceEdit {
                        range: range.clone(),
                        replacement: new_label.clone(),
                    }),
                    (Some(range), None) => {
                        let mut start = range.start;
                        let before = source.get(..start).unwrap_or("");
                        let trimmed_end = before.trim_end();
                        if trimmed_end.ends_with(':') {
                            start = trimmed_end.len() - 1;
                            while start > 0 && source.as_bytes()[start - 1].is_ascii_whitespace() {
                                start -= 1;
                            }
                        }
                        edits.push(SourceEdit {
                            range: start..range.end,
                            replacement: String::new(),
                        });
                    }
                    (None, Some(new_label)) => {
                        let end = relation.content_range.end;
                        edits.push(SourceEdit {
                            range: end..end,
                            replacement: format!(" : {new_label}"),
                        });
                    }
                    (None, None) => {}
                }
            }
            let expected_left = left.clone();
            let expected_right = right.clone();
            let expected_lc = *left_cardinality;
            let expected_rc = *right_cardinality;
            let expected_identifying = *identifying;
            let expected_label = label.clone();
            finish_edit(source, edits, describe(edit), |after, _| {
                let DiagramDetails::Er(view) = after.details() else {
                    return Err(EditorError::internal("ER view missing after edit"));
                };
                let relation = view
                    .relationships
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the relationship disappeared"))?;
                if let Some(left) = &expected_left {
                    if relation.left != *left {
                        return Err(EditorError::invalid("the left entity did not change"));
                    }
                }
                if let Some(right) = &expected_right {
                    if relation.right != *right {
                        return Err(EditorError::invalid("the right entity did not change"));
                    }
                }
                if let Some(card) = expected_lc {
                    if ErCardinality::from_token(&relation.left_cardinality) != Some(card) {
                        return Err(EditorError::invalid("the left cardinality did not change"));
                    }
                }
                if let Some(card) = expected_rc {
                    if ErCardinality::from_token(&relation.right_cardinality) != Some(card) {
                        return Err(EditorError::invalid("the right cardinality did not change"));
                    }
                }
                if let Some(identifying) = expected_identifying {
                    if relation.identifying != identifying {
                        return Err(EditorError::invalid(
                            "the relationship style did not change",
                        ));
                    }
                }
                if let Some(label) = expected_label {
                    if relation.label != label {
                        return Err(EditorError::invalid(
                            "the relationship label did not change",
                        ));
                    }
                }
                Ok(())
            })
        }
        ErEdit::SetDirection { direction } => {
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
            if label != id && !label.is_empty() {
                return Err(EditorError::unsupported(
                    "ER entities have no display alias in the renderer; add the entity by name",
                ));
            }
            apply(before, &ErEdit::AddEntity { name: id.clone() }, source)
        }
        Edit::DeleteNode { id } => {
            apply(before, &ErEdit::DeleteEntity { name: id.clone() }, source)
        }
        Edit::RenameNode { id, label } => apply(
            before,
            &ErEdit::RenameEntity {
                old: id.clone(),
                new: label.clone(),
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "ER diagrams do not have node shapes",
        )),
        Edit::AddEdge { from, to, label } => apply(
            before,
            &ErEdit::AddRelationship {
                left: from.clone(),
                right: to.clone(),
                left_cardinality: ErCardinality::One,
                right_cardinality: ErCardinality::ZeroOrMany,
                identifying: true,
                label: label.clone(),
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Er(view) = before.details() else {
                return Err(EditorError::internal("ER view missing"));
            };
            let relation = view
                .relationships
                .iter()
                .find(|relation| relation.left == *from && relation.right == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("relationship {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &ErEdit::DeleteRelationship {
                    index: relation.index,
                },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let DiagramDetails::Er(view) = before.details() else {
                return Err(EditorError::internal("ER view missing"));
            };
            let relation = view
                .relationships
                .iter()
                .find(|relation| relation.left == *from && relation.right == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("relationship {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &ErEdit::EditRelationship {
                    index: relation.index,
                    left: None,
                    right: None,
                    left_cardinality: None,
                    right_cardinality: None,
                    identifying: None,
                    label: Some(label.clone()),
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for ER diagrams",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Er(view) = diagram.details() else {
        return None;
    };
    if let Some(entity) = view
        .entities
        .iter()
        .find(|entity| entity.key == key || entity.name == key)
    {
        return Some(FormSpec {
            target: entity.key.clone(),
            title: format!("Entity {}", entity.name),
            fields: vec![FieldSpec {
                key: "name".to_string(),
                label: "Name".to_string(),
                value: entity.name.clone(),
                kind: FieldKind::Text,
                required: true,
            }],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(relation) = view
        .relationships
        .iter()
        .find(|relation| relation.key == key)
    {
        let cards = ["One", "ZeroOrOne", "OneOrMany", "ZeroOrMany"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        return Some(FormSpec {
            target: relation.key.clone(),
            title: format!("Relationship {} -> {}", relation.left, relation.right),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: relation.label.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "left_cardinality".to_string(),
                    label: "Left cardinality".to_string(),
                    value: cardinality_label(&relation.left_cardinality),
                    kind: FieldKind::Choice(cards.clone()),
                    required: true,
                },
                FieldSpec {
                    key: "right_cardinality".to_string(),
                    label: "Right cardinality".to_string(),
                    value: cardinality_label(&relation.right_cardinality),
                    kind: FieldKind::Choice(cards),
                    required: true,
                },
                FieldSpec {
                    key: "identifying".to_string(),
                    label: "Identifying".to_string(),
                    value: relation.identifying.to_string(),
                    kind: FieldKind::Bool,
                    required: false,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

fn cardinality_label(token: &str) -> String {
    match ErCardinality::from_token(token) {
        Some(ErCardinality::One) => "One".to_string(),
        Some(ErCardinality::ZeroOrOne) => "ZeroOrOne".to_string(),
        Some(ErCardinality::OneOrMany) => "OneOrMany".to_string(),
        Some(ErCardinality::ZeroOrMany) => "ZeroOrMany".to_string(),
        None => "One".to_string(),
    }
}

fn parse_cardinality_label(text: &str) -> Result<ErCardinality, EditorError> {
    let trimmed = text.trim();
    match trimmed {
        "One" | "one" | "||" => Ok(ErCardinality::One),
        "ZeroOrOne" | "zero_or_one" | "zero-or-one" | "o|" => Ok(ErCardinality::ZeroOrOne),
        "OneOrMany" | "one_or_many" | "one-or-many" | "|{" => Ok(ErCardinality::OneOrMany),
        "ZeroOrMany" | "zero_or_many" | "zero-or-many" | "o{" => Ok(ErCardinality::ZeroOrMany),
        other => Err(EditorError::invalid(format!(
            "unknown ER cardinality '{other}'"
        ))),
    }
}

pub(crate) fn form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Er(view) = diagram.details() else {
        return Err(EditorError::internal("ER view missing"));
    };
    if let Some(entity) = view
        .entities
        .iter()
        .find(|entity| entity.key == key || entity.name == key)
    {
        let name = form_value(values, "name")?;
        if name == entity.name {
            return Err(EditorError::invalid("the entity name did not change"));
        }
        return Ok(Edit::Kind(KindEdit::Er(ErEdit::RenameEntity {
            old: entity.name.clone(),
            new: name,
        })));
    }
    if let Some(relation) = view
        .relationships
        .iter()
        .find(|relation| relation.key == key)
    {
        let label_text = optional_form_value(values, "label").unwrap_or_default();
        let left_card_text = optional_form_value(values, "left_cardinality")
            .unwrap_or_else(|| cardinality_label(&relation.left_cardinality));
        let right_card_text = optional_form_value(values, "right_cardinality")
            .unwrap_or_else(|| cardinality_label(&relation.right_cardinality));
        let left_card = parse_cardinality_label(&left_card_text)?;
        let right_card = parse_cardinality_label(&right_card_text)?;
        let identifying = optional_form_value(values, "identifying")
            .map(|value| matches!(value.trim(), "true" | "1" | "yes"))
            .unwrap_or(relation.identifying);
        let label = if label_text.is_empty() {
            None
        } else {
            Some(label_text)
        };
        return Ok(Edit::Kind(KindEdit::Er(ErEdit::EditRelationship {
            index: relation.index,
            left: None,
            right: None,
            left_cardinality: Some(left_card),
            right_cardinality: Some(right_card),
            identifying: Some(identifying),
            label: Some(label),
        })));
    }
    Err(EditorError::not_found(format!(
        "ER selection '{key}' was not found"
    )))
}
