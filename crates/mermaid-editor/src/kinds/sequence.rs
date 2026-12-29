//! Mermaid sequence-diagram scanner and core message/participant/note edits.

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, SequenceMessageItem, SequenceNoteItem,
    SequenceParticipantItem, SequenceView, SourceSpan, ViewItem,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantKind {
    Participant,
    Actor,
    Boundary,
    Control,
    Entity,
    Database,
}

impl ParticipantKind {
    pub fn keyword(self) -> &'static str {
        match self {
            ParticipantKind::Participant => "participant",
            ParticipantKind::Actor => "actor",
            ParticipantKind::Boundary => "boundary",
            ParticipantKind::Control => "control",
            ParticipantKind::Entity => "entity",
            ParticipantKind::Database => "database",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "participant" => Some(ParticipantKind::Participant),
            "actor" => Some(ParticipantKind::Actor),
            "boundary" => Some(ParticipantKind::Boundary),
            "control" => Some(ParticipantKind::Control),
            "entity" => Some(ParticipantKind::Entity),
            "database" => Some(ParticipantKind::Database),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStyle {
    SolidArrow,
    SolidLine,
    DottedArrow,
    DottedLine,
}

impl MessageStyle {
    pub fn token(self) -> &'static str {
        match self {
            MessageStyle::SolidArrow => "->>",
            MessageStyle::SolidLine => "->",
            MessageStyle::DottedArrow => "-->>",
            MessageStyle::DottedLine => "-->",
        }
    }

    fn name(self) -> &'static str {
        match self {
            MessageStyle::SolidArrow => "SolidArrow",
            MessageStyle::SolidLine => "SolidLine",
            MessageStyle::DottedArrow => "DottedArrow",
            MessageStyle::DottedLine => "DottedLine",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "SolidArrow" | "solid_arrow" | "solid-arrow" | "->>" => Some(MessageStyle::SolidArrow),
            "SolidLine" | "solid_line" | "solid-line" | "->" => Some(MessageStyle::SolidLine),
            "DottedArrow" | "dotted_arrow" | "dotted-arrow" | "-->>" => {
                Some(MessageStyle::DottedArrow)
            }
            "DottedLine" | "dotted_line" | "dotted-line" | "-->" => Some(MessageStyle::DottedLine),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    None,
    Activate,
    Deactivate,
}

impl Activation {
    fn suffix(self) -> &'static str {
        match self {
            Activation::None => "",
            Activation::Activate => "+",
            Activation::Deactivate => "-",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Activation::None => "None",
            Activation::Activate => "Activate",
            Activation::Deactivate => "Deactivate",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "None" | "none" | "" => Some(Activation::None),
            "Activate" | "activate" | "+" => Some(Activation::Activate),
            "Deactivate" | "deactivate" | "-" => Some(Activation::Deactivate),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceNotePosition {
    LeftOf,
    RightOf,
    Over,
}

impl SequenceNotePosition {
    fn keyword(self) -> &'static str {
        match self {
            SequenceNotePosition::LeftOf => "left of",
            SequenceNotePosition::RightOf => "right of",
            SequenceNotePosition::Over => "over",
        }
    }

    fn name(self) -> &'static str {
        match self {
            SequenceNotePosition::LeftOf => "LeftOf",
            SequenceNotePosition::RightOf => "RightOf",
            SequenceNotePosition::Over => "Over",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SequenceEdit {
    AddParticipant {
        id: String,
        label: Option<String>,
        kind: ParticipantKind,
    },
    DeleteParticipant {
        id: String,
    },
    SetParticipantLabel {
        id: String,
        label: Option<String>,
    },
    SetParticipantKind {
        id: String,
        kind: ParticipantKind,
    },
    AddMessage {
        from: String,
        to: String,
        label: Option<String>,
        style: MessageStyle,
        activation: Activation,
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
    SetMessageActivation {
        index: usize,
        activation: Activation,
    },
    MoveMessage {
        index: usize,
        before: Option<usize>,
        after: Option<usize>,
    },
    AddNote {
        position: SequenceNotePosition,
        targets: Vec<String>,
        text: String,
    },
    DeleteNote {
        index: usize,
    },
    SetNoteText {
        index: usize,
        text: String,
    },
    SetAutonumber {
        value: Option<u32>,
    },
}

pub fn describe(edit: &SequenceEdit) -> String {
    match edit {
        SequenceEdit::AddParticipant { id, .. } => format!("add participant {id}"),
        SequenceEdit::DeleteParticipant { id } => format!("delete participant {id}"),
        SequenceEdit::SetParticipantLabel { id, .. } => {
            format!("set participant {id} label")
        }
        SequenceEdit::SetParticipantKind { id, kind } => {
            format!("set participant {id} kind to {}", kind.keyword())
        }
        SequenceEdit::AddMessage { from, to, .. } => format!("add message {from} -> {to}"),
        SequenceEdit::DeleteMessage { index } => format!("delete message {index}"),
        SequenceEdit::SetMessageLabel { index, .. } => {
            format!("set label of message {index}")
        }
        SequenceEdit::SetMessageStyle { index, style } => {
            format!("set message {index} style {}", style.name())
        }
        SequenceEdit::SetMessageActivation { index, activation } => {
            format!("set message {index} activation {}", activation.name())
        }
        SequenceEdit::MoveMessage { index, .. } => format!("move message {index}"),
        SequenceEdit::AddNote {
            position, targets, ..
        } => {
            format!("add note {} {}", position.keyword(), targets.join(","))
        }
        SequenceEdit::DeleteNote { index } => format!("delete note {index}"),
        SequenceEdit::SetNoteText { index, .. } => format!("edit note {index}"),
        SequenceEdit::SetAutonumber { value } => match value {
            Some(value) => format!("set autonumber {value}"),
            None => "turn off autonumber".to_string(),
        },
    }
}

#[derive(Debug, Clone)]
struct ParticipantScan {
    id: String,
    label: Option<String>,
    kind: ParticipantKind,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct MessageScan {
    index: usize,
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    from: String,
    to: String,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    style: MessageStyle,
    activation: Activation,
    arrow_range: Range<usize>,
    reversed: bool,
    depth: usize,
}

#[derive(Debug, Clone)]
struct NoteScan {
    index: usize,
    line_index: usize,
    line_range: Range<usize>,
    position: SequenceNotePosition,
    targets: Vec<String>,
    text: String,
    text_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct AutonumberScan {
    content_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct SequenceScan {
    participants: Vec<ParticipantScan>,
    messages: Vec<MessageScan>,
    notes: Vec<NoteScan>,
    autonumber: Option<AutonumberScan>,
    frame_depth: usize,
    boundary_lines: Vec<usize>,
}

const MESSAGE_TOKENS: [&str; 16] = [
    "-->>+", "->>+", "-->+", "->+", "-->>-", "->>-", "-->-", "->-", "<--+", "<-+", "<--", "<-",
    "-->>", "->>", "-->", "->",
];

const FRAME_KEYWORDS: [&str; 8] = [
    "alt", "opt", "loop", "par", "rect", "critical", "break", "box",
];

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), line.start)
}

fn split_label(right: &str) -> (&str, Option<&str>, Option<usize>) {
    match right.find(':') {
        Some(colon) => {
            let target = right[..colon].trim();
            let label = right[colon + 1..].trim();
            (
                target,
                if label.is_empty() { None } else { Some(label) },
                Some(colon),
            )
        }
        None => (right.trim(), None, None),
    }
}

fn parse_participant(line: &Line<'_>, text: &str, base: usize) -> Option<ParticipantScan> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (keyword, kind) = [
        ("participant ", ParticipantKind::Participant),
        ("actor ", ParticipantKind::Actor),
        ("boundary ", ParticipantKind::Boundary),
        ("control ", ParticipantKind::Control),
        ("entity ", ParticipantKind::Entity),
        ("database ", ParticipantKind::Database),
    ]
    .into_iter()
    .find(|(kw, _)| lower.starts_with(kw))?;
    let rest_raw = &trimmed[keyword.len()..];
    let rest = rest_raw.trim();
    if rest.is_empty() {
        return None;
    }
    let rest_abs = base
        + (text.len() - text.trim_start().len())
        + keyword.len()
        + (rest_raw.len() - rest_raw.trim_start().len());
    let lower_rest = rest.to_ascii_lowercase();
    let (id, label, _) = if let Some(as_idx) = lower_rest.find(" as ") {
        let id_part = rest[..as_idx].trim();
        let label_part = rest[as_idx + 4..].trim();
        if label_part.is_empty() {
            return None;
        }
        let id = scan::unquote(id_part).to_string();
        if id.is_empty() {
            return None;
        }
        let id_lead = rest[..as_idx].len() - rest[..as_idx].trim_start().len();
        let id_start = rest_abs + id_lead + if id_part.starts_with('"') { 1 } else { 0 };
        (
            id,
            Some(scan::unquote(label_part).to_string()),
            id_start..id_start + scan::unquote(id_part).len(),
        )
    } else if rest.starts_with('"') && rest.ends_with('"') {
        let id = scan::unquote(rest).to_string();
        let start = rest_abs + 1;
        (id.clone(), Some(id.clone()), start..start + id.len())
    } else {
        let id = scan::unquote(rest).to_string();
        (id.clone(), None, rest_abs..rest_abs + id.len())
    };
    let lead = text.len() - text.trim_start().len();
    let content_range = base + lead..base + lead + trimmed.len();
    Some(ParticipantScan {
        id,
        label,
        kind,
        line_index: line.index,
        line_range: line.start..line.full_end,
        content_range,
    })
}

fn parse_message_line(
    line: &Line<'_>,
    text: &str,
    base: usize,
    index: usize,
    depth: usize,
) -> Option<MessageScan> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let token = MESSAGE_TOKENS.iter().find_map(|token| {
        trimmed
            .find(token)
            .map(|pos| (*token, pos))
            .filter(|(_, pos)| {
                let left = trimmed[..*pos].trim();
                let right = trimmed[*pos + token.len()..].trim();
                !left.is_empty() && !right.is_empty()
            })
    });
    let (token, pos) = token?;
    let left_raw = &trimmed[..pos];
    let right_full = &trimmed[pos + token.len()..];
    let right_trimmed = right_full.trim_start();
    let right_lead = right_full.len() - right_trimmed.len();
    let (right_target, label, colon) = split_label(right_trimmed);
    if right_target.is_empty() {
        return None;
    }
    let lead = text.len() - text.trim_start().len();
    let content_start = base + lead;
    let content_range = content_start..content_start + trimmed.len();
    let left_trim = left_raw.trim();
    let right_abs = content_start + pos + token.len() + right_lead;
    let colon_pos = colon.unwrap_or(right_trimmed.len());
    let label_range = label.map(|label| {
        let rel = colon_pos + 1;
        let rest = &right_trimmed[rel..];
        let lead_in = rest.len() - rest.trim_start().len();
        let start = right_abs + rel + lead_in;
        start..start + label.len()
    });
    let reversed = token.starts_with('<');
    let activation = if token.ends_with('+') {
        Activation::Activate
    } else if token.ends_with('-') {
        Activation::Deactivate
    } else {
        Activation::None
    };
    let core = token.trim_start_matches('<').trim_end_matches(['+', '-']);
    let style = if core.starts_with("--") {
        if core.trim_end_matches('-').ends_with(">>") {
            MessageStyle::DottedArrow
        } else {
            MessageStyle::DottedLine
        }
    } else if core.trim_end_matches('-').ends_with(">>") {
        MessageStyle::SolidArrow
    } else {
        MessageStyle::SolidLine
    };
    let (from, to) = if reversed {
        (
            right_target.to_string(),
            scan::unquote(left_trim).to_string(),
        )
    } else {
        (
            scan::unquote(left_trim).to_string(),
            right_target.to_string(),
        )
    };
    let arrow_range = content_start + pos..content_start + pos + token.len();
    Some(MessageScan {
        index,
        line_index: line.index,
        line_range: line.start..line.full_end,
        content_range,
        from,
        to,
        label: label.map(str::to_string),
        label_range,
        style,
        activation,
        arrow_range,
        reversed,
        depth,
    })
}

fn parse_note_line(line: &Line<'_>, text: &str, base: usize, index: usize) -> Option<NoteScan> {
    let trimmed = text.trim();
    if !trimmed.to_ascii_lowercase().starts_with("note ") {
        return None;
    }
    let rest = trimmed[4..].trim_start();
    let rest_lead = trimmed.len() - 4 - rest.len();
    let lower_rest = rest.to_ascii_lowercase();
    let (position, targets_part, side_len) = if lower_rest.starts_with("left of ") {
        (SequenceNotePosition::LeftOf, rest[8..].trim_start(), 8)
    } else if lower_rest.starts_with("right of ") {
        (SequenceNotePosition::RightOf, rest[9..].trim_start(), 9)
    } else if lower_rest.starts_with("over ") {
        (SequenceNotePosition::Over, rest[5..].trim_start(), 5)
    } else {
        return None;
    };
    let colon = targets_part.find(':')?;
    let targets_text = targets_part[..colon].trim();
    let text_part = targets_part[colon + 1..].trim();
    if targets_text.is_empty() || text_part.is_empty() {
        return None;
    }
    let lead = text.len() - text.trim_start().len();
    let content_start = base + lead;
    let targets = targets_text
        .split(',')
        .map(|part| scan::unquote(part.trim()).to_string())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if targets.is_empty() {
        return None;
    }
    let text_lead = targets_part[colon + 1..].len() - targets_part[colon + 1..].trim_start().len();
    let text_abs = content_start + 4 + rest_lead + side_len + colon + 1 + text_lead;
    Some(NoteScan {
        index,
        line_index: line.index,
        line_range: line.start..line.full_end,
        position,
        targets,
        text: text_part.to_string(),
        text_range: text_abs..text_abs + text_part.len(),
    })
}

fn scan(source: &str) -> SequenceScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut participants = Vec::new();
    let mut messages: Vec<MessageScan> = Vec::new();
    let mut notes: Vec<NoteScan> = Vec::new();
    let mut autonumber = None;
    let mut frames = 0usize;
    let mut boxes = 0usize;
    let mut boundary_lines = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let (text, base) = effective(line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("sequencediagram") {
            skip_header = false;
            continue;
        }
        skip_header = false;
        if lower.starts_with("autonumber") {
            let lead = text.len() - text.trim_start().len();
            autonumber = Some(AutonumberScan {
                content_range: base + lead..base + lead + trimmed.len(),
            });
            continue;
        }
        if let Some(participant) = parse_participant(line, text, base) {
            participants.push(participant);
            continue;
        }
        if lower.starts_with("box") && (lower == "box" || lower.starts_with("box ")) {
            boxes += 1;
            boundary_lines.push(line.index);
            continue;
        }
        let is_frame_start = FRAME_KEYWORDS.iter().any(|keyword| {
            *keyword != "box" && (lower == *keyword || lower.starts_with(&format!("{keyword} ")))
        });
        if is_frame_start {
            frames += 1;
            boundary_lines.push(line.index);
            continue;
        }
        if lower == "else"
            || lower.starts_with("else ")
            || lower == "and"
            || lower.starts_with("and ")
            || lower == "option"
            || lower.starts_with("option ")
        {
            boundary_lines.push(line.index);
            continue;
        }
        if lower == "end" {
            if frames > 0 {
                frames -= 1;
            } else if boxes > 0 {
                boxes -= 1;
            }
            boundary_lines.push(line.index);
            continue;
        }
        if lower.starts_with("activate ") || lower.starts_with("deactivate ") {
            continue;
        }
        if let Some(note) = parse_note_line(line, text, base, notes.len()) {
            notes.push(note);
            continue;
        }
        if let Some(message) = parse_message_line(line, text, base, messages.len(), frames + boxes)
        {
            messages.push(message);
        }
    }
    SequenceScan {
        participants,
        messages,
        notes,
        autonumber,
        frame_depth: frames + boxes,
        boundary_lines,
    }
}

pub(crate) fn has_frames_or_boxes(source: &str) -> bool {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    for line in lines {
        let lower = line.trimmed().to_ascii_lowercase();
        if FRAME_KEYWORDS
            .iter()
            .any(|keyword| lower == *keyword || lower.starts_with(&format!("{keyword} ")))
            || lower == "end"
        {
            return true;
        }
    }
    false
}

pub(crate) fn build(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> SequenceView {
    let scanned = scan(source);
    let mut participants = Vec::new();
    let mut seen_ids = Vec::new();
    for participant in &scanned.participants {
        seen_ids.push(participant.id.clone());
        participants.push(SequenceParticipantItem {
            key: participant.id.clone(),
            id: participant.id.clone(),
            label: participant.label.clone(),
            kind: participant.kind.keyword().to_string(),
            span: Some(SourceSpan::new(
                participant.line_range.start,
                participant.line_range.end,
                participant.line_index,
            )),
            geometry: layout
                .nodes
                .get(&participant.id)
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        });
    }
    for id in &graph.sequence_participants {
        if seen_ids.iter().any(|existing| existing == id) {
            continue;
        }
        participants.push(SequenceParticipantItem {
            key: id.clone(),
            id: id.clone(),
            label: None,
            kind: "participant".to_string(),
            span: None,
            geometry: layout.nodes.get(id).map(|node| crate::view::ItemGeometry {
                x: node.x,
                y: node.y,
                width: node.width,
                height: node.height,
            }),
        });
    }
    let messages = scanned
        .messages
        .iter()
        .map(|message| SequenceMessageItem {
            key: format!("message:{}", message.index),
            index: message.index,
            from: message.from.clone(),
            to: message.to.clone(),
            label: message.label.clone(),
            style: message.style.name().to_string(),
            activation: message.activation.name().to_string(),
            line_index: message.line_index,
            span: Some(SourceSpan::new(
                message.line_range.start,
                message.line_range.end,
                message.line_index,
            )),
        })
        .collect();
    let notes = scanned
        .notes
        .iter()
        .map(|note| SequenceNoteItem {
            key: format!("note:{}", note.index),
            index: note.index,
            position: note.position.name().to_string(),
            targets: note.targets.clone(),
            text: note.text.clone(),
            line_index: note.line_index,
            span: Some(SourceSpan::new(
                note.line_range.start,
                note.line_range.end,
                note.line_index,
            )),
            geometry: None,
        })
        .collect();
    let frames = graph
        .sequence_frames
        .iter()
        .enumerate()
        .map(|(index, frame)| ViewItem {
            key: format!("frame:{index}"),
            label: format!("{:?}", frame.kind),
            item_kind: "frame".to_string(),
            fields: vec![
                ("start".to_string(), frame.start_idx.to_string()),
                ("end".to_string(), frame.end_idx.to_string()),
            ],
            span: None,
            geometry: None,
        })
        .collect();
    let boxes = graph
        .sequence_boxes
        .iter()
        .enumerate()
        .map(|(index, box_)| ViewItem {
            key: format!("box:{index}"),
            label: box_.label.clone().unwrap_or_default(),
            item_kind: "box".to_string(),
            fields: vec![("participants".to_string(), box_.participants.join(", "))],
            span: None,
            geometry: None,
        })
        .collect();
    SequenceView {
        participants,
        messages,
        notes,
        frames,
        boxes,
        autonumber: graph.sequence_autonumber,
    }
}

fn validate_participant_id(id: &str) -> Result<(), EditorError> {
    scan::require_one_line(id, "a participant id")?;
    if id.chars().any(|ch| {
        ch.is_whitespace()
            || ch.is_control()
            || matches!(ch, ':' | ',' | '"' | '\'' | '<' | '>' | '-' | ';')
    }) {
        return Err(EditorError::invalid(
            "a sequence participant id must be a single word without punctuation used by arrows or notes",
        ));
    }
    Ok(())
}

fn validate_label(label: &str, what: &str) -> Result<(), EditorError> {
    scan::require_one_line(label, what)
}

fn validate_text(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    Ok(text.trim().to_string())
}

fn declared_ids(scanned: &SequenceScan) -> Vec<String> {
    scanned
        .participants
        .iter()
        .map(|participant| participant.id.clone())
        .collect()
}

fn known_ids(before: &Diagram, scanned: &SequenceScan) -> Vec<String> {
    let mut ids = declared_ids(scanned);
    for id in before.graph().sequence_participants.clone() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

fn check_endpoint_declared(scanned: &SequenceScan, id: &str) -> Result<(), EditorError> {
    validate_participant_id(id)?;
    let declared = declared_ids(scanned);
    if !declared.is_empty() && !declared.iter().any(|candidate| candidate == id) {
        return Err(EditorError::invalid(format!(
            "participant '{id}' is not declared; add the participant first"
        )));
    }
    Ok(())
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("sequencediagram") {
            continue;
        }
        if !line.indent().is_empty() {
            return line.indent().to_string();
        }
    }
    "  ".to_string()
}

fn header_line_end(source: &str) -> usize {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("sequencediagram") {
            return line.full_end;
        }
        break;
    }
    0
}

fn insert_lines_at(source: &str, pos: usize, lines: &[String]) -> SourceEdit {
    scan::insert_lines_edit(source, pos, lines)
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
            replacement: format!("sequenceDiagram\n{line}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{line}"),
        }
    }
}

fn line_at(source: &str, index: usize) -> Option<Line<'_>> {
    scan::lines_with_spans(source)
        .into_iter()
        .find(|line| line.index == index)
}

fn insert_after_participants_or_header(
    source: &str,
    scanned: &SequenceScan,
    line: &str,
) -> SourceEdit {
    let indent = first_indent(source);
    let full = format!("{indent}{line}");
    if let Some(last) = scanned.participants.last() {
        if let Some(line_ref) = line_at(source, last.line_index) {
            return scan::insert_after_line(source, &line_ref, &[full]);
        }
    }
    let at = header_line_end(source);
    insert_lines_at(source, at, &[full])
}

fn participant_line(
    kind: ParticipantKind,
    id: &str,
    label: Option<&str>,
) -> Result<String, EditorError> {
    validate_participant_id(id)?;
    if let Some(label) = label {
        validate_label(label, "a participant label")?;
        Ok(format!("{} {id} as {label}", kind.keyword()))
    } else {
        Ok(format!("{} {id}", kind.keyword()))
    }
}

fn canonical_token(
    style: MessageStyle,
    activation: Activation,
    reversed: bool,
) -> Result<String, EditorError> {
    let base = format!("{}{}", style.token(), activation.suffix());
    if reversed {
        let reversed_base = if style.token().starts_with("--") {
            format!("<{base}")
        } else {
            return Err(EditorError::unsupported(
                "reverse arrows only have renderer tokens for dotted styles",
            ));
        };
        if MESSAGE_TOKENS.contains(&reversed_base.as_str()) {
            Ok(reversed_base)
        } else {
            Err(EditorError::unsupported(format!(
                "the renderer has no token for reverse message style {} with activation {}",
                style.name(),
                activation.name()
            )))
        }
    } else {
        Ok(base)
    }
}

fn is_boundary_between(scanned: &SequenceScan, a: usize, b: usize) -> bool {
    let low = a.min(b);
    let high = a.max(b);
    scanned
        .boundary_lines
        .iter()
        .any(|line| *line > low && *line <= high)
}

pub(crate) fn apply(
    before: &Diagram,
    edit: &SequenceEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Sequence {
        return Err(EditorError::unsupported(format!(
            "{} is not a sequence diagram edit",
            describe(edit)
        )));
    }
    let scanned = scan(source);
    match edit {
        SequenceEdit::AddParticipant { id, label, kind } => {
            validate_participant_id(id)?;
            if let Some(label) = label {
                validate_label(label, "a participant label")?;
            }
            let known = known_ids(before, &scanned);
            if known.iter().any(|existing| existing == id) {
                return Err(EditorError::invalid(format!(
                    "participant '{id}' already exists"
                )));
            }
            let line = participant_line(*kind, id, label.as_deref())?;
            let source_edit = insert_after_participants_or_header(source, &scanned, &line);
            let expected_label = label.clone();
            let expected_kind = kind.keyword().to_string();
            let expected_id = id.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let participant = view
                        .participants
                        .iter()
                        .find(|participant| participant.id == expected_id)
                        .ok_or_else(|| {
                            EditorError::invalid("the new participant did not appear")
                        })?;
                    if participant.label != expected_label || participant.kind != expected_kind {
                        return Err(EditorError::invalid(
                            "the participant fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::DeleteParticipant { id } => {
            validate_participant_id(id)?;
            if !known_ids(before, &scanned).contains(id) {
                return Err(EditorError::not_found(format!(
                    "participant '{id}' was not found"
                )));
            }
            let mut ranges: Vec<Range<usize>> = Vec::new();
            for participant in &scanned.participants {
                if participant.id == *id {
                    ranges.push(participant.line_range.clone());
                }
            }
            for message in &scanned.messages {
                if message.from == *id || message.to == *id {
                    ranges.push(message.line_range.clone());
                }
            }
            for note in &scanned.notes {
                if note.targets.iter().any(|target| target == id) {
                    ranges.push(note.line_range.clone());
                }
            }
            // Standalone activation lines for this participant.
            for line in scan::code_lines(source, CommentStyle::PercentPercent) {
                let lower = line.trimmed().to_ascii_lowercase();
                if let Some(rest) = lower
                    .strip_prefix("activate ")
                    .or_else(|| lower.strip_prefix("deactivate "))
                {
                    if rest.trim() == id {
                        ranges.push(line.start..line.full_end);
                    }
                }
            }
            ranges.sort_by_key(|range| range.start);
            ranges.dedup_by(|a, b| a == b);
            if ranges.is_empty() {
                return Err(EditorError::not_found(format!(
                    "participant '{id}' has no source statement to delete"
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
                let DiagramDetails::Sequence(view) = after.details() else {
                    return Err(EditorError::internal("sequence view missing after edit"));
                };
                if view
                    .participants
                    .iter()
                    .any(|participant| participant.id == *id)
                {
                    return Err(EditorError::invalid(
                        "the deleted participant is still present",
                    ));
                }
                if view
                    .messages
                    .iter()
                    .any(|message| message.from == *id || message.to == *id)
                {
                    return Err(EditorError::invalid(
                        "a message still references the deleted participant",
                    ));
                }
                if view
                    .notes
                    .iter()
                    .any(|note| note.targets.iter().any(|target| target == id))
                {
                    return Err(EditorError::invalid(
                        "a note still references the deleted participant",
                    ));
                }
                if after.graph().sequence_participants.iter().any(|p| p == id) {
                    return Err(EditorError::invalid(
                        "the renderer still lists the deleted participant",
                    ));
                }
                Ok(())
            })
        }
        SequenceEdit::SetParticipantLabel { id, label } => {
            validate_participant_id(id)?;
            if let Some(label) = label {
                validate_label(label, "a participant label")?;
            }
            if !known_ids(before, &scanned).contains(id) {
                return Err(EditorError::not_found(format!(
                    "participant '{id}' was not found"
                )));
            }
            let expected_label = label.clone();
            let declaration = scanned.participants.iter().find(|p| p.id == *id);
            let source_edit = if let Some(participant) = declaration {
                let keyword = participant.kind.keyword();
                let replacement = match label {
                    Some(label) => format!("{keyword} {id} as {label}"),
                    None => format!("{keyword} {id}"),
                };
                SourceEdit {
                    range: participant.content_range.clone(),
                    replacement,
                }
            } else {
                let replacement = match label {
                    Some(label) => format!("participant {id} as {label}"),
                    None => format!("participant {id}"),
                };
                if let Some(first) = scanned
                    .messages
                    .iter()
                    .find(|m| m.from == *id || m.to == *id)
                    .map(|m| m.line_index)
                    .or_else(|| {
                        scanned
                            .notes
                            .iter()
                            .find(|n| n.targets.iter().any(|t| t == id))
                            .map(|n| n.line_index)
                    })
                {
                    let line_ref = line_at(source, first).ok_or_else(|| {
                        EditorError::internal("participant reference line missing")
                    })?;
                    scan::insert_before_line(
                        source,
                        &line_ref,
                        &[format!("{}{}", first_indent(source), replacement)],
                    )
                } else {
                    insert_after_participants_or_header(source, &scanned, &replacement)
                }
            };
            let expected_id = id.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let participant = view
                        .participants
                        .iter()
                        .find(|participant| participant.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the participant disappeared"))?;
                    if participant.label != expected_label {
                        return Err(EditorError::invalid("the participant label did not change"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetParticipantKind { id, kind } => {
            validate_participant_id(id)?;
            if !known_ids(before, &scanned).contains(id) {
                return Err(EditorError::not_found(format!(
                    "participant '{id}' was not found"
                )));
            }
            let source_edit =
                if let Some(participant) = scanned.participants.iter().find(|p| p.id == *id) {
                    let replacement = match &participant.label {
                        Some(label) => format!("{} {id} as {label}", kind.keyword()),
                        None => format!("{} {id}", kind.keyword()),
                    };
                    SourceEdit {
                        range: participant.content_range.clone(),
                        replacement,
                    }
                } else {
                    let line = format!("{} {id}", kind.keyword());
                    let first_line = scanned
                        .messages
                        .iter()
                        .find(|m| m.from == *id || m.to == *id)
                        .map(|m| m.line_index)
                        .or_else(|| {
                            scanned
                                .notes
                                .iter()
                                .find(|n| n.targets.iter().any(|t| t == id))
                                .map(|n| n.line_index)
                        });
                    if let Some(index) = first_line {
                        let line_ref = line_at(source, index).ok_or_else(|| {
                            EditorError::internal("participant reference line missing")
                        })?;
                        scan::insert_before_line(
                            source,
                            &line_ref,
                            &[format!("{}{}", first_indent(source), line)],
                        )
                    } else {
                        insert_after_participants_or_header(source, &scanned, &line)
                    }
                };
            let expected_kind = kind.keyword().to_string();
            let expected_id = id.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let participant = view
                        .participants
                        .iter()
                        .find(|participant| participant.id == expected_id)
                        .ok_or_else(|| EditorError::invalid("the participant disappeared"))?;
                    if participant.kind != expected_kind {
                        return Err(EditorError::invalid("the participant kind did not change"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::AddMessage {
            from,
            to,
            label,
            style,
            activation,
        } => {
            check_endpoint_declared(&scanned, from)?;
            check_endpoint_declared(&scanned, to)?;
            if let Some(label) = label {
                validate_label(label, "a message label")?;
            }
            if scanned.frame_depth > 0 {
                return Err(EditorError::unsupported(
                    "cannot append a message while a sequence frame or box is open; edit the source",
                ));
            }
            let token = canonical_token(*style, *activation, false)?;
            let mut line = format!("{from}{token}{to}");
            if let Some(label) = label {
                line.push_str(&format!(": {label}"));
            }
            let expected_from = from.clone();
            let expected_to = to.clone();
            let expected_label = label.clone();
            let expected_style = style.name().to_string();
            let expected_activation = activation.name().to_string();
            let new_index = scanned.messages.len();
            let source_edit = append_line(source, &line);
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new message did not appear"))?;
                    if message.from != expected_from
                        || message.to != expected_to
                        || message.label != expected_label
                        || message.style != expected_style
                        || message.activation != expected_activation
                    {
                        return Err(EditorError::invalid(
                            "the message fields did not round-trip",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::DeleteMessage { index } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            let before_messages = scanned.messages.len();
            let before_edges = before.graph().edges.len();
            let source_edit = SourceEdit {
                range: message.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    if view.messages.len() != before_messages - 1
                        || after.graph().edges.len() != before_edges - 1
                    {
                        return Err(EditorError::invalid(
                            "deleting the message changed the wrong number of messages",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetMessageLabel { index, label } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            if let Some(label) = label {
                validate_label(label, "a message label")?;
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
                    let end = message.content_range.end;
                    SourceEdit {
                        range: end..end,
                        replacement: format!(": {label}"),
                    }
                }
                (None, None) => {
                    return Err(EditorError::invalid("the message has no label to remove"));
                }
            };
            let expected = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the message disappeared"))?;
                    if message.label != expected {
                        return Err(EditorError::invalid("the message label did not change"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetMessageStyle { index, style } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            if message.style == *style {
                return Err(EditorError::invalid("the message already has that style"));
            }
            let token = canonical_token(*style, message.activation, message.reversed)?;
            let source_edit = SourceEdit {
                range: message.arrow_range.clone(),
                replacement: token,
            };
            let expected = style.name().to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the message disappeared"))?;
                    if message.style != expected {
                        return Err(EditorError::invalid("the message style did not change"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetMessageActivation { index, activation } => {
            let message = scanned
                .messages
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("message {index} was not found")))?;
            if message.activation == *activation {
                return Err(EditorError::invalid(
                    "the message already has that activation",
                ));
            }
            let token = canonical_token(message.style, *activation, message.reversed)?;
            let source_edit = SourceEdit {
                range: message.arrow_range.clone(),
                replacement: token,
            };
            let expected = activation.name().to_string();
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let message = view
                        .messages
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the message disappeared"))?;
                    if message.activation != expected {
                        return Err(EditorError::invalid(
                            "the message activation did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::MoveMessage {
            index,
            before: target_before,
            after: target_after,
        } => {
            if target_before.is_some() == target_after.is_some() {
                return Err(EditorError::invalid(
                    "give exactly one of before or after as the move target",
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
            if message.depth != target_message.depth
                || is_boundary_between(&scanned, message.line_index, target_message.line_index)
            {
                return Err(EditorError::unsupported(
                    "moving a message across a frame or box boundary is edited in the source",
                ));
            }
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
            let expected_order: Vec<(String, String, Option<String>, String, String)> = {
                let mut order: Vec<(String, String, Option<String>, String, String)> = scanned
                    .messages
                    .iter()
                    .map(|m| {
                        (
                            m.from.clone(),
                            m.to.clone(),
                            m.label.clone(),
                            m.style.name().to_string(),
                            m.activation.name().to_string(),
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
                let insert_at = insert_at.min(order.len());
                order.insert(insert_at, moved_item);
                order
            };
            finish_edit(source, edits, describe(edit), move |after, _| {
                let DiagramDetails::Sequence(view) = after.details() else {
                    return Err(EditorError::internal("sequence view missing after edit"));
                };
                let actual: Vec<(String, String, Option<String>, String, String)> = view
                    .messages
                    .iter()
                    .map(|m| {
                        (
                            m.from.clone(),
                            m.to.clone(),
                            m.label.clone(),
                            m.style.clone(),
                            m.activation.clone(),
                        )
                    })
                    .collect();
                if actual != expected_order {
                    return Err(EditorError::invalid(
                        "the message order did not match the move",
                    ));
                }
                Ok(())
            })
        }
        SequenceEdit::AddNote {
            position,
            targets,
            text,
        } => {
            if targets.is_empty() {
                return Err(EditorError::invalid(
                    "a sequence note needs at least one target",
                ));
            }
            for target in targets {
                check_endpoint_declared(&scanned, target)?;
            }
            let text = validate_text(text, "a sequence note")?;
            if scanned.frame_depth > 0 {
                return Err(EditorError::unsupported(
                    "cannot append a note while a sequence frame or box is open; edit the source",
                ));
            }
            let line = format!(
                "note {} {} : {text}",
                position.keyword(),
                targets.join(", ")
            );
            let expected_targets = targets.clone();
            let expected_text = text.clone();
            let expected_position = position.name().to_string();
            let new_index = scanned.notes.len();
            let source_edit = append_line(source, &line);
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let note = view
                        .notes
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new note did not appear"))?;
                    if note.position != expected_position
                        || note.targets != expected_targets
                        || note.text != expected_text
                    {
                        return Err(EditorError::invalid("the note fields did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::DeleteNote { index } => {
            let note = scanned
                .notes
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("note {index} was not found")))?;
            let before_notes = scanned.notes.len();
            let before_graph_notes = before.graph().sequence_notes.len();
            let source_edit = SourceEdit {
                range: note.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    if view.notes.len() != before_notes - 1
                        || after.graph().sequence_notes.len() != before_graph_notes - 1
                    {
                        return Err(EditorError::invalid(
                            "deleting the note changed the wrong number of notes",
                        ));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetNoteText { index, text } => {
            let note = scanned
                .notes
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("note {index} was not found")))?;
            let text = validate_text(text, "a sequence note")?;
            let source_edit = SourceEdit {
                range: note.text_range.clone(),
                replacement: text.clone(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    let DiagramDetails::Sequence(view) = after.details() else {
                        return Err(EditorError::internal("sequence view missing after edit"));
                    };
                    let note = view
                        .notes
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the note disappeared"))?;
                    if note.text != text {
                        return Err(EditorError::invalid("the note text did not change"));
                    }
                    Ok(())
                },
            )
        }
        SequenceEdit::SetAutonumber { value } => {
            let line_text = match value {
                Some(value) => format!("autonumber {value}"),
                None => "autonumber off".to_string(),
            };
            let source_edit = if let Some(existing) = &scanned.autonumber {
                SourceEdit {
                    range: existing.content_range.clone(),
                    replacement: line_text,
                }
            } else {
                insert_after_participants_or_header(source, &scanned, &line_text)
            };
            let expected = *value;
            finish_edit(
                source,
                vec![source_edit],
                describe(edit),
                move |after, _| {
                    if after.graph().sequence_autonumber != expected.map(|value| value as usize) {
                        return Err(EditorError::invalid(
                            "the autonumber setting did not change",
                        ));
                    }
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
            &SequenceEdit::AddParticipant {
                id: id.clone(),
                label: if label == id || label.is_empty() {
                    None
                } else {
                    Some(label.clone())
                },
                kind: ParticipantKind::Participant,
            },
            source,
        ),
        Edit::DeleteNode { id } => apply(
            before,
            &SequenceEdit::DeleteParticipant { id: id.clone() },
            source,
        ),
        Edit::RenameNode { id, label } => apply(
            before,
            &SequenceEdit::SetParticipantLabel {
                id: id.clone(),
                label: Some(label.clone()),
            },
            source,
        ),
        Edit::SetNodeShape { .. } => Err(EditorError::unsupported(
            "sequence participants are changed with SetParticipantKind, not node shapes",
        )),
        Edit::AddEdge { from, to, label } => apply(
            before,
            &SequenceEdit::AddMessage {
                from: from.clone(),
                to: to.clone(),
                label: label.clone(),
                style: MessageStyle::SolidArrow,
                activation: Activation::None,
            },
            source,
        ),
        Edit::DeleteEdge { from, to } => {
            let DiagramDetails::Sequence(view) = before.details() else {
                return Err(EditorError::internal("sequence view missing"));
            };
            let message = view
                .messages
                .iter()
                .find(|message| message.from == *from && message.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("message {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &SequenceEdit::DeleteMessage {
                    index: message.index,
                },
                source,
            )
        }
        Edit::SetEdgeLabel { from, to, label } => {
            let DiagramDetails::Sequence(view) = before.details() else {
                return Err(EditorError::internal("sequence view missing"));
            };
            let message = view
                .messages
                .iter()
                .find(|message| message.from == *from && message.to == *to)
                .ok_or_else(|| {
                    EditorError::not_found(format!("message {from} -> {to} was not found"))
                })?;
            apply(
                before,
                &SequenceEdit::SetMessageLabel {
                    index: message.index,
                    label: label.clone(),
                },
                source,
            )
        }
        _ => Err(EditorError::unsupported(
            "this edit is not available for sequence diagrams",
        )),
    }
}

pub(crate) fn selection_form(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Sequence(view) = diagram.details() else {
        return None;
    };
    if let Some(participant) = view.participants.iter().find(|p| p.key == key) {
        return Some(FormSpec {
            target: participant.key.clone(),
            title: format!("Participant {}", participant.id),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: participant.label.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "kind".to_string(),
                    label: "Kind".to_string(),
                    value: participant.kind.clone(),
                    kind: FieldKind::Choice(
                        [
                            "participant",
                            "actor",
                            "boundary",
                            "control",
                            "entity",
                            "database",
                        ]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    ),
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(message) = view.messages.iter().find(|m| m.key == key) {
        return Some(FormSpec {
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
                    value: message.style.clone(),
                    kind: FieldKind::Choice(
                        ["SolidArrow", "SolidLine", "DottedArrow", "DottedLine"]
                            .iter()
                            .map(|s| s.to_string())
                            .collect(),
                    ),
                    required: true,
                },
                FieldSpec {
                    key: "activation".to_string(),
                    label: "Activation".to_string(),
                    value: message.activation.clone(),
                    kind: FieldKind::Choice(
                        ["None", "Activate", "Deactivate"]
                            .iter()
                            .map(|s| s.to_string())
                            .collect(),
                    ),
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    if let Some(note) = view.notes.iter().find(|n| n.key == key) {
        return Some(FormSpec {
            target: note.key.clone(),
            title: format!("Note over {}", note.targets.join(", ")),
            fields: vec![FieldSpec {
                key: "text".to_string(),
                label: "Text".to_string(),
                value: note.text.clone(),
                kind: FieldKind::Text,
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
    let DiagramDetails::Sequence(view) = diagram.details() else {
        return Err(EditorError::internal("sequence view missing"));
    };
    if let Some(participant) = view.participants.iter().find(|p| p.key == key) {
        let label_text = optional_form_value(values, "label");
        let label = label_text.clone().filter(|value| !value.is_empty());
        if label != participant.label {
            return Ok(Edit::Kind(KindEdit::Sequence(
                SequenceEdit::SetParticipantLabel {
                    id: participant.id.clone(),
                    label,
                },
            )));
        }
        if let Some(kind_text) = optional_form_value(values, "kind") {
            if let Some(kind) = ParticipantKind::parse(&kind_text) {
                if kind.keyword() != participant.kind {
                    return Ok(Edit::Kind(KindEdit::Sequence(
                        SequenceEdit::SetParticipantKind {
                            id: participant.id.clone(),
                            kind,
                        },
                    )));
                }
            }
        }
        return Err(EditorError::invalid("the participant did not change"));
    }
    if let Some(message) = view.messages.iter().find(|m| m.key == key) {
        if let Some(label_text) = optional_form_value(values, "label") {
            let label = if label_text.is_empty() {
                None
            } else {
                Some(label_text)
            };
            if label != message.label {
                return Ok(Edit::Kind(KindEdit::Sequence(
                    SequenceEdit::SetMessageLabel {
                        index: message.index,
                        label,
                    },
                )));
            }
        }
        if let Some(style_text) = optional_form_value(values, "style") {
            let style = MessageStyle::parse(&style_text).ok_or_else(|| {
                EditorError::invalid(format!("unknown message style '{style_text}'"))
            })?;
            if style.name() != message.style {
                return Ok(Edit::Kind(KindEdit::Sequence(
                    SequenceEdit::SetMessageStyle {
                        index: message.index,
                        style,
                    },
                )));
            }
        }
        if let Some(activation_text) = optional_form_value(values, "activation") {
            let activation = Activation::parse(&activation_text).ok_or_else(|| {
                EditorError::invalid(format!("unknown message activation '{activation_text}'"))
            })?;
            if activation.name() != message.activation {
                return Ok(Edit::Kind(KindEdit::Sequence(
                    SequenceEdit::SetMessageActivation {
                        index: message.index,
                        activation,
                    },
                )));
            }
        }
        return Err(EditorError::invalid("the message did not change"));
    }
    if let Some(note) = view.notes.iter().find(|n| n.key == key) {
        let text = form_value(values, "text")?;
        return Ok(Edit::Kind(KindEdit::Sequence(SequenceEdit::SetNoteText {
            index: note.index,
            text,
        })));
    }
    Err(EditorError::not_found(format!(
        "sequence selection '{key}' was not found"
    )))
}
