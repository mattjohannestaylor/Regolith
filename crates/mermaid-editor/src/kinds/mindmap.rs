//! Mermaid mindmap indentation-tree scanner and edits (P1 core).

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, MindmapItem, MindmapView, SourceSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MindmapShape {
    Default,
    Rect,
    Rounded,
    Circle,
    Hexagon,
}

impl MindmapShape {
    fn name(self) -> &'static str {
        match self {
            MindmapShape::Default => "Default",
            MindmapShape::Rect => "Rect",
            MindmapShape::Rounded => "Rounded",
            MindmapShape::Circle => "Circle",
            MindmapShape::Hexagon => "Hexagon",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MindmapEdit {
    AddChild {
        parent: Option<String>,
        label: String,
        shape: MindmapShape,
        id: Option<String>,
    },
    AddSibling {
        after: String,
        label: String,
        shape: MindmapShape,
        id: Option<String>,
    },
    DeleteNode {
        key: String,
    },
    RenameNode {
        key: String,
        label: String,
    },
    SetNodeShape {
        key: String,
        shape: MindmapShape,
    },
}

pub fn describe(edit: &MindmapEdit) -> String {
    match edit {
        MindmapEdit::AddChild { label, .. } => format!("add mindmap child {label}"),
        MindmapEdit::AddSibling { label, .. } => format!("add mindmap sibling {label}"),
        MindmapEdit::DeleteNode { key } => format!("delete mindmap node {key}"),
        MindmapEdit::RenameNode { key, label } => {
            format!("rename mindmap node {key} to {label}")
        }
        MindmapEdit::SetNodeShape { key, shape } => {
            format!("set mindmap node {key} shape to {}", shape.name())
        }
    }
}

#[derive(Debug, Clone)]
struct NodeScan {
    line_index: usize,
    full_end: usize,
    content_range: Range<usize>,
    indent: String,
    indent_width: usize,
    key: String,
    id: String,
    explicit_id: Option<(String, Range<usize>)>,
    label: String,
    label_range: Range<usize>,
    shape: MindmapShape,
    suffix_range: Option<Range<usize>>,
    parent: Option<usize>,
    level: usize,
    children_end: usize,
}

#[derive(Debug, Clone)]
struct MindmapScan {
    nodes: Vec<NodeScan>,
}

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), line.start)
}

fn parse_shape_token(raw: &str) -> Option<(MindmapShape, usize, usize)> {
    let bytes = raw.as_bytes();
    if raw.starts_with("((") && raw.ends_with("))") && raw.len() >= 4 {
        return Some((MindmapShape::Circle, 2, raw.len() - 2));
    }
    if raw.starts_with("{{") && raw.ends_with("}}") && raw.len() >= 4 {
        return Some((MindmapShape::Hexagon, 2, raw.len() - 2));
    }
    if bytes.first() == Some(&b'[') && bytes.last() == Some(&b']') && raw.len() >= 2 {
        return Some((MindmapShape::Rect, 1, raw.len() - 1));
    }
    if bytes.first() == Some(&b'(') && bytes.last() == Some(&b')') && raw.len() >= 2 {
        return Some((MindmapShape::Rounded, 1, raw.len() - 1));
    }
    None
}

fn shape_syntax(label: &str, shape: MindmapShape) -> Result<String, EditorError> {
    scan::require_one_line(label, "a mindmap label")?;
    if label.trim().is_empty() {
        return Err(EditorError::invalid("a mindmap label must not be empty"));
    }
    if label.contains(":::") {
        return Err(EditorError::invalid(
            "a mindmap label cannot contain ':::' (it is a class decoration)",
        ));
    }
    match shape {
        MindmapShape::Default => {
            if label.chars().any(|ch| {
                matches!(ch, '[' | ']' | '(' | ')' | '{' | '}' | '"' | '\'') || ch == '\n'
            }) {
                return Err(EditorError::invalid(
                    "a default mindmap node label cannot contain shape delimiters or quotes",
                ));
            }
            Ok(label.to_string())
        }
        _ => {
            let needs_quotes = label.chars().any(|ch| {
                matches!(
                    ch,
                    '[' | ']' | '(' | ')' | '{' | '}' | '"' | '\'' | ':' | ','
                )
            });
            let inner = scan::quote_or_plain(label, "a mindmap label", needs_quotes)?;
            Ok(match shape {
                MindmapShape::Rect => format!("[{inner}]"),
                MindmapShape::Rounded => format!("({inner})"),
                MindmapShape::Circle => format!("(({inner}))"),
                MindmapShape::Hexagon => format!("{{{{{inner}}}}}"),
                MindmapShape::Default => unreachable!(),
            })
        }
    }
}

fn scan(source: &str) -> MindmapScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut entries: Vec<(Line<'_>, String, Range<usize>, usize, String, usize)> = Vec::new();
    let mut skip_header = true;
    let mut base_indent: Option<usize> = None;
    for line in lines {
        let trimmed = line.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if skip_header && trimmed.to_ascii_lowercase().starts_with("mindmap") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        let (text, base) = effective(&line);
        let trimmed_text = text.trim();
        if trimmed_text.is_empty() {
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        let content_range = base + lead..base + lead + trimmed_text.len();
        let indent = line.indent().to_string();
        let width = scan::indent_width(line.text);
        entries.push((
            line,
            indent,
            content_range,
            base,
            trimmed_text.to_string(),
            width,
        ));
        let _ = base_indent;
    }
    let mut nodes: Vec<NodeScan> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (i, (line, indent, content_range, _, trimmed, width)) in entries.iter().enumerate() {
        let _ = line;
        let base = *base_indent.get_or_insert(*width);
        let rel = width.saturating_sub(base);
        let mut level = rel / 2;
        if level > stack.len() {
            level = stack.len();
        }
        // Split inline class suffix outside quotes.
        let (token, suffix) = split_suffix(trimmed, content_range.start);
        let mut explicit_id = None;
        let mut shape = MindmapShape::Default;
        let mut label = token.0.clone();
        let mut label_range = token.1.clone();
        let shape_pos = token.0.find(['[', '(', '{']);
        if let Some(pos) = shape_pos {
            if pos > 0 && !token.0[..pos].contains(' ') {
                if let Some((parsed_shape, inner_start, inner_end)) =
                    parse_shape_token(&token.0[pos..])
                {
                    let id_text = token.0[..pos].trim().to_string();
                    let id_start = content_range.start
                        + (token.0[..pos].len() - token.0[..pos].trim_start().len());
                    explicit_id = Some((id_text.clone(), id_start..id_start + id_text.len()));
                    shape = parsed_shape;
                    let inner_abs = content_range.start + pos + inner_start
                        ..content_range.start + pos + inner_end;
                    let inner_text = token.0[pos + inner_start..pos + inner_end].trim();
                    label = scan::unquote(inner_text).to_string();
                    label_range = inner_abs;
                } else {
                    // Unrecognised shape-like token: keep as default raw label, mirroring the renderer
                    // which only recognises the four forms above.
                    shape = MindmapShape::Default;
                    label = token.0.clone();
                    label_range = token.1.clone();
                }
            } else if let Some((parsed_shape, inner_start, inner_end)) = parse_shape_token(&token.0)
            {
                shape = parsed_shape;
                let inner_text = token.0[inner_start..inner_end].trim();
                label = scan::unquote(inner_text).to_string();
                label_range = content_range.start + inner_start..content_range.start + inner_end;
            }
        }
        let id = explicit_id
            .as_ref()
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| sanitize_id(&label));
        if level > 0 && stack.len() > level {
            stack.truncate(level);
        }
        // The renderer clamps a level jump to at most stack.len(); mirror that parent chain.
        let parent = if level > 0 {
            stack.last().copied()
        } else {
            None
        };
        if level == 0 {
            stack.clear();
        }
        nodes.push(NodeScan {
            line_index: entries[i].0.index,
            full_end: entries[i].0.full_end,
            content_range: content_range.clone(),
            indent: indent.clone(),
            indent_width: *width,
            key: format!("mindmap:{}", entries[i].0.index),
            id,
            explicit_id,
            label,
            label_range,
            shape,
            suffix_range: suffix,
            parent,
            level,
            children_end: entries[i].0.full_end,
        });
        stack.push(i);
    }
    // Compute subtree endpoints: a node's subtree ends at the end of the last following node with
    // greater indentation width.
    for i in 0..nodes.len() {
        let my_width = nodes[i].indent_width;
        let mut end = nodes[i].full_end;
        for node in nodes.iter().skip(i + 1) {
            if node.indent_width > my_width {
                end = node.full_end;
            } else if node.indent_width <= my_width {
                break;
            }
        }
        nodes[i].children_end = end;
    }
    // Populate renderer ids by source order where graph has them.
    MindmapScan { nodes }
}

fn split_suffix(token: &str, base: usize) -> ((String, Range<usize>), Option<Range<usize>>) {
    let mut quote: Option<char> = None;
    let mut suffix_at = None;
    let mut chars = token.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            continue;
        }
        if ch == ':' && matches!(chars.peek(), Some((_, ':'))) {
            suffix_at = Some(idx);
            break;
        }
    }
    match suffix_at {
        Some(idx) => {
            let head = token[..idx].trim_end();
            (
                (head.to_string(), base..base + head.len()),
                Some(base + idx..base + token.len()),
            )
        }
        None => ((token.to_string(), base..base + token.len()), None),
    }
}

fn sanitize_id(label: &str) -> String {
    let mut out = String::new();
    for ch in label.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

fn scan_with_graph(source: &str, graph: &mermaid_rs_renderer::Graph) -> MindmapScan {
    let mut scanned = scan(source);
    for (index, node) in scanned.nodes.iter_mut().enumerate() {
        if let Some(renderer_node) = graph.mindmap.nodes.get(index) {
            node.id = renderer_node.id.clone();
        }
    }
    scanned
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> MindmapView {
    let scanned = scan_with_graph(source, graph);
    let root = scanned
        .nodes
        .iter()
        .find(|node| node.level == 0)
        .map(|node| node.key.clone());
    let nodes = scanned
        .nodes
        .iter()
        .map(|node| MindmapItem {
            key: node.key.clone(),
            id: node.id.clone(),
            label: node.label.clone(),
            shape: node.shape.name().to_string(),
            level: node.level,
            parent: node.parent.map(|parent| scanned.nodes[parent].key.clone()),
            line_index: node.line_index,
            span: Some(SourceSpan::new(
                node.content_range.start,
                node.content_range.end,
                node.line_index,
            )),
            geometry: layout
                .nodes
                .get(&node.id)
                .map(|layout_node| crate::view::ItemGeometry {
                    x: layout_node.x,
                    y: layout_node.y,
                    width: layout_node.width,
                    height: layout_node.height,
                }),
        })
        .collect();
    MindmapView { nodes, root }
}

fn resolve_node(scanned: &MindmapScan, key: &str) -> Result<usize, EditorError> {
    if let Some(index) = scanned.nodes.iter().position(|node| node.key == key) {
        return Ok(index);
    }
    let matches: Vec<usize> = scanned
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.id == key)
        .map(|(index, _)| index)
        .collect();
    match matches.as_slice() {
        [single] => Ok(*single),
        [] => Err(EditorError::not_found(format!(
            "mindmap node '{key}' was not found"
        ))),
        _ => Err(EditorError::invalid(format!(
            "mindmap node key '{key}' is ambiguous; use a source key from the item list"
        ))),
    }
}

fn validate_label(label: &str) -> Result<(), EditorError> {
    scan::require_one_line(label, "a mindmap label")?;
    if label.trim().is_empty() {
        return Err(EditorError::invalid("a mindmap label must not be empty"));
    }
    if label.contains(":::") {
        return Err(EditorError::invalid(
            "a mindmap label cannot contain ':::' (it is a class decoration)",
        ));
    }
    Ok(())
}

fn validate_id(id: &str) -> Result<(), EditorError> {
    if id.is_empty()
        || id.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '[' | ']' | '(' | ')' | '{' | '}' | ':' | '"' | '\'')
        })
    {
        return Err(EditorError::invalid(
            "a mindmap node id must be a single word without shape delimiters",
        ));
    }
    Ok(())
}

fn node_text(id: Option<&str>, label: &str, shape: MindmapShape) -> Result<String, EditorError> {
    if let Some(id) = id {
        validate_id(id)?;
        if shape == MindmapShape::Default {
            return Err(EditorError::unsupported(
                "the renderer's default mindmap shape has no explicit-id syntax; use a shaped node or omit the id",
            ));
        }
    }
    let shaped = shape_syntax(label, shape)?;
    Ok(match id {
        Some(id) => format!("{id}{shaped}"),
        None => shaped,
    })
}

fn indent_unit(scanned: &MindmapScan, source: &str) -> String {
    if let Some(node) = &scanned.nodes.first() {
        for other in &scanned.nodes {
            if other.indent_width > node.indent_width {
                if let Some(rest) = other.indent.strip_prefix(&node.indent) {
                    return rest.to_string();
                }
            }
        }
    }
    let lines = scan::lines_with_spans(source);
    scan::detect_indent_unit(&lines).to_string()
}

fn append_edit(source: &str, pos: usize, line: &str) -> SourceEdit {
    scan::insert_lines_edit(source, pos, &[line.to_string()])
}

fn insert_after_line_edit(source: &str, line: &Line<'_>, text: &str) -> SourceEdit {
    scan::insert_after_line(source, line, &[text.to_string()])
}

fn line_at(source: &str, index: usize) -> Option<Line<'_>> {
    scan::lines_with_spans(source)
        .into_iter()
        .find(|line| line.index == index)
}

fn header_end_line(source: &str) -> usize {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("mindmap") {
            return line.full_end;
        }
        break;
    }
    0
}

pub(crate) fn apply(
    before: &Diagram,
    edit: &MindmapEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Mindmap {
        return Err(EditorError::unsupported(format!(
            "{} is not a mindmap edit",
            describe(edit)
        )));
    }
    let scanned = scan_with_graph(source, before.graph());
    match edit {
        MindmapEdit::AddChild {
            parent,
            label,
            shape,
            id,
        } => {
            validate_label(label)?;
            let text = node_text(id.as_deref(), label, *shape)?;
            let (unit, parent_index, new_indent) = match parent {
                Some(parent_key) => {
                    let index = resolve_node(&scanned, parent_key)?;
                    let unit = indent_unit(&scanned, source);
                    let indent = format!("{}{unit}", scanned.nodes[index].indent);
                    (unit, Some(index), indent)
                }
                None => {
                    if let Some(root) = scanned.nodes.iter().find(|node| node.level == 0) {
                        if root.level == 0 && !scanned.nodes.is_empty() {
                            return Err(EditorError::invalid(
                                "the mindmap already has a root node; select a parent to add a child",
                            ));
                        }
                    }
                    let unit = indent_unit(&scanned, source);
                    let root_indent = scanned
                        .nodes
                        .first()
                        .map(|node| node.indent.clone())
                        .unwrap_or_else(|| unit.clone());
                    (unit, None, root_indent)
                }
            };
            let _ = unit;
            let line = format!("{new_indent}{text}");
            let source_edit = if let Some(index) = parent_index {
                let parent_node = &scanned.nodes[index];
                let has_children = scanned
                    .nodes
                    .iter()
                    .enumerate()
                    .any(|(i, other)| i != index && other.parent == Some(index));
                if has_children {
                    let insert_at = parent_node.children_end;
                    append_edit(source, insert_at, &line)
                } else {
                    let line_ref = line_at(source, parent_node.line_index)
                        .ok_or_else(|| EditorError::internal("parent line missing"))?;
                    insert_after_line_edit(source, &line_ref, &line)
                }
            } else {
                // Adding the first root: insert just after the header line.
                let at = header_end_line(source);
                append_edit(source, at, &line)
            };
            let expected_label = label.clone();
            let expected_shape = shape.name().to_string();
            let parent_key = parent.clone();
            let before_keys: Vec<String> = scanned.nodes.iter().map(|n| n.key.clone()).collect();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Mindmap(view) = after.details() else {
                        return Err(EditorError::internal("mindmap view missing after edit"));
                    };
                    let new_node = view
                        .nodes
                        .iter()
                        .find(|node| {
                            !before_keys.iter().any(|key| key == &node.key)
                                && node.label == expected_label
                        })
                        .ok_or_else(|| {
                            EditorError::invalid("the new mindmap node did not appear")
                        })?;
                    if new_node.shape != expected_shape {
                        return Err(EditorError::invalid("the mindmap node shape is wrong"));
                    }
                    if let Some(parent_key) = &parent_key {
                        if let Some(parent) = view
                            .nodes
                            .iter()
                            .find(|node| node.key == *parent_key || node.id == *parent_key)
                        {
                            if new_node.parent.as_deref() != Some(parent.key.as_str()) {
                                return Err(EditorError::invalid(
                                    "the new mindmap node was not attached to its parent",
                                ));
                            }
                        }
                    }
                    Ok(())
                },
            )
        }
        MindmapEdit::AddSibling {
            after,
            label,
            shape,
            id,
        } => {
            validate_label(label)?;
            let index = resolve_node(&scanned, after)?;
            let anchor = &scanned.nodes[index];
            if anchor.level == 0 || anchor.parent.is_none() {
                return Err(EditorError::invalid(
                    "the mindmap root cannot have a sibling; add a child instead",
                ));
            }
            let text = node_text(id.as_deref(), label, *shape)?;
            let line = format!("{}{}", anchor.indent, text);
            let source_edit = append_edit(source, anchor.children_end, &line);
            let expected_label = label.clone();
            let expected_shape = shape.name().to_string();
            let expected_parent = anchor
                .parent
                .map(|parent| scanned.nodes[parent].key.clone());
            let before_count = scanned.nodes.len();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Mindmap(view) = after.details() else {
                        return Err(EditorError::internal("mindmap view missing after edit"));
                    };
                    if view.nodes.len() != before_count + 1 {
                        return Err(EditorError::invalid(
                            "the edit did not add exactly one mindmap node",
                        ));
                    }
                    let sibling = view
                        .nodes
                        .iter()
                        .find(|node| {
                            node.label == expected_label
                                && node.shape == expected_shape
                                && node.parent == expected_parent
                        })
                        .ok_or_else(|| {
                            EditorError::invalid("the new mindmap sibling did not appear")
                        })?;
                    if sibling.shape != expected_shape {
                        return Err(EditorError::invalid("the mindmap sibling shape is wrong"));
                    }
                    if sibling.parent != expected_parent {
                        return Err(EditorError::invalid(
                            "the new mindmap sibling is not in the same parent",
                        ));
                    }
                    Ok(())
                },
            )
        }
        MindmapEdit::DeleteNode { key } => {
            let index = resolve_node(&scanned, key)?;
            let node = &scanned.nodes[index];
            if node.level == 0 || node.parent.is_none() {
                return Err(EditorError::invalid(
                    "the mindmap root cannot be deleted with a node deletion",
                ));
            }
            let before_count = scanned.nodes.len();
            let start_line = line_at(source, node.line_index)
                .ok_or_else(|| EditorError::internal("mindmap line missing"))?;
            let source_edit = SourceEdit {
                range: start_line.start..node.children_end,
                replacement: String::new(),
            };
            let removed = scanned
                .nodes
                .iter()
                .filter(|other| {
                    other.line_index >= node.line_index && other.full_end <= node.children_end
                })
                .count();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Mindmap(view) = after.details() else {
                        return Err(EditorError::internal("mindmap view missing after edit"));
                    };
                    if view.nodes.len() != before_count - removed {
                        return Err(EditorError::invalid(
                            "deleting the mindmap node removed the wrong number of nodes",
                        ));
                    }
                    Ok(())
                },
            )
        }
        MindmapEdit::RenameNode { key, label } => {
            validate_label(label)?;
            let index = resolve_node(&scanned, key)?;
            let node = &scanned.nodes[index];
            if matches!(node.shape, MindmapShape::Default) {
                let new_text = shape_syntax(label, MindmapShape::Default)?;
                let source_edit = SourceEdit {
                    range: node.content_range.clone(),
                    replacement: new_text,
                };
                let expected = label.clone();
                finish_edit(
                    source,
                    vec![source_edit],
                    describe(edit),
                    move |after, _| {
                        let DiagramDetails::Mindmap(view) = after.details() else {
                            return Err(EditorError::internal("mindmap view missing after edit"));
                        };
                        if !view.nodes.iter().any(|node| node.label == expected) {
                            return Err(EditorError::invalid("the mindmap label did not change"));
                        }
                        Ok(())
                    },
                )
            } else {
                let needs_quotes = label.chars().any(|ch| {
                    matches!(
                        ch,
                        '[' | ']' | '(' | ')' | '{' | '}' | '"' | '\'' | ':' | ','
                    ) || ch.is_whitespace()
                });
                let inner = scan::quote_or_plain(label, "a mindmap label", needs_quotes)?;
                let source_edit = SourceEdit {
                    range: node.label_range.clone(),
                    replacement: inner,
                };
                let expected = label.clone();
                let expected_key = node.key.clone();
                finish_edit(
                    source,
                    vec![source_edit],
                    describe(edit),
                    move |after, _| {
                        let DiagramDetails::Mindmap(view) = after.details() else {
                            return Err(EditorError::internal("mindmap view missing after edit"));
                        };
                        let found = view
                            .nodes
                            .iter()
                            .find(|node| node.key == expected_key)
                            .ok_or_else(|| EditorError::invalid("the mindmap node disappeared"))?;
                        if found.label != expected {
                            return Err(EditorError::invalid("the mindmap label did not change"));
                        }
                        Ok(())
                    },
                )
            }
        }
        MindmapEdit::SetNodeShape { key, shape } => {
            let index = resolve_node(&scanned, key)?;
            let node = &scanned.nodes[index];
            if node.shape == *shape {
                return Err(EditorError::invalid(
                    "the mindmap node already has that shape",
                ));
            }
            let suffix = node
                .suffix_range
                .as_ref()
                .and_then(|range| source.get(range.clone()).map(str::to_string))
                .unwrap_or_default();
            let shaped = node_text(
                node.explicit_id.as_ref().map(|(id, _)| id.as_str()),
                &node.label,
                *shape,
            )?;
            let replacement = format!("{shaped}{suffix}");
            let range = match &node.suffix_range {
                Some(suffix_range) => node.content_range.start..suffix_range.end,
                None => node.content_range.clone(),
            };
            let source_edit = SourceEdit { range, replacement };
            let expected_shape = shape.name().to_string();
            let expected_label = node.label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Mindmap(view) = after.details() else {
                        return Err(EditorError::internal("mindmap view missing after edit"));
                    };
                    let found = view
                        .nodes
                        .iter()
                        .find(|node| node.label == expected_label && node.shape == expected_shape)
                        .ok_or_else(|| {
                            EditorError::invalid("the mindmap node shape did not change")
                        })?;
                    let _ = found;
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn apply_generic(
    before: &Diagram,
    edit: &Edit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    match edit {
        Edit::AddNode { id, label, .. } => apply(
            before,
            &MindmapEdit::AddChild {
                parent: None,
                label: label.clone(),
                shape: MindmapShape::Default,
                id: if id.is_empty() {
                    None
                } else {
                    Some(id.clone())
                },
            },
            source,
        ),
        Edit::DeleteNode { id } => {
            apply(before, &MindmapEdit::DeleteNode { key: id.clone() }, source)
        }
        Edit::RenameNode { id, label } => apply(
            before,
            &MindmapEdit::RenameNode {
                key: id.clone(),
                label: label.clone(),
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "use MindmapEdit::SetNodeShape for mindmap shapes",
        )),
        _ => Err(EditorError::unsupported(
            "this edit is not available for mindmaps",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Mindmap(view) = diagram.details() else {
        return None;
    };
    let node = view
        .nodes
        .iter()
        .find(|node| node.key == key || node.id == key)?;
    Some(FormSpec {
        target: node.key.clone(),
        title: format!("Mindmap node {}", node.label),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: node.label.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "shape".to_string(),
                label: "Shape".to_string(),
                value: node.shape.clone(),
                kind: FieldKind::Choice(
                    ["Default", "Rect", "Rounded", "Circle", "Hexagon"]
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

pub(crate) fn form_edit(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Mindmap(view) = diagram.details() else {
        return Err(EditorError::internal("mindmap view missing"));
    };
    let node = view
        .nodes
        .iter()
        .find(|node| node.key == key || node.id == key)
        .ok_or_else(|| EditorError::not_found(format!("mindmap node '{key}' was not found")))?;
    let label = optional_form_value(values, "label").unwrap_or_else(|| node.label.clone());
    let shape_text = optional_form_value(values, "shape").unwrap_or_else(|| node.shape.clone());
    let shape = match shape_text.trim() {
        "Default" | "default" => MindmapShape::Default,
        "Rect" | "rect" => MindmapShape::Rect,
        "Rounded" | "rounded" => MindmapShape::Rounded,
        "Circle" | "circle" => MindmapShape::Circle,
        "Hexagon" | "hexagon" => MindmapShape::Hexagon,
        other => {
            return Err(EditorError::invalid(format!(
                "unknown mindmap shape '{other}'"
            )));
        }
    };
    if label != node.label {
        return Ok(Edit::Kind(KindEdit::Mindmap(MindmapEdit::RenameNode {
            key: node.key.clone(),
            label,
        })));
    }
    if shape_text != node.shape {
        return Ok(Edit::Kind(KindEdit::Mindmap(MindmapEdit::SetNodeShape {
            key: node.key.clone(),
            shape,
        })));
    }
    Err(EditorError::invalid("the mindmap node did not change"))
}
