//! Mermaid state-diagram scanner and flat edits (composites/regions stay source-only).

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, SourceSpan, StateItem, StateNoteItem,
    StateTransitionItem, StateView,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateEndpoint {
    Start,
    End,
    State(String),
}

impl StateEndpoint {
    fn source_token(&self) -> String {
        match self {
            StateEndpoint::Start | StateEndpoint::End => "[*]".to_string(),
            StateEndpoint::State(id) => id.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    Normal,
    Choice,
    Fork,
    Join,
}

impl StateKind {
    fn token(self) -> Option<&'static str> {
        match self {
            StateKind::Normal => None,
            StateKind::Choice => Some("choice"),
            StateKind::Fork => Some("fork"),
            StateKind::Join => Some("join"),
        }
    }

    fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "choice" => Some(StateKind::Choice),
            "fork" => Some(StateKind::Fork),
            "join" => Some(StateKind::Join),
            "normal" | "none" | "" => Some(StateKind::Normal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateNoteSide {
    Left,
    Right,
}

impl StateNoteSide {
    fn keyword(self) -> &'static str {
        match self {
            StateNoteSide::Left => "left",
            StateNoteSide::Right => "right",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateEdit {
    AddState {
        id: String,
        label: Option<String>,
    },
    DeleteState {
        id: String,
    },
    RenameState {
        id: String,
        label: String,
    },
    SetStateKind {
        id: String,
        kind: StateKind,
    },
    AddDescription {
        id: String,
        text: String,
    },
    EditDescription {
        id: String,
        index: usize,
        text: String,
    },
    DeleteDescription {
        id: String,
        index: usize,
    },
    AddTransition {
        from: StateEndpoint,
        to: StateEndpoint,
        label: Option<String>,
        dotted: bool,
    },
    DeleteTransition {
        index: usize,
    },
    SetTransitionLabel {
        index: usize,
        label: Option<String>,
    },
    SetTransitionStyle {
        index: usize,
        dotted: bool,
    },
    AddNote {
        target: String,
        side: StateNoteSide,
        text: String,
    },
    DeleteNote {
        index: usize,
    },
    SetNoteText {
        index: usize,
        text: String,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
}

pub fn describe(edit: &StateEdit) -> String {
    match edit {
        StateEdit::AddState { id, .. } => format!("add state {id}"),
        StateEdit::DeleteState { id } => format!("delete state {id}"),
        StateEdit::RenameState { id, label } => format!("rename state {id} to {label}"),
        StateEdit::SetStateKind { id, kind } => {
            format!("set state {id} kind to {kind:?}")
        }
        StateEdit::AddDescription { id, .. } => format!("add description to state {id}"),
        StateEdit::EditDescription { id, index, .. } => {
            format!("edit description {index} of state {id}")
        }
        StateEdit::DeleteDescription { id, index } => {
            format!("delete description {index} of state {id}")
        }
        StateEdit::AddTransition { from, to, .. } => {
            format!(
                "add transition {} -> {}",
                from.source_token(),
                to.source_token()
            )
        }
        StateEdit::DeleteTransition { index } => format!("delete transition {index}"),
        StateEdit::SetTransitionLabel { index, .. } => {
            format!("set label of transition {index}")
        }
        StateEdit::SetTransitionStyle { index, .. } => {
            format!("set style of transition {index}")
        }
        StateEdit::AddNote { target, .. } => format!("add note for state {target}"),
        StateEdit::DeleteNote { index } => format!("delete note {index}"),
        StateEdit::SetNoteText { index, .. } => format!("edit note {index}"),
        StateEdit::SetDirection { direction } => format!("set direction {direction:?}"),
    }
}

#[derive(Debug, Clone)]
struct DescScan {
    line_range: Range<usize>,
    content_range: Range<usize>,
    text_range: Range<usize>,
    text: String,
    has_state_keyword: bool,
}

#[derive(Debug, Clone)]
struct StateScanEntry {
    id: String,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    alias_line: Option<(usize, Range<usize>)>, // line index, content range
    simple_line: Option<(usize, Range<usize>, Range<usize>)>, // line idx, line range, id token range
    descriptions: Vec<DescScan>,
    kind: StateKind,
    kind_range: Option<(Range<usize>, Range<usize>)>, // line range, inner << >> range
    declaration_line: Option<usize>,
}

#[derive(Debug, Clone)]
struct TransitionScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    from: StateEndpoint,
    to: StateEndpoint,
    arrow_range: Range<usize>,
    arrow: String,
    dotted: bool,
    label: Option<String>,
    label_range: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
struct NoteScan {
    line_index: usize,
    line_range: Range<usize>,
    side: StateNoteSide,
    target: String,
    text: String,
    text_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct StateScan {
    states: Vec<StateScanEntry>,
    transitions: Vec<TransitionScan>,
    notes: Vec<NoteScan>,
}

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let (stripped, _) = (
        scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent),
        line.start,
    );
    (stripped.trim_end(), line.start)
}

fn statement_range(line: &Line<'_>) -> Range<usize> {
    let (text, base) = effective(line);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return base..base;
    }
    let lead = text.len() - text.trim_start().len();
    base + lead..base + lead + trimmed.len()
}

/// Replace a `<<...>>` stereotype outside quotes with spaces so offsets stay intact, returning its
/// inner byte range and keyword.
fn strip_stereotype(
    text: &str,
    base: usize,
) -> (String, Option<(Range<usize>, Range<usize>, String)>) {
    let bytes = text.as_bytes();
    let mut quote: Option<u8> = None;
    let mut start = None;
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        let byte = bytes[index];
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            index += 1;
            continue;
        }
        if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if bytes[index] == b'<' && bytes[index + 1] == b'<' {
            start = Some(index);
            break;
        }
        index += 1;
    }
    let Some(open) = start else {
        return (text.to_string(), None);
    };
    let Some(close_rel) = text[open + 2..].find(">>") else {
        return (text.to_string(), None);
    };
    let close = open + 2 + close_rel;
    let keyword = text[open + 2..close].trim().to_string();
    let mut cleaned = text.as_bytes().to_vec();
    for byte in &mut cleaned[open..close + 2] {
        *byte = b' ';
    }
    let cleaned = String::from_utf8_lossy(&cleaned).into_owned();
    (
        cleaned,
        Some((
            base + open..base + close + 2,
            base + open + 2..base + close,
            keyword,
        )),
    )
}

fn strip_inline_classes(token: &str) -> (String, Option<usize>) {
    if let Some(idx) = token.find(":::") {
        (token[..idx].trim().to_string(), Some(idx))
    } else {
        (token.trim().to_string(), None)
    }
}

fn normalize_endpoint_token(raw: &str, left: bool) -> StateEndpoint {
    let token = raw.trim();
    let token = token.strip_prefix("state ").unwrap_or(token).trim();
    let (base, _) = strip_inline_classes(token);
    let base = scan::unquote(&base).to_string();
    if base == "[*]" || base == "*" {
        if left {
            StateEndpoint::Start
        } else {
            StateEndpoint::End
        }
    } else {
        StateEndpoint::State(base)
    }
}

const ARROWS: [&str; 8] = ["<-->", "<--", "-->", "<->", "->", "<-", "..>", "<.."];

fn scan(source: &str) -> StateScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut states: Vec<StateScanEntry> = Vec::new();
    let mut transitions = Vec::new();
    let mut notes = Vec::new();
    let mut skip_header = true;
    let mut brace_depth = 0i32;

    for line in &lines {
        let (effective_text, base) = effective(line);
        let trimmed = effective_text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower_trimmed = trimmed.to_ascii_lowercase();
        if skip_header && lower_trimmed.starts_with("statediagram") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        let content_start = base + (effective_text.len() - effective_text.trim_start().len());
        let content_range = content_start..content_start + trimmed.len();
        if lower_trimmed.starts_with("direction ")
            || lower_trimmed.starts_with("classdef ")
            || lower_trimmed.starts_with("class ")
            || lower_trimmed.starts_with("style ")
            || lower_trimmed.starts_with("linkstyle ")
            || lower_trimmed.starts_with("click ")
        {
            continue;
        }
        if trimmed == "}" {
            brace_depth = (brace_depth - 1).max(0);
            continue;
        }
        if brace_depth > 0 {
            if trimmed.ends_with('{') && trimmed.starts_with("state ") {
                brace_depth += 1;
            }
            continue;
        }
        if trimmed == "--" {
            continue;
        }
        if trimmed.ends_with('{') && trimmed.starts_with("state ") {
            brace_depth += 1;
            continue;
        }
        // Strip `<<stereotype>>` while preserving byte offsets.
        let (clean, stereo) = strip_stereotype(effective_text, base);
        let clean_trimmed = clean.trim();
        let clean_base = base + (clean.len() - clean.trim_start().len());
        let clean_range = clean_base..clean_base + clean_trimmed.len();
        if clean_trimmed.is_empty() {
            continue;
        }

        // Alias: state "Label" as id
        if let Some(rest) = clean_trimmed.strip_prefix("state ") {
            let rest_trim = rest.trim_start();
            if rest_trim.starts_with('"') {
                if let Some(rel) = rest_trim[1..].find('"') {
                    let close = 1 + rel;
                    let base_offset = clean_trimmed.len() - rest_trim.len();
                    let label_inner_start = clean_base + base_offset + 1;
                    let label_end = clean_base + base_offset + close;
                    let label = clean_trimmed
                        .get(base_offset + 1..base_offset + close)
                        .unwrap_or("")
                        .to_string();
                    let after = &rest_trim[close + 1..];
                    let after_trim = after.trim_start();
                    if after_trim.to_ascii_lowercase().starts_with("as ") {
                        let id_part = after_trim[3..].trim();
                        let (id, _) = strip_inline_classes(id_part);
                        if !id.is_empty() {
                            let idx = ensure_state(&mut states, &id);
                            let entry = &mut states[idx];
                            entry.label = Some(label);
                            entry.label_range = Some(label_inner_start..label_end);
                            entry.alias_line = Some((line.index, content_range.clone()));
                            entry.declaration_line = Some(line.index);
                            if let Some((_, inner, keyword)) = &stereo {
                                if let Some(kind) = StateKind::from_token(keyword) {
                                    entry.kind = kind;
                                }
                                entry.kind_range = Some((content_range.clone(), inner.clone()));
                            }
                            continue;
                        }
                    }
                }
            }
        }

        // Transitions before descriptions (mirrors the renderer's precedence).
        if let Some((arrow_pos, arrow)) = ARROWS
            .iter()
            .find_map(|arrow| clean_trimmed.find(arrow).map(|pos| (pos, *arrow)))
        {
            let left_raw = clean_trimmed[..arrow_pos].trim();
            let right_full = &clean_trimmed[arrow_pos + arrow.len()..];
            if !left_raw.is_empty() && !right_full.trim().is_empty() {
                let arrow_abs_start = clean_base + arrow_pos;
                let right_base_local = arrow_pos + arrow.len();
                let right_trimmed = right_full.trim();
                let (right_raw, label, label_range) = if let Some(colon) = right_full.find(':') {
                    let before = right_full[..colon].trim_end();
                    let label_part = right_full[colon + 1..].trim();
                    let label_lead =
                        right_full[colon + 1..].len() - right_full[colon + 1..].trim_start().len();
                    let label_start = clean_base + right_base_local + colon + 1 + label_lead;
                    let range = if label_part.is_empty() {
                        None
                    } else {
                        Some(label_start..label_start + label_part.len())
                    };
                    (
                        before.trim(),
                        if label_part.is_empty() {
                            None
                        } else {
                            Some(label_part.to_string())
                        },
                        range,
                    )
                } else {
                    (right_trimmed, None, None)
                };
                let from = normalize_endpoint_token(left_raw, true);
                let to = normalize_endpoint_token(right_raw, false);
                transitions.push(TransitionScan {
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    content_range: content_range.clone(),
                    from,
                    to,
                    arrow_range: arrow_abs_start..arrow_abs_start + arrow.len(),
                    arrow: arrow.to_string(),
                    dotted: arrow.contains(".."),
                    label,
                    label_range,
                });
                continue;
            }
        }

        // Note line.
        if let Some(rest) = clean_trimmed.strip_prefix("note ") {
            let rest_trim = rest.trim_start();
            let rest_offset = clean_trimmed.len() - rest_trim.len();
            let lower_rest = rest_trim.to_ascii_lowercase();
            let (side, target_part, side_offset) = if lower_rest.starts_with("left of ") {
                (StateNoteSide::Left, rest_trim[8..].trim_start(), 8)
            } else if lower_rest.starts_with("right of ") {
                (StateNoteSide::Right, rest_trim[9..].trim_start(), 9)
            } else {
                (StateNoteSide::Left, "", 0)
            };
            if !target_part.is_empty() {
                if let Some(colon) = target_part.find(':') {
                    let target = target_part[..colon].trim();
                    let text = target_part[colon + 1..].trim();
                    if !target.is_empty() && !text.is_empty() {
                        let text_lead = target_part[colon + 1..].len()
                            - target_part[colon + 1..].trim_start().len();
                        let text_abs =
                            clean_base + rest_offset + side_offset + colon + 1 + text_lead;
                        ensure_state(&mut states, target);
                        notes.push(NoteScan {
                            line_index: line.index,
                            line_range: line.start..line.full_end,
                            side,
                            target: target.to_string(),
                            text: text.to_string(),
                            text_range: text_abs..text_abs + text.len(),
                        });
                        continue;
                    }
                }
            }
        }

        // Description: [state] id : text
        if let Some((id, desc, desc_range, id_has_state)) =
            parse_description(clean_trimmed, clean_base, clean_range.clone())
        {
            let idx = ensure_state(&mut states, &id);
            let entry = &mut states[idx];
            if let Some((_, inner, keyword)) = &stereo {
                if let Some(kind) = StateKind::from_token(keyword) {
                    entry.kind = kind;
                }
                entry.kind_range = Some((content_range.clone(), inner.clone()));
            }
            entry.descriptions.push(DescScan {
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                text_range: desc_range,
                text: desc,
                has_state_keyword: id_has_state,
            });
            entry.declaration_line.get_or_insert(line.index);
            continue;
        }

        // Simple: state id
        if let Some(rest) = clean_trimmed.strip_prefix("state ") {
            let rest_trim = rest.trim_start();
            if !rest_trim.is_empty() && !rest_trim.contains('{') {
                let id_part = rest_trim.split_whitespace().next().unwrap_or("");
                let (id, class_at) = strip_inline_classes(id_part);
                if !id.is_empty() {
                    let id_lead = rest_trim.len() - rest_trim.trim_start().len();
                    let id_abs = clean_base + (clean_trimmed.len() - rest_trim.len()) + id_lead;
                    let idx = ensure_state(&mut states, &id);
                    let entry = &mut states[idx];
                    entry.simple_line =
                        Some((line.index, content_range.clone(), id_abs..id_abs + id.len()));
                    entry.declaration_line.get_or_insert(line.index);
                    if let Some((_, inner, keyword)) = &stereo {
                        if let Some(kind) = StateKind::from_token(keyword) {
                            entry.kind = kind;
                        }
                        entry.kind_range = Some((content_range.clone(), inner.clone()));
                    }
                    let _ = (class_at, brace_depth);
                    continue;
                }
            }
        }
    }

    StateScan {
        states,
        transitions,
        notes,
    }
}

fn ensure_state(states: &mut Vec<StateScanEntry>, id: &str) -> usize {
    if let Some(idx) = states.iter().position(|state| state.id == id) {
        return idx;
    }
    states.push(StateScanEntry {
        id: id.to_string(),
        label: None,
        label_range: None,
        alias_line: None,
        simple_line: None,
        descriptions: Vec::new(),
        kind: StateKind::Normal,
        kind_range: None,
        declaration_line: None,
    });
    states.len() - 1
}

fn parse_description(
    text: &str,
    base: usize,
    content_range: Range<usize>,
) -> Option<(String, String, Range<usize>, bool)> {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("note ") {
        return None;
    }
    let (rest, has_state) = if let Some(rest) = text.strip_prefix("state ") {
        (rest.trim_start(), true)
    } else {
        (text, false)
    };
    if rest.to_ascii_lowercase().contains(" as ") {
        return None;
    }
    let rest_lead = text.len() - rest.len();
    // Find colon skipping `:::` inline classes.
    let bytes = rest.as_bytes();
    let mut idx = 0usize;
    let mut colon = None;
    while idx < bytes.len() {
        if bytes[idx] == b':' {
            if idx + 2 < bytes.len() && bytes[idx + 1] == b':' && bytes[idx + 2] == b':' {
                idx += 3;
                continue;
            }
            colon = Some(idx);
            break;
        }
        idx += 1;
    }
    let colon = colon?;
    let id_part = rest[..colon].trim();
    let desc = rest[colon + 1..].trim();
    if id_part.is_empty() || desc.is_empty() {
        return None;
    }
    let (id, _) = strip_inline_classes(id_part);
    if id.is_empty() {
        return None;
    }
    let desc_lead = rest[colon + 1..].len() - rest[colon + 1..].trim_start().len();
    let desc_abs = base + rest_lead + colon + 1 + desc_lead;
    let _ = content_range;
    Some((
        id,
        desc.to_string(),
        desc_abs..desc_abs + desc.len(),
        has_state,
    ))
}

pub(crate) fn has_composites(source: &str) -> bool {
    scan::code_lines(source, CommentStyle::PercentPercent)
        .into_iter()
        .any(|line| {
            let text = line.text.trim();
            text.starts_with("state ") && text.ends_with('{') || text == "--"
        })
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> StateView {
    let scanned = scan(source);
    let mut states = Vec::new();
    for (index, state) in scanned.states.iter().enumerate() {
        states.push(StateItem {
            key: state.id.clone(),
            id: state.id.clone(),
            label: state.label.clone().unwrap_or_else(|| state.id.clone()),
            descriptions: state
                .descriptions
                .iter()
                .map(|desc| desc.text.clone())
                .collect(),
            kind: format!("{:?}", state.kind),
            span: state.declaration_line.and_then(|line_index| {
                scan::lines_with_spans(source)
                    .into_iter()
                    .find(|line| line.index == line_index)
                    .map(|line| SourceSpan::new(line.start, line.full_end, line.index))
            }),
            geometry: layout
                .nodes
                .get(&state.id)
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        });
        let _ = index;
    }
    for (id, node) in &graph.nodes {
        if id.starts_with("__") {
            continue;
        }
        if states.iter().any(|state| state.id == *id) {
            continue;
        }
        let descriptions = node
            .label
            .split_once("\n---\n")
            .map(|(_, rest)| rest.lines().map(str::to_string).collect())
            .unwrap_or_default();
        states.push(StateItem {
            key: id.clone(),
            id: id.clone(),
            label: node
                .label
                .split_once("\n---\n")
                .map(|(label, _)| label.to_string())
                .unwrap_or_else(|| node.label.clone()),
            descriptions,
            kind: "Normal".to_string(),
            span: None,
            geometry: layout
                .nodes
                .get(id)
                .map(|layout_node| crate::view::ItemGeometry {
                    x: layout_node.x,
                    y: layout_node.y,
                    width: layout_node.width,
                    height: layout_node.height,
                }),
        });
    }
    let transitions = scanned
        .transitions
        .iter()
        .enumerate()
        .map(|(index, transition)| StateTransitionItem {
            key: format!("transition:{index}"),
            index,
            from: transition.from.source_token(),
            to: transition.to.source_token(),
            label: transition.label.clone(),
            dotted: transition.dotted,
            span: Some(SourceSpan::new(
                transition.line_range.start,
                transition.line_range.end,
                transition.line_index,
            )),
        })
        .collect();
    let notes = scanned
        .notes
        .iter()
        .enumerate()
        .map(|(index, note)| StateNoteItem {
            key: format!("note:{index}"),
            index,
            target: note.target.clone(),
            side: note.side.keyword().to_string(),
            text: note.text.clone(),
            span: Some(SourceSpan::new(
                note.line_range.start,
                note.line_range.end,
                note.line_index,
            )),
            geometry: None,
        })
        .collect();
    StateView {
        states,
        transitions,
        notes,
    }
}

fn validate_state_id(id: &str) -> Result<(), EditorError> {
    if id.is_empty()
        || id == "[*]"
        || id == "*"
        || id.starts_with("__start_")
        || id.starts_with("__end_")
        || id.starts_with("__region_")
        || id.chars().any(|ch| {
            ch.is_whitespace() || ch.is_control() || matches!(ch, '{' | '}' | ':' | '[' | ']')
        })
    {
        return Err(EditorError::invalid(
            "a state id must be a single non-empty word; synthetic start/end/region ids are not editable",
        ));
    }
    Ok(())
}

fn validate_label(label: &str) -> Result<(), EditorError> {
    scan::require_one_line(label, "a state label")?;
    if label.contains('"') {
        return Err(EditorError::invalid(
            "a state label cannot contain a double quote",
        ));
    }
    Ok(())
}

fn validate_text(text: &str, what: &str) -> Result<(), EditorError> {
    scan::require_one_line(text, what)?;
    if text.contains('\n') || text.contains('\r') {
        return Err(EditorError::invalid(format!("{what} must be one line")));
    }
    Ok(())
}

fn find_state<'a>(scanned: &'a StateScan, id: &str) -> Option<&'a StateScanEntry> {
    scanned.states.iter().find(|state| state.id == id)
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("statediagram") {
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
    if source.is_empty() {
        return SourceEdit {
            range: 0..0,
            replacement: format!("stateDiagram-v2\n{line}"),
        };
    }
    if source.ends_with('\n') {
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
    }
}

fn state_exists(before: &Diagram, scanned: &StateScan, id: &str) -> bool {
    find_state(scanned, id).is_some() || before.node(id).is_some()
}

pub(crate) fn apply(
    before: &Diagram,
    edit: &StateEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::State {
        return Err(EditorError::unsupported(format!(
            "{} is not a state diagram edit",
            describe(edit)
        )));
    }
    let scanned = scan(source);
    match edit {
        StateEdit::AddState { id, label } => {
            validate_state_id(id)?;
            if state_exists(before, &scanned, id) {
                return Err(EditorError::invalid(format!("state '{id}' already exists")));
            }
            if let Some(label) = label {
                validate_label(label)?;
            }
            let line = match label {
                Some(label) if label != id => format!("state \"{label}\" as {id}"),
                _ => format!("state {id}"),
            };
            let source_edit = append_line(source, &line);
            let expected_label = label.clone().unwrap_or_else(|| id.clone());
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::State(view) = after.details() else {
                        return Err(EditorError::internal("state view missing after edit"));
                    };
                    let state = view
                        .states
                        .iter()
                        .find(|state| state.id == *id)
                        .ok_or_else(|| EditorError::invalid("the new state did not appear"))?;
                    if state.label != expected_label {
                        return Err(EditorError::invalid("the state label is wrong"));
                    }
                    Ok(())
                },
            )
        }
        StateEdit::DeleteState { id } => {
            validate_state_id(id)?;
            if !state_exists(before, &scanned, id) {
                return Err(EditorError::not_found(format!(
                    "state '{id}' was not found"
                )));
            }
            let mut ranges: Vec<Range<usize>> = Vec::new();
            if let Some(state) = find_state(&scanned, id) {
                if let Some((line_index, _)) = &state.alias_line {
                    if let Some(line) = scan::lines_with_spans(source)
                        .into_iter()
                        .find(|line| line.index == *line_index)
                    {
                        ranges.push(line.start..line.full_end);
                    }
                }
                if let Some((line_index, _, _)) = &state.simple_line {
                    if let Some(line) = scan::lines_with_spans(source)
                        .into_iter()
                        .find(|line| line.index == *line_index)
                    {
                        ranges.push(line.start..line.full_end);
                    }
                }
                for desc in &state.descriptions {
                    ranges.push(desc.line_range.clone());
                }
            }
            for note in &scanned.notes {
                if note.target == *id {
                    ranges.push(note.line_range.clone());
                }
            }
            for transition in &scanned.transitions {
                let touches = matches!(&transition.from, StateEndpoint::State(value) if value == id)
                    || matches!(&transition.to, StateEndpoint::State(value) if value == id);
                if touches {
                    ranges.push(transition.line_range.clone());
                }
            }
            ranges.sort_by_key(|range| range.start);
            ranges.dedup_by(|a, b| a == b);
            if ranges.is_empty() {
                return Err(EditorError::unsupported(format!(
                    "state '{id}' has no source statement that can be deleted"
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
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                if view.states.iter().any(|state| state.id == *id) {
                    return Err(EditorError::invalid("the deleted state is still present"));
                }
                if view
                    .transitions
                    .iter()
                    .any(|transition| transition.from == *id || transition.to == *id)
                {
                    return Err(EditorError::invalid(
                        "a transition touching the deleted state is still present",
                    ));
                }
                if view.notes.iter().any(|note| note.target == *id) {
                    return Err(EditorError::invalid(
                        "a note targeting the deleted state is still present",
                    ));
                }
                Ok(())
            })
        }
        StateEdit::RenameState { id, label } => {
            validate_state_id(id)?;
            validate_label(label)?;
            if !state_exists(before, &scanned, id) {
                return Err(EditorError::not_found(format!(
                    "state '{id}' was not found"
                )));
            }
            let source_edit = if let Some(state) = find_state(&scanned, id) {
                if let Some(range) = &state.label_range {
                    SourceEdit {
                        range: range.clone(),
                        replacement: label.clone(),
                    }
                } else if let Some((_, _, id_range)) = &state.simple_line {
                    SourceEdit {
                        range: id_range.clone(),
                        replacement: format!("\"{label}\" as {id}"),
                    }
                } else {
                    append_line(source, &format!("state \"{label}\" as {id}"))
                }
            } else {
                append_line(source, &format!("state \"{label}\" as {id}"))
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let state = view
                    .states
                    .iter()
                    .find(|state| state.id == *id)
                    .ok_or_else(|| EditorError::invalid("the renamed state disappeared"))?;
                if state.label != *label {
                    return Err(EditorError::invalid("the state label did not change"));
                }
                Ok(())
            })
        }
        StateEdit::SetStateKind { id, kind } => {
            validate_state_id(id)?;
            if !state_exists(before, &scanned, id) {
                return Err(EditorError::not_found(format!(
                    "state '{id}' was not found"
                )));
            }
            let state = find_state(&scanned, id);
            let existing = state.and_then(|state| {
                state
                    .kind_range
                    .as_ref()
                    .map(|(line_range, inner)| (line_range.clone(), inner.clone()))
            });
            let current_kind = state.map(|state| state.kind).unwrap_or(StateKind::Normal);
            if current_kind == *kind {
                return Err(EditorError::invalid(format!(
                    "state '{id}' already has kind {kind:?}"
                )));
            }
            let edits = match kind {
                StateKind::Normal => {
                    if let Some((line_range, inner)) = existing {
                        let mut start = inner.start.saturating_sub(2);
                        let end = (inner.end + 2).min(source.len()).min(line_range.end);
                        while start > line_range.start && source.as_bytes()[start - 1] == b' ' {
                            start -= 1;
                        }
                        vec![SourceEdit {
                            range: start..end,
                            replacement: String::new(),
                        }]
                    } else {
                        return Err(EditorError::invalid(format!(
                            "state '{id}' has no stereotype to remove"
                        )));
                    }
                }
                _ => {
                    let token = kind.token().unwrap_or("choice");
                    if let Some((_line_range, inner)) = existing {
                        vec![SourceEdit {
                            range: inner,
                            replacement: token.to_string(),
                        }]
                    } else if let Some(state) = state {
                        if let Some((line_index, _, _)) = &state.simple_line {
                            let line = scan::lines_with_spans(source)
                                .into_iter()
                                .find(|line| line.index == *line_index)
                                .ok_or_else(|| EditorError::internal("state line missing"))?;
                            let end = statement_range(&line).end;
                            vec![SourceEdit {
                                range: end..end,
                                replacement: format!(" <<{token}>>"),
                            }]
                        } else if let Some((line_index, _)) = &state.alias_line {
                            let line = scan::lines_with_spans(source)
                                .into_iter()
                                .find(|line| line.index == *line_index)
                                .ok_or_else(|| EditorError::internal("state line missing"))?;
                            let end = statement_range(&line).end;
                            vec![SourceEdit {
                                range: end..end,
                                replacement: format!(" <<{token}>>"),
                            }]
                        } else if let Some(desc) = state.descriptions.first() {
                            let end = desc.content_range.end;
                            vec![SourceEdit {
                                range: end..end,
                                replacement: format!(" <<{token}>>"),
                            }]
                        } else {
                            vec![append_line(source, &format!("state {id} <<{token}>>"))]
                        }
                    } else {
                        vec![append_line(source, &format!("state {id} <<{token}>>"))]
                    }
                }
            };
            let expected_kind = *kind;
            finish_edit(source, edits, describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let state = view
                    .states
                    .iter()
                    .find(|state| state.id == *id)
                    .ok_or_else(|| EditorError::invalid("the state disappeared"))?;
                if state.kind != format!("{expected_kind:?}") {
                    return Err(EditorError::invalid(
                        "the state stereotype did not change the state kind",
                    ));
                }
                Ok(())
            })
        }
        StateEdit::AddDescription { id, text } => {
            validate_state_id(id)?;
            validate_text(text, "a state description")?;
            let _ = id;
            if !state_exists(before, &scanned, id) {
                return Err(EditorError::invalid(format!(
                    "state '{id}' does not exist; add the state before describing it"
                )));
            }
            let trimmed = text.trim();
            let source_edit = append_line(source, &format!("{id} : {trimmed}"));
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let state = view
                    .states
                    .iter()
                    .find(|state| state.id == *id)
                    .ok_or_else(|| EditorError::invalid("the state disappeared"))?;
                if !state.descriptions.iter().any(|desc| desc == trimmed) {
                    return Err(EditorError::invalid("the description did not appear"));
                }
                Ok(())
            })
        }
        StateEdit::EditDescription { id, index, text } => {
            validate_state_id(id)?;
            validate_text(text, "a state description")?;
            let state = find_state(&scanned, id)
                .ok_or_else(|| EditorError::not_found(format!("state '{id}' was not found")))?;
            let desc = state.descriptions.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("state '{id}' has no description at index {index}"))
            })?;
            let trimmed = text.trim();
            let source_edit = SourceEdit {
                range: desc.text_range.clone(),
                replacement: trimmed.to_string(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let state = view
                    .states
                    .iter()
                    .find(|state| state.id == *id)
                    .ok_or_else(|| EditorError::invalid("the state disappeared"))?;
                if state.descriptions.get(*index).map(String::as_str) != Some(trimmed) {
                    return Err(EditorError::invalid("the description did not change"));
                }
                Ok(())
            })
        }
        StateEdit::DeleteDescription { id, index } => {
            validate_state_id(id)?;
            let state = find_state(&scanned, id)
                .ok_or_else(|| EditorError::not_found(format!("state '{id}' was not found")))?;
            let desc = state.descriptions.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("state '{id}' has no description at index {index}"))
            })?;
            let source_edit = if desc.has_state_keyword {
                SourceEdit {
                    range: desc.content_range.clone(),
                    replacement: format!("state {id}"),
                }
            } else {
                SourceEdit {
                    range: desc.line_range.clone(),
                    replacement: String::new(),
                }
            };
            let before_count = state.descriptions.len();
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let state = view
                    .states
                    .iter()
                    .find(|state| state.id == *id)
                    .ok_or_else(|| EditorError::invalid("the state disappeared"))?;
                if state.descriptions.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the description changed the wrong count",
                    ));
                }
                Ok(())
            })
        }
        StateEdit::AddTransition {
            from,
            to,
            label,
            dotted,
        } => {
            let validate_endpoint =
                |endpoint: &StateEndpoint, left: bool| -> Result<String, EditorError> {
                    match endpoint {
                        StateEndpoint::Start => {
                            if !left {
                                return Err(EditorError::invalid(
                                    "the start pseudo-state can only be a transition source",
                                ));
                            }
                            Ok("[*]".to_string())
                        }
                        StateEndpoint::End => {
                            if left {
                                return Err(EditorError::invalid(
                                    "the end pseudo-state can only be a transition target",
                                ));
                            }
                            Ok("[*]".to_string())
                        }
                        StateEndpoint::State(id) => {
                            validate_state_id(id)?;
                            if !state_exists(before, &scanned, id) {
                                return Err(EditorError::not_found(format!(
                                    "state '{id}' was not found"
                                )));
                            }
                            Ok(id.clone())
                        }
                    }
                };
            let from_text = validate_endpoint(from, true)?;
            let to_text = validate_endpoint(to, false)?;
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a transition label")?;
            }
            let arrow = if *dotted { "..>" } else { "-->" };
            let mut line = format!("{from_text} {arrow} {to_text}");
            if let Some(label) = label {
                line.push_str(&format!(" : {label}"));
            }
            let expected_from = from_text.clone();
            let expected_to = to_text.clone();
            let expected_label = label.clone();
            let new_index = scanned.transitions.len();
            let source_edit = append_line(source, &line);
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::State(view) = after.details() else {
                        return Err(EditorError::internal("state view missing after edit"));
                    };
                    let transition = view
                        .transitions
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new transition did not appear"))?;
                    if transition.from != expected_from
                        || transition.to != expected_to
                        || transition.label != expected_label
                    {
                        return Err(EditorError::invalid(
                            "the transition fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        StateEdit::DeleteTransition { index } => {
            let transition = scanned.transitions.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("transition {index} was not found"))
            })?;
            let before_count = scanned.transitions.len();
            let source_edit = SourceEdit {
                range: transition.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                if view.transitions.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the transition changed the wrong count",
                    ));
                }
                Ok(())
            })
        }
        StateEdit::SetTransitionLabel { index, label } => {
            let transition = scanned.transitions.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("transition {index} was not found"))
            })?;
            if let Some(label) = label {
                scan::require_single_line_if_present(label, "a transition label")?;
            }
            let source_edit = match (&transition.label_range, label) {
                (Some(range), Some(label)) => SourceEdit {
                    range: range.clone(),
                    replacement: label.to_string(),
                },
                (Some(range), None) => {
                    let before = source.get(..range.start).unwrap_or("");
                    let trimmed_end = before.trim_end();
                    let mut start = trimmed_end.len();
                    if trimmed_end.ends_with(':') {
                        start = trimmed_end.len() - 1;
                        while start > 0 && source.as_bytes()[start - 1].is_ascii_whitespace() {
                            start -= 1;
                        }
                    }
                    SourceEdit {
                        range: start..range.end,
                        replacement: String::new(),
                    }
                }
                (None, Some(label)) => {
                    let end = transition.content_range.end;
                    SourceEdit {
                        range: end..end,
                        replacement: format!(" : {label}"),
                    }
                }
                (None, None) => {
                    return Err(EditorError::invalid(
                        "the transition has no label to remove",
                    ));
                }
            };
            let expected = label.clone();
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let transition = view
                    .transitions
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the transition disappeared"))?;
                if transition.label != expected {
                    return Err(EditorError::invalid("the transition label did not change"));
                }
                Ok(())
            })
        }
        StateEdit::SetTransitionStyle { index, dotted } => {
            let transition = scanned.transitions.get(*index).ok_or_else(|| {
                EditorError::not_found(format!("transition {index} was not found"))
            })?;
            if transition.dotted == *dotted {
                return Err(EditorError::invalid(
                    "the transition already has the requested style",
                ));
            }
            let dotted_flag = *dotted;
            let replacement = match (transition.arrow.as_str(), dotted_flag) {
                ("-->", true) | ("..>", false) => {
                    if dotted_flag { "..>" } else { "-->" }.to_string()
                }
                ("<--", true) | ("<..", false) => {
                    if dotted_flag { "<.." } else { "<--" }.to_string()
                }
                ("<-->", _) => {
                    return Err(EditorError::unsupported(
                        "dotted/bidirectional transition style has no renderer token",
                    ));
                }
                _ => {
                    return Err(EditorError::unsupported(format!(
                        "the transition arrow '{}' has no dotted counterpart",
                        transition.arrow
                    )));
                }
            };
            let source_edit = SourceEdit {
                range: transition.arrow_range.clone(),
                replacement,
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let transition = view
                    .transitions
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the transition disappeared"))?;
                if transition.dotted != *dotted {
                    return Err(EditorError::invalid("the transition style did not change"));
                }
                Ok(())
            })
        }
        StateEdit::AddNote { target, side, text } => {
            validate_state_id(target)?;
            validate_text(text, "a state note")?;
            if !state_exists(before, &scanned, target) {
                return Err(EditorError::not_found(format!(
                    "state '{target}' was not found"
                )));
            }
            let trimmed = text.trim();
            let line = format!("note {} of {target} : {trimmed}", side.keyword());
            let expected_text = trimmed.to_string();
            let expected_target = target.clone();
            let new_index = scanned.notes.len();
            let source_edit = append_line(source, &line);
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::State(view) = after.details() else {
                        return Err(EditorError::internal("state view missing after edit"));
                    };
                    let note = view
                        .notes
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new note did not appear"))?;
                    if note.target != expected_target || note.text != expected_text {
                        return Err(EditorError::invalid("the note fields did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        StateEdit::DeleteNote { index } => {
            let note = scanned
                .notes
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("note {index} was not found")))?;
            let before_count = scanned.notes.len();
            let source_edit = SourceEdit {
                range: note.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                if view.notes.len() != before_count - 1 {
                    return Err(EditorError::invalid(
                        "deleting the note changed the wrong count",
                    ));
                }
                Ok(())
            })
        }
        StateEdit::SetNoteText { index, text } => {
            validate_text(text, "a state note")?;
            let note = scanned
                .notes
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("note {index} was not found")))?;
            let trimmed = text.trim();
            let source_edit = SourceEdit {
                range: note.text_range.clone(),
                replacement: trimmed.to_string(),
            };
            finish_edit(source, vec![source_edit], describe(edit), |after, _| {
                let DiagramDetails::State(view) = after.details() else {
                    return Err(EditorError::internal("state view missing after edit"));
                };
                let note = view
                    .notes
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the note disappeared"))?;
                if note.text != trimmed {
                    return Err(EditorError::invalid("the note text did not change"));
                }
                Ok(())
            })
        }
        StateEdit::SetDirection { direction } => {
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
            apply(
                before,
                &StateEdit::AddState {
                    id: id.clone(),
                    label: if label == id || label.is_empty() {
                        None
                    } else {
                        Some(label.clone())
                    },
                },
                source,
            )
        }
        Edit::DeleteNode { id } => {
            apply(before, &StateEdit::DeleteState { id: id.clone() }, source)
        }
        Edit::RenameNode { id, label } => apply(
            before,
            &StateEdit::RenameState {
                id: id.clone(),
                label: label.clone(),
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "state diagrams use state kinds (choice/fork/join), not node shapes",
        )),
        Edit::AddEdge { from, to, label } => apply(
            before,
            &StateEdit::AddTransition {
                from: StateEndpoint::State(from.clone()),
                to: StateEndpoint::State(to.clone()),
                label: label.clone(),
                dotted: false,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::State(view) = before.details() else {
                return Err(EditorError::internal("state view missing"));
            };
            let transition = view
                .transitions
                .iter()
                .find(|transition| transition.from == *from && transition.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("transition {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &StateEdit::DeleteTransition {
                    index: transition.index,
                },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let DiagramDetails::State(view) = before.details() else {
                return Err(EditorError::internal("state view missing"));
            };
            let transition = view
                .transitions
                .iter()
                .find(|transition| transition.from == *from && transition.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("transition {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &StateEdit::SetTransitionLabel {
                    index: transition.index,
                    label: label.clone(),
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for state diagrams",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::State(view) = diagram.details() else {
        return None;
    };
    if let Some(state) = view
        .states
        .iter()
        .find(|state| state.key == key || state.id == key)
    {
        let kinds = ["Normal", "Choice", "Fork", "Join"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        return Some(FormSpec {
            target: state.key.clone(),
            title: format!("State {}", state.id),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: state.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "description".to_string(),
                    label: "Description".to_string(),
                    value: state.descriptions.first().cloned().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "kind".to_string(),
                    label: "Kind".to_string(),
                    value: state.kind.clone(),
                    kind: FieldKind::Choice(kinds),
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(transition) = view.transitions.iter().find(|t| t.key == key) {
        return Some(FormSpec {
            target: transition.key.clone(),
            title: format!("Transition {} -> {}", transition.from, transition.to),
            fields: vec![FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: transition.label.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            }],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(note) = view.notes.iter().find(|note| note.key == key) {
        return Some(FormSpec {
            target: note.key.clone(),
            title: format!("Note for {}", note.target),
            fields: vec![FieldSpec {
                key: "text".to_string(),
                label: "Text".to_string(),
                value: note.text.clone(),
                kind: FieldKind::Multiline,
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
    let DiagramDetails::State(view) = diagram.details() else {
        return Err(EditorError::internal("state view missing"));
    };
    if let Some(state) = view
        .states
        .iter()
        .find(|state| state.key == key || state.id == key)
    {
        let label = optional_form_value(values, "label").unwrap_or_else(|| state.label.clone());
        let description = optional_form_value(values, "description").unwrap_or_default();
        let kind_text = optional_form_value(values, "kind").unwrap_or_else(|| state.kind.clone());
        let kind = StateKind::from_token(&kind_text)
            .ok_or_else(|| EditorError::invalid(format!("unknown state kind '{kind_text}'")))?;
        if state.label != label && !label.is_empty() {
            return Ok(Edit::Kind(KindEdit::State(StateEdit::RenameState {
                id: state.id.clone(),
                label,
            })));
        }
        if state.kind != format!("{:?}", kind) {
            return Ok(Edit::Kind(KindEdit::State(StateEdit::SetStateKind {
                id: state.id.clone(),
                kind,
            })));
        }
        let current_description = state.descriptions.first().cloned().unwrap_or_default();
        if current_description != description {
            if state.descriptions.is_empty() {
                if description.trim().is_empty() {
                    return Err(EditorError::invalid("the state did not change"));
                }
                return Ok(Edit::Kind(KindEdit::State(StateEdit::AddDescription {
                    id: state.id.clone(),
                    text: description,
                })));
            }
            if description.trim().is_empty() {
                return Ok(Edit::Kind(KindEdit::State(StateEdit::DeleteDescription {
                    id: state.id.clone(),
                    index: 0,
                })));
            }
            return Ok(Edit::Kind(KindEdit::State(StateEdit::EditDescription {
                id: state.id.clone(),
                index: 0,
                text: description,
            })));
        }
        return Err(EditorError::invalid("the state did not change"));
    }
    if let Some(transition) = view.transitions.iter().find(|t| t.key == key) {
        let label = optional_form_value(values, "label").filter(|value| !value.is_empty());
        return Ok(Edit::Kind(KindEdit::State(StateEdit::SetTransitionLabel {
            index: transition.index,
            label,
        })));
    }
    if let Some(note) = view.notes.iter().find(|note| note.key == key) {
        let text = form_value(values, "text")?;
        return Ok(Edit::Kind(KindEdit::State(StateEdit::SetNoteText {
            index: note.index,
            text,
        })));
    }
    Err(EditorError::not_found(format!(
        "state selection '{key}' was not found"
    )))
}
