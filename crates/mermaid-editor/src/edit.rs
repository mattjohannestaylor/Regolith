//! Targeted edits of Mermaid source text (D164, `REQ-DGM-6`).
//!
//! Edits never reformat or rewrite the whole diagram: each one returns byte ranges in the original
//! source together with their replacement text, so a GPUI text buffer can apply the same deltas and
//! keep undo, cursor positions and the rest of the note byte-exact.

use std::ops::Range;

use mermaid_rs_renderer::{Direction, NodeShape};

use crate::error::EditorError;
use crate::kinds::{self, KindEdit};
use crate::model::{self, Diagram, supports_source_node_edits};
use crate::parse;
use crate::source;

/// The same input caps the render backend applies before layout (1,000,000 bytes, 100,000 lines).
pub const MAX_SOURCE_BYTES: usize = 1_000_000;
pub const MAX_SOURCE_LINES: usize = 100_000;

fn check_source_caps(source: &str) -> Result<(), EditorError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(EditorError::unsupported(format!(
            "the Mermaid source is {} bytes, above the {MAX_SOURCE_BYTES}-byte editor limit; edit large diagrams in the source box only",
            source.len()
        )));
    }
    if source.lines().count() > MAX_SOURCE_LINES {
        return Err(EditorError::unsupported(format!(
            "the Mermaid source has more than {MAX_SOURCE_LINES} lines, above the editor limit; edit large diagrams in the source box only"
        )));
    }
    Ok(())
}

/// A replacement of one byte range in the source. Ranges are half-open UTF-8 byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEdit {
    pub range: Range<usize>,
    pub replacement: String,
}

/// The new source, the deltas that produced it and a short human-readable description.
#[derive(Debug, Clone)]
pub struct ApplyResult {
    pub source: String,
    pub edits: Vec<SourceEdit>,
    pub description: String,
}

/// One visual action expressed as Mermaid source text.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    AddNode {
        id: String,
        label: String,
        shape: NodeShape,
    },
    /// Create a new node and connect `from` to it in one edit (the visual editor's drag-to-spawn
    /// socket). Flowchart writes one `from --> new[label]` statement; relation-capable kinds
    /// compose their own add-item and add-relation edits and return them as one undo step.
    AddConnectedNode {
        from: String,
        id: String,
        label: String,
        shape: NodeShape,
    },
    DeleteNode {
        id: String,
    },
    RenameNode {
        id: String,
        label: String,
    },
    SetNodeShape {
        id: String,
        shape: NodeShape,
    },
    AddEdge {
        from: String,
        to: String,
        label: Option<String>,
    },
    DeleteEdge {
        from: String,
        to: String,
    },
    SetEdgeLabel {
        from: String,
        to: String,
        label: Option<String>,
    },
    SetDirection {
        direction: Direction,
    },
    SetTitle {
        title: String,
    },
    /// A chart-style key/value property, e.g. `title`, `direction` or `x-axis`.
    SetProperty {
        key: String,
        value: String,
    },
    /// A kind-specific structured edit (guimermaid ticket).
    Kind(KindEdit),
}

/// Replay source edits against the text they were computed from. Out-of-range or overlapping
/// ranges are ignored rather than panicking; the editor model produces disjoint, in-range edits.
pub fn apply_source_edits(source: &str, edits: &[SourceEdit]) -> String {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|edit| edit.range.start);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    for edit in sorted {
        let start = edit.range.start.min(source.len());
        let end = edit.range.end.min(source.len()).max(start);
        if !source.is_char_boundary(start) || !source.is_char_boundary(end) || start < cursor {
            continue;
        }
        output.push_str(&source[cursor..start]);
        output.push_str(&edit.replacement);
        cursor = end;
    }
    output.push_str(&source[cursor..]);
    output
}

/// Apply several edits in order. Each returned [`SourceEdit`] uses the byte offsets of the source
/// it was applied to; `source` is the final text.
pub fn apply_edits(source: &str, edits: &[Edit]) -> Result<ApplyResult, EditorError> {
    let mut text = source.to_string();
    let mut all = Vec::new();
    let mut descriptions = Vec::new();
    for edit in edits {
        let result = apply_edit(&text, edit)?;
        all.extend(result.edits);
        descriptions.push(result.description);
        text = result.source;
    }
    Ok(ApplyResult {
        source: text,
        edits: all,
        description: descriptions.join("; "),
    })
}

/// Apply one edit and reparse, refusing edits that cannot be expressed or did not take effect.
pub fn apply_edit(source: &str, edit: &Edit) -> Result<ApplyResult, EditorError> {
    check_source_caps(source)?;
    let before = parse(source)?;
    validate_arguments(edit)?;

    if let Edit::Kind(kind_edit) = edit {
        return kinds::apply_kind_edit(&before, kind_edit, source);
    }
    if let Edit::AddConnectedNode {
        from,
        id,
        label,
        shape,
    } = edit
        && before.kind != mermaid_rs_renderer::DiagramKind::Flowchart
    {
        return apply_connected_node_kind(source, from, id, label, *shape);
    }
    if before.kind != mermaid_rs_renderer::DiagramKind::Flowchart {
        return match edit {
            Edit::SetDirection { direction } => {
                kinds::apply_set_direction(&before, *direction, source)
            }
            Edit::SetTitle { title } => kinds::apply_set_title(&before, title, source),
            Edit::SetProperty { key, value } => {
                kinds::apply_set_property(&before, key, value, source)
            }
            other => kinds::apply_generic_edit(&before, other, source),
        };
    }

    let (new_source, edits, description) = match edit {
        Edit::AddNode { id, label, shape } => add_node(&before, id, label, *shape)?,
        Edit::AddConnectedNode {
            from,
            id,
            label,
            shape,
        } => add_connected_node(&before, from, id, label, *shape)?,
        Edit::DeleteNode { id } => delete_node(&before, id)?,
        Edit::RenameNode { id, label } => rename_node(&before, id, label)?,
        Edit::SetNodeShape { id, shape } => set_node_shape(&before, id, *shape)?,
        Edit::AddEdge { from, to, label } => add_edge(&before, from, to, label.as_deref())?,
        Edit::DeleteEdge { from, to } => delete_edge(&before, from, to)?,
        Edit::SetEdgeLabel { from, to, label } => {
            set_edge_label(&before, from, to, label.as_deref())?
        }
        Edit::SetDirection { direction } => set_direction(&before, *direction)?,
        Edit::SetTitle { title } => set_title(&before, title)?,
        Edit::SetProperty { key, value } => {
            if key == "title" {
                set_title(&before, value)?
            } else if key == "direction" {
                let direction = parse_direction_value(value)
                    .ok_or_else(|| EditorError::invalid(format!("unknown direction '{value}'")))?;
                set_direction(&before, direction)?
            } else {
                set_property(&before, key, value)?
            }
        }
        Edit::Kind(_) => unreachable!("kind edits returned above"),
    };

    let after = parse(&new_source).map_err(|err| {
        EditorError::invalid(format!("the edit would make the diagram invalid: {err}"))
    })?;
    verify(edit, &after, &new_source)?;
    Ok(ApplyResult {
        source: new_source,
        edits,
        description,
    })
}

fn validate_arguments(edit: &Edit) -> Result<(), EditorError> {
    let id_ok =
        |id: &str| !id.is_empty() && id.chars().all(|ch| !ch.is_whitespace() && !ch.is_control());
    match edit {
        Edit::AddNode { id, label, .. } => {
            if !id_ok(id) {
                return Err(EditorError::invalid(
                    "a node id must be a single non-empty word",
                ));
            }
            if label.is_empty() {
                return Err(EditorError::invalid("a node label must not be empty"));
            }
        }
        Edit::AddConnectedNode {
            from, id, label, ..
        } => {
            if !id_ok(from) || !id_ok(id) {
                return Err(EditorError::invalid(
                    "node and endpoint ids must be single non-empty words",
                ));
            }
            if label.is_empty() {
                return Err(EditorError::invalid("a node label must not be empty"));
            }
        }
        Edit::DeleteNode { id } | Edit::RenameNode { id, .. } | Edit::SetNodeShape { id, .. } => {
            if !id_ok(id) {
                return Err(EditorError::invalid(
                    "a node id must be a single non-empty word",
                ));
            }
        }
        Edit::AddEdge { from, to, .. }
        | Edit::DeleteEdge { from, to }
        | Edit::SetEdgeLabel { from, to, .. } => {
            if !id_ok(from) || !id_ok(to) {
                return Err(EditorError::invalid(
                    "edge endpoints must be non-empty words",
                ));
            }
        }
        Edit::SetTitle { title } => {
            if title.is_empty() || title.contains(['\n', '\r']) {
                return Err(EditorError::invalid("a title must be one non-empty line"));
            }
        }
        Edit::SetProperty { key, value } => {
            if key.is_empty()
                || !key
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
            {
                return Err(EditorError::invalid(
                    "a property key must be a non-empty word",
                ));
            }
            if value.contains(['\n', '\r']) {
                return Err(EditorError::invalid("a property value must be one line"));
            }
        }
        Edit::SetDirection { .. } => {}
        Edit::Kind(_) => {}
    }
    Ok(())
}

fn verify(edit: &Edit, after: &Diagram, new_source: &str) -> Result<(), EditorError> {
    let ok = match edit {
        Edit::AddNode { id, label, shape } => after
            .node(id)
            .is_some_and(|node| &node.label == label && node.shape == *shape),
        Edit::AddConnectedNode {
            from,
            id,
            label,
            shape,
        } => {
            let node_ok = if after.kind == mermaid_rs_renderer::DiagramKind::Flowchart {
                after
                    .node(id)
                    .is_some_and(|node| &node.label == label && node.shape == *shape)
            } else {
                after.node(id).is_some() || after.details().has_key(id)
            };
            node_ok && connected_edge_present(after, from, id)
        }
        Edit::DeleteNode { id } => {
            after.node(id).is_none()
                && after
                    .edges
                    .iter()
                    .all(|edge| edge.from != *id && edge.to != *id)
        }
        Edit::RenameNode { id, label } => after.node(id).is_some_and(|node| &node.label == label),
        Edit::SetNodeShape { id, shape } => after.node(id).is_some_and(|node| node.shape == *shape),
        Edit::AddEdge { from, to, label } => after.edges.iter().any(|edge| {
            edge.from == *from
                && edge.to == *to
                && label
                    .as_deref()
                    .is_none_or(|expected| edge.label.as_deref() == Some(expected))
        }),
        Edit::DeleteEdge { from, to } => after
            .edges
            .iter()
            .all(|edge| edge.from != *from || edge.to != *to),
        Edit::SetEdgeLabel { from, to, label } => after.edges.iter().any(|edge| {
            edge.from == *from && edge.to == *to && edge.label.as_deref() == label.as_deref()
        }),
        Edit::SetDirection { direction } => after.direction == *direction,
        Edit::SetTitle { title } => title_is_present(after, new_source, title),
        Edit::SetProperty { key, value } => {
            if key == "title" {
                title_is_present(after, new_source, value)
            } else if key == "direction" {
                parse_direction_value(value).is_some_and(|expected| after.direction == expected)
            } else {
                after
                    .chart_properties()
                    .iter()
                    .any(|property| property.key == *key && property.value == *value)
            }
        }
        Edit::Kind(_) => false,
    };
    if ok {
        Ok(())
    } else {
        Err(EditorError::invalid(format!(
            "the edit '{edit:?}' did not take effect in the source"
        )))
    }
}

fn title_is_present(diagram: &Diagram, source: &str, title: &str) -> bool {
    diagram.chart().title.as_deref() == Some(title)
        || source.lines().any(|line| {
            let line = line.trim();
            line == format!("title {title}") || line == format!("title: {title}")
        })
}

fn node_edit_guard(diagram: &Diagram, operation: &str) -> Result<(), EditorError> {
    if supports_source_node_edits(diagram.kind) {
        Ok(())
    } else {
        Err(EditorError::unsupported(format!(
            "{operation} is not expressible in {:?} Mermaid source; chart-shaped and other kinds need their own visual edit controls",
            diagram.kind
        )))
    }
}

fn add_node(
    diagram: &Diagram,
    id: &str,
    label: &str,
    shape: NodeShape,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "adding a node")?;
    if diagram.node(id).is_some() {
        return Err(EditorError::invalid(format!("node '{id}' already exists")));
    }
    let at = model::header_end(&diagram.source);
    let text = insert_text(
        &diagram.source,
        at,
        &format!("  {}\n", node_syntax(id, label, shape)?),
    );
    Ok((
        apply_source_edits(&diagram.source, &[edit_at(at, text.clone())]),
        vec![edit_at(at, text)],
        format!("add node {id}"),
    ))
}

fn add_connected_node(
    diagram: &Diagram,
    from: &str,
    id: &str,
    label: &str,
    shape: NodeShape,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "adding a connected node")?;
    if diagram.node(from).is_none() {
        return Err(EditorError::not_found(format!(
            "source node '{from}' was not found"
        )));
    }
    if diagram.node(id).is_some() {
        return Err(EditorError::invalid(format!("node '{id}' already exists")));
    }
    let at = after_last_statement(&diagram.source);
    let target = node_syntax(id, label, shape)?;
    let text = insert_text(&diagram.source, at, &format!("  {from} --> {target}\n"));
    let edits = vec![edit_at(at, text)];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("add node {id} connected to {from}"),
    ))
}

/// Non-Flowchart relation kinds compose their existing add-item and add-relation edits. Both are
/// verified on their own; the second edit's ranges are translated back through the first so the
/// returned `edits` still replay from the original source exactly.
fn apply_connected_node_kind(
    source: &str,
    from: &str,
    id: &str,
    label: &str,
    shape: NodeShape,
) -> Result<ApplyResult, EditorError> {
    let first = apply_edit(
        source,
        &Edit::AddNode {
            id: id.to_string(),
            label: label.to_string(),
            shape,
        },
    )?;
    let second = apply_edit(
        &first.source,
        &Edit::AddEdge {
            from: from.to_string(),
            to: id.to_string(),
            label: None,
        },
    )?;
    let after = parse(&second.source)?;
    let node_ok = after.node(id).is_some() || after.details().has_key(id);
    if !(node_ok && connected_edge_present(&after, from, id)) {
        return Err(EditorError::invalid(format!(
            "adding node '{id}' connected to '{from}' did not take effect in the source"
        )));
    }
    let mut edits = first.edits.clone();
    for edit in &second.edits {
        edits.push(SourceEdit {
            range: translate_range(edit.range.clone(), &first.edits),
            replacement: edit.replacement.clone(),
        });
    }
    edits.sort_by_key(|edit| edit.range.start);
    if apply_source_edits(source, &edits) != second.source {
        // The two inserts fell inside each other's replacement text; one minimal byte-range
        // replacement still maps the original source to the result exactly.
        edits = vec![diff_source_edit(source, &second.source)];
    }
    Ok(ApplyResult {
        source: second.source,
        edits,
        description: format!("add node {id} connected to {from}"),
    })
}

fn connected_edge_present(after: &Diagram, from: &str, to: &str) -> bool {
    after
        .edges
        .iter()
        .any(|edge| edge.from.as_str() == from && edge.to.as_str() == to)
        || after.details().items().into_iter().any(|item| {
            let edge_from = item.field("from").or_else(|| item.field("left"));
            let edge_to = item.field("to").or_else(|| item.field("right"));
            edge_from == Some(from) && edge_to == Some(to)
        })
}

fn translate_range(
    range: std::ops::Range<usize>,
    first_edits: &[SourceEdit],
) -> std::ops::Range<usize> {
    std::ops::Range {
        start: translate_position(range.start, first_edits),
        end: translate_position(range.end, first_edits),
    }
}

fn translate_position(position: usize, first_edits: &[SourceEdit]) -> usize {
    let mut delta: isize = 0;
    for edit in first_edits {
        let old_len = edit.range.end - edit.range.start;
        let new_len = edit.replacement.len();
        let intermediate_start = (edit.range.start as isize + delta).max(0) as usize;
        let intermediate_end = intermediate_start + new_len;
        if position <= intermediate_start {
            return (position as isize - delta).max(0) as usize;
        }
        if position < intermediate_end {
            return edit.range.start;
        }
        delta += new_len as isize - old_len as isize;
    }
    (position as isize - delta).max(0) as usize
}

fn diff_source_edit(old: &str, new: &str) -> SourceEdit {
    let mut prefix = 0;
    let limit = old.len().min(new.len());
    while prefix < limit && old.as_bytes()[prefix] == new.as_bytes()[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old.as_bytes()[old.len() - 1 - suffix] == new.as_bytes()[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix))
    {
        suffix -= 1;
    }
    SourceEdit {
        range: prefix..old.len() - suffix,
        replacement: new[prefix..new.len() - suffix].to_string(),
    }
}

/// The edits that take `cuts` out of one statement and leave the rest as statements of their own. A
/// bare id is left out when `kept_elsewhere` says that another statement still has that node.
fn cut_statement(
    source: &str,
    segment: source::Segment,
    mut cuts: Vec<std::ops::Range<usize>>,
    kept_elsewhere: &dyn Fn(&str) -> bool,
) -> Result<Vec<SourceEdit>, EditorError> {
    if source::top_level_byte(source, segment, b'&') {
        return Err(EditorError::unsupported(
            "a statement that joins nodes with '&' can only be edited in the source",
        ));
    }
    cuts.sort_by_key(|cut| cut.start);
    cuts.push(segment.end..segment.end);
    let mut kept: Vec<std::ops::Range<usize>> = Vec::new();
    let mut from = segment.start;
    for cut in cuts {
        let text = source.get(from..cut.start.max(from)).unwrap_or("");
        let piece = text.trim();
        let bare = piece
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !piece.is_empty() && !(bare && kept_elsewhere(piece)) {
            let start = from + (text.len() - text.trim_start().len());
            kept.push(start..start + piece.len());
        }
        from = from.max(cut.end);
    }
    let (Some(first), Some(last)) = (kept.first().cloned(), kept.last().cloned()) else {
        return Ok(vec![SourceEdit {
            range: source::removal_range(source, segment),
            replacement: String::new(),
        }]);
    };
    let line_start = source[..segment.start].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = source[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut edits = vec![SourceEdit {
        range: segment.start..first.start,
        replacement: String::new(),
    }];
    for pair in kept.windows(2) {
        edits.push(SourceEdit {
            range: pair[0].end..pair[1].start,
            replacement: format!("{newline}{indent}"),
        });
    }
    edits.push(SourceEdit {
        range: last.end..segment.end,
        replacement: String::new(),
    });
    edits.retain(|edit| !edit.range.is_empty());
    Ok(edits)
}

fn delete_node(
    diagram: &Diagram,
    id: &str,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "deleting a node")?;
    let tokens = source::node_tokens(&diagram.source, id);
    let edge_tokens = source::edges(&diagram.source);
    let mut edits = Vec::new();
    let mut touched: Vec<source::Segment> = Vec::new();
    for segment in source::segments(&diagram.source) {
        // A declaration begins its statement. An id that merely occurs inside another node's
        // label (`A[see B here]`) also produces a token; counting it would delete A's line
        // along with B's, and the reparse check cannot tell that loss apart from success.
        let declares = tokens
            .iter()
            .any(|token| token.whole.start == segment.start && token.whole.end <= segment.end);
        let links = edge_tokens
            .iter()
            .any(|edge| edge.segment.start == segment.start && (edge.from == id || edge.to == id));
        if declares || links {
            touched.push(segment);
        }
    }
    let kept_elsewhere = |bare: &str| {
        source::segments(&diagram.source).iter().any(|segment| {
            !touched.iter().any(|t| t.start == segment.start)
                && source::node_tokens(&diagram.source, bare)
                    .iter()
                    .any(|token| source::at_top_level(&diagram.source, *segment, token.whole.start))
        })
    };
    for segment in &touched {
        // What goes is the node itself and the arrows that touch it. The rest of the statement
        // belongs to other nodes: `A[Start] --> B` still declares A (E9).
        let mut cuts: Vec<std::ops::Range<usize>> = tokens
            .iter()
            .filter(|t| source::at_top_level(&diagram.source, *segment, t.whole.start))
            .map(|t| t.whole.start..source::class_end(&diagram.source, t.whole.end))
            .collect();
        cuts.extend(
            edge_tokens
                .iter()
                .filter(|e| e.segment.start == segment.start && (e.from == id || e.to == id))
                .map(|e| e.arrow.clone()),
        );
        edits.extend(cut_statement(
            &diagram.source,
            *segment,
            cuts,
            &kept_elsewhere,
        )?);
    }

    if edits.is_empty() {
        if diagram.node(id).is_some() {
            return Err(EditorError::unsupported(format!(
                "node '{id}' has no declaration or statement in the source"
            )));
        }
        return Err(EditorError::not_found(format!("node '{id}' was not found")));
    }
    let new_source = apply_source_edits(&diagram.source, &edits);
    Ok((new_source, edits, format!("delete node {id}")))
}

fn rename_node(
    diagram: &Diagram,
    id: &str,
    label: &str,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "renaming a node")?;
    let node = diagram
        .node(id)
        .ok_or_else(|| EditorError::not_found(format!("node '{id}' was not found")))?;
    let shape = node.shape;
    let (source, edits) = replace_node(diagram, id, label, shape)?;
    Ok((source, edits, format!("rename node {id}")))
}

fn set_node_shape(
    diagram: &Diagram,
    id: &str,
    shape: NodeShape,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "changing a node shape")?;
    let node = diagram
        .node(id)
        .ok_or_else(|| EditorError::not_found(format!("node '{id}' was not found")))?;
    let label = node.label.clone();
    let (source, edits) = replace_node(diagram, id, &label, shape)?;
    Ok((source, edits, format!("set shape of node {id}")))
}

fn replace_node(
    diagram: &Diagram,
    id: &str,
    label: &str,
    shape: NodeShape,
) -> Result<(String, Vec<SourceEdit>), EditorError> {
    let tokens = source::node_tokens(&diagram.source, id);
    // Prefer a declaration-shaped token that begins a statement; an id occurring inside another
    // node's label is a token too, and choosing it would rename the wrong text. The fallbacks
    // keep chained forms (`X --> A[label]`) working, and the caller's reparse check refuses an
    // edit that did not land on the node it meant.
    let segments = source::segments(&diagram.source);
    let starts = |token: &source::NodeToken| {
        segments
            .iter()
            .any(|segment| segment.start == token.whole.start)
    };
    let token = tokens
        .iter()
        .find(|token| token.has_shape && starts(token))
        .or_else(|| tokens.iter().find(|token| starts(token)))
        .or_else(|| tokens.iter().find(|token| token.has_shape))
        .or_else(|| tokens.first())
        .ok_or_else(|| {
            EditorError::unsupported(format!("node '{id}' has no declaration in the source"))
        })?;
    let replacement = node_syntax(id, label, shape)?;
    let edits = vec![SourceEdit {
        range: token.whole.clone(),
        replacement,
    }];
    Ok((apply_source_edits(&diagram.source, &edits), edits))
}

fn add_edge(
    diagram: &Diagram,
    from: &str,
    to: &str,
    label: Option<&str>,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "adding an edge")?;
    for id in [from, to] {
        if diagram.node(id).is_none() {
            return Err(EditorError::not_found(format!(
                "endpoint '{id}' was not found"
            )));
        }
    }
    let at = after_last_statement(&diagram.source);
    let arrow = match label {
        Some(label) => format!(" -->|{}| ", escape_label(label)),
        None => " --> ".to_string(),
    };
    let text = insert_text(&diagram.source, at, &format!("  {from}{arrow}{to}\n"));
    let edits = vec![edit_at(at, text)];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("add edge {from} -> {to}"),
    ))
}

fn delete_edge(
    diagram: &Diagram,
    from: &str,
    to: &str,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "deleting an edge")?;
    let edges: Vec<_> = source::edges(&diagram.source)
        .into_iter()
        .filter(|edge| edge.from == from && edge.to == to)
        .collect();
    let edge = edges
        .first()
        .ok_or_else(|| EditorError::not_found(format!("edge {from} -> {to} was not found")))?;
    let siblings = edges
        .iter()
        .filter(|other| other.segment.start == edge.segment.start)
        .count();
    if siblings > 1
        || source::edges(&diagram.source)
            .iter()
            .filter(|other| other.segment.start == edge.segment.start)
            .count()
            > 1
    {
        return Err(EditorError::unsupported(
            "an edge that shares a statement with other edges cannot be deleted individually",
        ));
    }
    let own = edge.segment;
    let kept_elsewhere = |bare: &str| {
        source::segments(&diagram.source).iter().any(|segment| {
            segment.start != own.start
                && source::node_tokens(&diagram.source, bare)
                    .iter()
                    .any(|token| source::at_top_level(&diagram.source, *segment, token.whole.start))
        })
    };
    let edits = cut_statement(
        &diagram.source,
        own,
        vec![edge.arrow.clone()],
        &kept_elsewhere,
    )?;
    let new_source = apply_source_edits(&diagram.source, &edits);
    Ok((new_source, edits, format!("delete edge {from} -> {to}")))
}

fn set_edge_label(
    diagram: &Diagram,
    from: &str,
    to: &str,
    label: Option<&str>,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    node_edit_guard(diagram, "changing an edge label")?;
    let source_edges = source::edges(&diagram.source);
    let edge = source_edges
        .iter()
        .find(|edge| edge.from == from && edge.to == to)
        .ok_or_else(|| EditorError::not_found(format!("edge {from} -> {to} was not found")))?;
    let edit = if edge.mid_label {
        let replacement = match label {
            Some(label) => format!("-- {} -->", escape_label(label)),
            None => "-->".to_string(),
        };
        SourceEdit {
            range: edge.arrow.clone(),
            replacement,
        }
    } else if let Some(full) = &edge.label_full {
        SourceEdit {
            range: full.clone(),
            replacement: label
                .map_or_else(String::new, |label| format!("|{}|", escape_label(label))),
        }
    } else if let Some(label) = label {
        edit_at(edge.arrow.end, format!("|{}|", escape_label(label)))
    } else {
        return Err(EditorError::invalid("the edge has no label to remove"));
    };
    let edits = vec![edit];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("set label of edge {from} -> {to}"),
    ))
}

fn set_direction(
    diagram: &Diagram,
    direction: Direction,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    let token = direction_token(direction);
    let edit = if let Some((_, value)) = source::property_line(&diagram.source, "direction") {
        SourceEdit {
            range: value,
            replacement: token.to_string(),
        }
    } else if let Some(range) = source::header_direction(&diagram.source) {
        SourceEdit {
            range,
            replacement: token.to_string(),
        }
    } else if matches!(
        diagram.kind,
        mermaid_rs_renderer::DiagramKind::Flowchart
            | mermaid_rs_renderer::DiagramKind::Timeline
            | mermaid_rs_renderer::DiagramKind::GitGraph
    ) {
        let at = model::header_end(&diagram.source);
        edit_at(
            at,
            insert_text(&diagram.source, at, &format!("  direction {token}\n")),
        )
    } else {
        return Err(EditorError::unsupported(format!(
            "direction is not editable in {:?} Mermaid source",
            diagram.kind
        )));
    };
    let edits = vec![edit];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("set direction {token}"),
    ))
}

fn set_title(
    diagram: &Diagram,
    title: &str,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    let edit = if let Some((_, value)) = source::property_line(&diagram.source, "title") {
        SourceEdit {
            range: value,
            replacement: title.to_string(),
        }
    } else {
        let at = model::header_end(&diagram.source);
        edit_at(
            at,
            insert_text(&diagram.source, at, &format!("  title {title}\n")),
        )
    };
    let edits = vec![edit];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("set title '{title}'"),
    ))
}

fn set_property(
    diagram: &Diagram,
    key: &str,
    value: &str,
) -> Result<(String, Vec<SourceEdit>, String), EditorError> {
    let Some((_, range)) = source::property_line(&diagram.source, key) else {
        return Err(EditorError::unsupported(format!(
            "property '{key}' is not present in this {:?} source and cannot be added safely",
            diagram.kind
        )));
    };
    let edits = vec![SourceEdit {
        range,
        replacement: value.to_string(),
    }];
    Ok((
        apply_source_edits(&diagram.source, &edits),
        edits,
        format!("set {key} = {value}"),
    ))
}

fn node_syntax(id: &str, label: &str, shape: NodeShape) -> Result<String, EditorError> {
    let label = escape_label(label);
    let syntax = match shape {
        NodeShape::Rectangle => format!("[{label}]"),
        NodeShape::RoundRect => format!("({label})"),
        NodeShape::Stadium => format!("([{label}])"),
        NodeShape::Subroutine => format!("[[{label}]]"),
        NodeShape::Cylinder => format!("[({label})]"),
        NodeShape::Circle => format!("(({label}))"),
        NodeShape::DoubleCircle => format!("((({label})))"),
        NodeShape::Diamond => format!("{{{label}}}"),
        NodeShape::Hexagon => format!("{{{{{label}}}}}"),
        NodeShape::Parallelogram => format!("[/{label}/]"),
        NodeShape::ParallelogramAlt => format!("[\\{label}\\]"),
        NodeShape::Trapezoid => format!("[/{label}\\]"),
        NodeShape::TrapezoidAlt => format!("[\\{label}/]"),
        NodeShape::Asymmetric => format!(">{label}]"),
        other => {
            return Err(EditorError::invalid(format!(
                "the {other:?} shape has no flowchart source syntax; choose a shape Mermaid can write"
            )));
        }
    };
    Ok(format!("{id}{syntax}"))
}

fn escape_label(label: &str) -> String {
    if label.chars().any(|ch| {
        matches!(
            ch,
            '"' | '\'' | '[' | ']' | '(' | ')' | '{' | '}' | '|' | '\n' | '\r'
        )
    }) {
        format!("\"{}\"", label.replace('"', "'"))
    } else {
        label.to_string()
    }
}

fn parse_direction_value(text: &str) -> Option<Direction> {
    match text {
        "TD" | "TB" | "top-down" => Some(Direction::TopDown),
        "LR" | "left-right" => Some(Direction::LeftRight),
        "BT" | "bottom-top" => Some(Direction::BottomTop),
        "RL" | "right-left" => Some(Direction::RightLeft),
        _ => None,
    }
}

fn direction_token(direction: Direction) -> &'static str {
    match direction {
        Direction::TopDown => "TD",
        Direction::LeftRight => "LR",
        Direction::BottomTop => "BT",
        Direction::RightLeft => "RL",
    }
}

fn edit_at(at: usize, replacement: String) -> SourceEdit {
    SourceEdit {
        range: at..at,
        replacement,
    }
}

fn insert_text(source: &str, at: usize, text: &str) -> String {
    let inserted = insert_lines(source, at, text);
    // The new line ends the way the others in this source do.
    if source.contains("\r\n") {
        inserted.replace('\n', "\r\n")
    } else {
        inserted
    }
}

fn insert_lines(source: &str, at: usize, text: &str) -> String {
    if at > 0
        && source
            .get(..at)
            .is_some_and(|prefix| !prefix.ends_with('\n'))
    {
        format!("\n{text}")
    } else {
        text.to_string()
    }
}

fn after_last_statement(source: &str) -> usize {
    let statements = source::segments(source);
    let Some(last) = statements.last() else {
        return model::header_end(source);
    };
    let Some(line) = source::line_of(source, last.end) else {
        return model::header_end(source);
    };
    line.end + line_terminator_len(source, line.end)
}

fn line_terminator_len(source: &str, at: usize) -> usize {
    let bytes = source.as_bytes();
    let mut length = 0;
    if at < bytes.len() && bytes[at] == b'\r' {
        length += 1;
    }
    if at + length < bytes.len() && bytes[at + length] == b'\n' {
        length += 1;
    }
    length
}
