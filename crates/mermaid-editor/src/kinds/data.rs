//! Gantt, timeline, journey and radar scanners and edits.

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, GanttTaskItem, GanttView, JourneyTaskItem,
    JourneyView, RadarCurveItem, RadarView, SourceSpan, TimelinePeriodItem, TimelineView,
};

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), line.start)
}

fn trimmed_content(line: &Line<'_>) -> Option<(String, Range<usize>, usize)> {
    let (text, base) = effective(line);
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

fn header_end_pos(source: &str) -> usize {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        return line.full_end;
    }
    0
}

fn format_f64(value: f64) -> String {
    if value.is_finite() && (value - value.round()).abs() < 1e-9 {
        (value.round() as i64).to_string()
    } else {
        value.to_string()
    }
}

// ---- Timeline --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineEdit {
    SetTitle {
        title: String,
    },
    SetDirection {
        direction: mermaid_rs_renderer::Direction,
    },
    AddSection {
        name: String,
    },
    RenameSection {
        old: String,
        new: String,
    },
    DeleteSection {
        name: String,
        if_empty: bool,
    },
    AddPeriod {
        time: String,
        events: Vec<String>,
    },
    DeletePeriod {
        index: usize,
    },
    SetPeriodTime {
        index: usize,
        time: String,
    },
    SetPeriodEvents {
        index: usize,
        events: Vec<String>,
    },
    AddEvent {
        period: usize,
        text: String,
    },
    EditEvent {
        period: usize,
        event_index: usize,
        text: String,
    },
    DeleteEvent {
        period: usize,
        event_index: usize,
    },
}

pub fn describe_timeline(edit: &TimelineEdit) -> String {
    match edit {
        TimelineEdit::SetTitle { title } => format!("set title '{title}'"),
        TimelineEdit::SetDirection { direction } => format!("set direction {direction:?}"),
        TimelineEdit::AddSection { name } => format!("add timeline section {name}"),
        TimelineEdit::RenameSection { new, .. } => format!("rename timeline section to {new}"),
        TimelineEdit::DeleteSection { name, .. } => format!("delete timeline section {name}"),
        TimelineEdit::AddPeriod { time, .. } => format!("add timeline period {time}"),
        TimelineEdit::DeletePeriod { index } => format!("delete timeline period {index}"),
        TimelineEdit::SetPeriodTime { index, time } => {
            format!("set period {index} time to {time}")
        }
        TimelineEdit::SetPeriodEvents { index, .. } => format!("edit period {index} events"),
        TimelineEdit::AddEvent { period, text } => {
            format!("add event '{text}' to period {period}")
        }
        TimelineEdit::EditEvent {
            period,
            event_index,
            ..
        } => {
            format!("edit event {event_index} of period {period}")
        }
        TimelineEdit::DeleteEvent {
            period,
            event_index,
        } => {
            format!("delete event {event_index} of period {period}")
        }
    }
}

#[derive(Debug, Clone)]
struct TimelineSectionScan {
    line_range: Range<usize>,
    name: String,
    name_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct TimelinePeriodScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    time: String,
    time_range: Range<usize>,
    events: Vec<String>,
    event_ranges: Vec<Range<usize>>,
    section: Option<String>,
}

#[derive(Debug, Clone)]
struct TimelineScan {
    title: Option<String>,
    direction: Option<String>,
    sections: Vec<TimelineSectionScan>,
    periods: Vec<TimelinePeriodScan>,
    standalone_event_lines: Vec<usize>,
}

fn timeline_scan(source: &str) -> TimelineScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut direction = None;
    let mut sections = Vec::new();
    let mut periods = Vec::new();
    let mut standalone_event_lines = Vec::new();
    let mut current_section: Option<String> = None;
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, content_start)) = trimmed_content(line) else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("timeline") {
            skip_header = false;
            let rest = trimmed["timeline".len()..].trim();
            if let Some(token) = rest.split_whitespace().next() {
                if mermaid_rs_renderer::Direction::from_timeline_token(token).is_some() {
                    direction = Some(token.to_ascii_uppercase());
                }
            }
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
        if lower.starts_with("section") {
            let rest_abs_start = content_start + 7;
            let name_part = trimmed[7..].trim();
            if !name_part.is_empty() {
                let lead = trimmed[7..].len() - trimmed[7..].trim_start().len();
                let name_range = rest_abs_start + lead..rest_abs_start + lead + name_part.len();
                sections.push(TimelineSectionScan {
                    line_range: line.start..line.full_end,
                    name: name_part.to_string(),
                    name_range,
                });
                current_section = Some(name_part.to_string());
            }
            continue;
        }
        if let Some(colon) = trimmed.find(':') {
            let time_part = trimmed[..colon].trim();
            if time_part.is_empty() {
                standalone_event_lines.push(line.index);
                continue;
            }
            let time_lead = trimmed[..colon].len() - trimmed[..colon].trim_start().len();
            let time_range = content_start + time_lead..content_start + time_lead + time_part.len();
            let mut events = Vec::new();
            let mut event_ranges = Vec::new();
            let mut segment_start = colon + 1;
            let bytes = trimmed.as_bytes();
            for index in colon + 1..=trimmed.len() {
                if index == trimmed.len() || bytes[index] == b':' {
                    let raw = &trimmed[segment_start..index];
                    let event = raw.trim();
                    if !event.is_empty() {
                        let lead = raw.len() - raw.trim_start().len();
                        let abs_start = content_start + segment_start + lead;
                        events.push(event.to_string());
                        event_ranges.push(abs_start..abs_start + event.len());
                    }
                    segment_start = index + 1;
                }
            }
            periods.push(TimelinePeriodScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                time: time_part.to_string(),
                time_range,
                events,
                event_ranges,
                section: current_section.clone(),
            });
        }
    }
    TimelineScan {
        title,
        direction,
        sections,
        periods,
        standalone_event_lines,
    }
}

pub(crate) fn timeline_has_standalone_events(source: &str) -> bool {
    !timeline_scan(source).standalone_event_lines.is_empty()
}

pub(crate) fn build_timeline(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> TimelineView {
    let scanned = timeline_scan(source);
    let periods = scanned
        .periods
        .iter()
        .enumerate()
        .map(|(index, period)| TimelinePeriodItem {
            key: format!("period:{index}"),
            index,
            time: period.time.clone(),
            events: period.events.clone(),
            section: period.section.clone(),
            line_index: period.line_index,
            span: Some(SourceSpan::new(
                period.line_range.start,
                period.line_range.end,
                period.line_index,
            )),
            geometry: layout.nodes.get(&format!("timeline_{index}")).map(|node| {
                crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }
            }),
        })
        .collect();
    let sections = if scanned.sections.is_empty() {
        graph.timeline.sections.clone()
    } else {
        scanned
            .sections
            .iter()
            .map(|section| section.name.clone())
            .collect()
    };
    let direction = scanned.direction.or_else(|| {
        graph.timeline.direction.map(|direction| match direction {
            mermaid_rs_renderer::Direction::TopDown => "TD".to_string(),
            mermaid_rs_renderer::Direction::LeftRight => "LR".to_string(),
            _ => "TD".to_string(),
        })
    });
    TimelineView {
        title: scanned.title.or_else(|| graph.timeline.title.clone()),
        direction,
        sections,
        periods,
        standalone_event_lines: scanned.standalone_event_lines,
    }
}

fn validate_timeline_text(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains(':') {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain ':' because the timeline parser splits on colons"
        )));
    }
    Ok(trimmed.to_string())
}

fn render_timeline_period(time: &str, events: &[String]) -> String {
    if events.is_empty() {
        format!("{time} :")
    } else {
        format!("{time} : {}", events.join(" : "))
    }
}

pub(crate) fn apply_timeline(
    before: &Diagram,
    edit: &TimelineEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Timeline {
        return Err(EditorError::unsupported(format!(
            "{} is not a timeline edit",
            describe_timeline(edit)
        )));
    }
    let scanned = timeline_scan(source);
    match edit {
        TimelineEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        TimelineEdit::SetDirection { direction } => {
            super::apply_set_direction(before, *direction, source)
        }
        TimelineEdit::AddSection { name } => {
            let name = validate_timeline_text(name, "a timeline section name")?;
            if scanned.sections.iter().any(|section| section.name == name) {
                return Err(EditorError::invalid(format!(
                    "timeline section '{name}' already exists"
                )));
            }
            let source_edit = append_line(source, &format!("section {name}"), "timeline");
            let expected = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    if !view.sections.iter().any(|section| section == &expected) {
                        return Err(EditorError::invalid("the new section did not appear"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::RenameSection { old, new } => {
            let new = validate_timeline_text(new, "a timeline section name")?;
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *old)
                .ok_or_else(|| EditorError::not_found(format!("section '{old}' was not found")))?;
            let source_edit = SourceEdit {
                range: section.name_range.clone(),
                replacement: new.clone(),
            };
            let expected_old = old.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    if view.sections.iter().any(|section| section == &expected_old)
                        || !view.sections.iter().any(|section| section == &new)
                    {
                        return Err(EditorError::invalid("the section was not renamed"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::DeleteSection { name, if_empty: _ } => {
            if scanned
                .periods
                .iter()
                .any(|period| period.section.as_deref() == Some(name.as_str()))
            {
                return Err(EditorError::invalid(format!(
                    "timeline section '{name}' still has periods; delete or move them first"
                )));
            }
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *name)
                .ok_or_else(|| EditorError::not_found(format!("section '{name}' was not found")))?;
            let before_count = scanned.sections.len();
            let source_edit = SourceEdit {
                range: section.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    if view.sections.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the section changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::AddPeriod { time, events } => {
            let time = validate_timeline_text(time, "a timeline period time")?;
            if events.is_empty() {
                return Err(EditorError::invalid(
                    "a timeline period needs at least one event",
                ));
            }
            let events = events
                .iter()
                .map(|event| validate_timeline_text(event, "a timeline event"))
                .collect::<Result<Vec<_>, _>>()?;
            let line = render_timeline_period(&time, &events);
            let source_edit = append_line(source, &line, "timeline");
            let expected_time = time.clone();
            let expected_events = events.clone();
            let new_index = scanned.periods.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new period did not appear"))?;
                    if period.time != expected_time || period.events != expected_events {
                        return Err(EditorError::invalid("the period did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::DeletePeriod { index } => {
            let period = scanned
                .periods
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("period {index} was not found")))?;
            let before_count = scanned.periods.len();
            let source_edit = SourceEdit {
                range: period.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    if view.periods.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the period changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::SetPeriodTime { index, time } => {
            let time = validate_timeline_text(time, "a timeline period time")?;
            let period = scanned
                .periods
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("period {index} was not found")))?;
            let source_edit = SourceEdit {
                range: period.time_range.clone(),
                replacement: time.clone(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the period disappeared"))?;
                    if period.time != time {
                        return Err(EditorError::invalid("the period time did not change"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::SetPeriodEvents { index, events } => {
            let period = scanned
                .periods
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("period {index} was not found")))?;
            let events = events
                .iter()
                .map(|event| validate_timeline_text(event, "a timeline event"))
                .collect::<Result<Vec<_>, _>>()?;
            let replacement = render_timeline_period(&period.time, &events);
            let source_edit = SourceEdit {
                range: period.content_range.clone(),
                replacement,
            };
            let expected = events.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the period disappeared"))?;
                    if period.events != expected {
                        return Err(EditorError::invalid("the period events did not change"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::AddEvent { period, text } => {
            let text = validate_timeline_text(text, "a timeline event")?;
            let target = scanned
                .periods
                .get(*period)
                .ok_or_else(|| EditorError::not_found(format!("period {period} was not found")))?;
            let end = target.content_range.end;
            let source_edit = SourceEdit {
                range: end..end,
                replacement: format!(" : {text}"),
            };
            let expected = text.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(*period)
                        .ok_or_else(|| EditorError::invalid("the period disappeared"))?;
                    if !period.events.iter().any(|event| event == &expected) {
                        return Err(EditorError::invalid("the new event did not appear"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::EditEvent {
            period,
            event_index,
            text,
        } => {
            let text = validate_timeline_text(text, "a timeline event")?;
            let target = scanned
                .periods
                .get(*period)
                .ok_or_else(|| EditorError::not_found(format!("period {period} was not found")))?;
            let range = target
                .event_ranges
                .get(*event_index)
                .cloned()
                .ok_or_else(|| {
                    EditorError::not_found(format!(
                        "period {period} has no event at index {event_index}"
                    ))
                })?;
            let source_edit = SourceEdit {
                range,
                replacement: text.clone(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(*period)
                        .ok_or_else(|| EditorError::invalid("the period disappeared"))?;
                    if period.events.get(*event_index).map(String::as_str) != Some(text.as_str()) {
                        return Err(EditorError::invalid("the event did not change"));
                    }
                    Ok(())
                },
            )
        }
        TimelineEdit::DeleteEvent {
            period,
            event_index,
        } => {
            let target = scanned
                .periods
                .get(*period)
                .ok_or_else(|| EditorError::not_found(format!("period {period} was not found")))?;
            let range = target
                .event_ranges
                .get(*event_index)
                .cloned()
                .ok_or_else(|| {
                    EditorError::not_found(format!(
                        "period {period} has no event at index {event_index}"
                    ))
                })?;
            let before_count = target.events.len();
            let source_edit = if before_count == 1 {
                SourceEdit {
                    range,
                    replacement: String::new(),
                }
            } else {
                let mut start = range.start;
                while start > target.content_range.start && source.as_bytes()[start - 1] != b':' {
                    start -= 1;
                }
                if start > target.content_range.start {
                    start -= 1;
                }
                SourceEdit {
                    range: start..range.end,
                    replacement: String::new(),
                }
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_timeline(edit),
                move |after, _| {
                    let DiagramDetails::Timeline(view) = after.details() else {
                        return Err(EditorError::internal("timeline view missing after edit"));
                    };
                    let period = view
                        .periods
                        .get(*period)
                        .ok_or_else(|| EditorError::invalid("the period disappeared"))?;
                    if period.events.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the event changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn selection_form_timeline(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Timeline(view) = diagram.details() else {
        return None;
    };
    let period = view.periods.iter().find(|period| period.key == key)?;
    Some(FormSpec {
        target: period.key.clone(),
        title: format!("Period {}", period.time),
        fields: vec![
            FieldSpec {
                key: "time".to_string(),
                label: "Time".to_string(),
                value: period.time.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "events".to_string(),
                label: "Events".to_string(),
                value: period.events.join(" : "),
                kind: FieldKind::Text,
                required: true,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_timeline(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Timeline(view) = diagram.details() else {
        return Err(EditorError::internal("timeline view missing"));
    };
    let period = view
        .periods
        .iter()
        .find(|period| period.key == key)
        .ok_or_else(|| {
            EditorError::not_found(format!("timeline selection '{key}' was not found"))
        })?;
    if let Some(time) = optional_form_value(values, "time") {
        if time != period.time {
            return Ok(Edit::Kind(KindEdit::Timeline(
                TimelineEdit::SetPeriodTime {
                    index: period.index,
                    time,
                },
            )));
        }
    }
    if let Some(events_text) = optional_form_value(values, "events") {
        let events: Vec<String> = events_text
            .split(':')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect();
        if events != period.events {
            return Ok(Edit::Kind(KindEdit::Timeline(
                TimelineEdit::SetPeriodEvents {
                    index: period.index,
                    events,
                },
            )));
        }
    }
    Err(EditorError::invalid("the timeline period did not change"))
}

// ---- Journey ---------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum JourneyEdit {
    SetTitle {
        title: String,
    },
    AddSection {
        name: String,
    },
    RenameSection {
        old: String,
        new: String,
    },
    DeleteSection {
        name: String,
        if_empty: bool,
    },
    AddTask {
        section: Option<String>,
        label: String,
        score: f32,
        actors: Vec<String>,
    },
    DeleteTask {
        index: usize,
    },
    EditTask {
        index: usize,
        label: Option<String>,
        score: Option<f32>,
        actors: Option<Vec<String>>,
    },
}

pub fn describe_journey(edit: &JourneyEdit) -> String {
    match edit {
        JourneyEdit::SetTitle { title } => format!("set title '{title}'"),
        JourneyEdit::AddSection { name } => format!("add journey section {name}"),
        JourneyEdit::RenameSection { new, .. } => format!("rename journey section to {new}"),
        JourneyEdit::DeleteSection { name, .. } => format!("delete journey section {name}"),
        JourneyEdit::AddTask { label, .. } => format!("add journey task {label}"),
        JourneyEdit::DeleteTask { index } => format!("delete journey task {index}"),
        JourneyEdit::EditTask { index, .. } => format!("edit journey task {index}"),
    }
}

#[derive(Debug, Clone)]
struct JourneySectionScan {
    line_index: usize,
    line_range: Range<usize>,
    name: String,
    name_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct JourneyTaskScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    label: String,
    label_range: Range<usize>,
    score: Option<String>,
    score_range: Option<Range<usize>>,
    actors: Vec<String>,
    actors_range: Option<Range<usize>>,
    section: Option<String>,
}

#[derive(Debug, Clone)]
struct JourneyScan {
    title: Option<String>,
    sections: Vec<JourneySectionScan>,
    tasks: Vec<JourneyTaskScan>,
}

fn journey_scan(source: &str) -> JourneyScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut sections = Vec::new();
    let mut tasks = Vec::new();
    let mut current_section: Option<String> = None;
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, content_start)) = trimmed_content(line) else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("journey") {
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
        if lower.starts_with("section") {
            let name_part = trimmed[7..].trim();
            if !name_part.is_empty() {
                let lead = trimmed[7..].len() - trimmed[7..].trim_start().len();
                let name_start = content_start + 7 + lead;
                let name_range = name_start..name_start + name_part.len();
                sections.push(JourneySectionScan {
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    name: name_part.to_string(),
                    name_range,
                });
                current_section = Some(name_part.to_string());
            }
            continue;
        }
        let parts: Vec<(usize, usize)> = {
            let mut parts = Vec::new();
            let mut start = 0usize;
            for (idx, ch) in trimmed.char_indices() {
                if ch == ':' {
                    parts.push((start, idx));
                    start = idx + 1;
                }
            }
            parts.push((start, trimmed.len()));
            parts
        };
        if parts.len() < 2 {
            continue;
        }
        let label_raw = &trimmed[parts[0].0..parts[0].1];
        let label = label_raw.trim();
        if label.is_empty() {
            continue;
        }
        let label_lead = label_raw.len() - label_raw.trim_start().len();
        let label_start = content_start + parts[0].0 + label_lead;
        let score_raw = &trimmed[parts[1].0..parts[1].1];
        let score_trim = score_raw.trim();
        let score = if score_trim.parse::<f32>().is_ok() {
            Some(score_trim.to_string())
        } else {
            None
        };
        let score_range = score.as_ref().map(|score| {
            let lead = score_raw.len() - score_raw.trim_start().len();
            let start = content_start + parts[1].0 + lead;
            start..start + score.len()
        });
        let mut actors = Vec::new();
        let mut actors_range = None;
        if parts.len() >= 3 {
            let raw = &trimmed[parts[2].0..parts[2].1];
            let trimmed_actors = raw.trim();
            if !trimmed_actors.is_empty() {
                let lead = raw.len() - raw.trim_start().len();
                let start = content_start + parts[2].0 + lead;
                actors_range = Some(start..start + trimmed_actors.len());
                actors = trimmed_actors
                    .split(',')
                    .map(|actor| actor.trim().to_string())
                    .filter(|actor| !actor.is_empty())
                    .collect();
            }
        }
        tasks.push(JourneyTaskScan {
            line_index: line.index,
            line_range: line.start..line.full_end,
            content_range: content_range.clone(),
            label: label.to_string(),
            label_range: label_start..label_start + label.len(),
            score,
            score_range,
            actors,
            actors_range,
            section: current_section.clone(),
        });
    }
    JourneyScan {
        title,
        sections,
        tasks,
    }
}

pub(crate) fn build_journey(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> JourneyView {
    let scanned = journey_scan(source);
    let tasks = scanned
        .tasks
        .iter()
        .enumerate()
        .map(|(index, task)| JourneyTaskItem {
            key: format!("task:{index}"),
            index,
            label: task.label.clone(),
            score: task.score.clone(),
            actors: task.actors.clone(),
            section: task.section.clone(),
            line_index: task.line_index,
            span: Some(SourceSpan::new(
                task.line_range.start,
                task.line_range.end,
                task.line_index,
            )),
            geometry: layout.nodes.get(&format!("journey_{index}")).map(|node| {
                crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }
            }),
        })
        .collect();
    let sections = if scanned.sections.is_empty() {
        graph
            .subgraphs
            .iter()
            .map(|sub| sub.label.clone())
            .collect()
    } else {
        scanned
            .sections
            .iter()
            .map(|section| section.name.clone())
            .collect()
    };
    JourneyView {
        title: scanned.title.or_else(|| graph.journey_title.clone()),
        sections,
        tasks,
    }
}

fn validate_journey_label(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains(':') {
        return Err(EditorError::invalid(format!("{what} cannot contain ':'")));
    }
    Ok(trimmed.to_string())
}

fn validate_journey_score(score: f32) -> Result<String, EditorError> {
    if !score.is_finite() || !(0.0..=5.0).contains(&score) {
        return Err(EditorError::invalid(
            "a journey score must be a finite number between 0 and 5",
        ));
    }
    Ok(scan::format_number(score))
}

fn validate_actors(actors: &[String]) -> Result<Vec<String>, EditorError> {
    actors
        .iter()
        .map(|actor| {
            scan::require_one_line(actor, "a journey actor")?;
            let trimmed = actor.trim();
            if trimmed.is_empty() {
                return Err(EditorError::invalid("a journey actor must not be empty"));
            }
            if trimmed.contains(',') || trimmed.contains(':') {
                return Err(EditorError::invalid(
                    "a journey actor cannot contain ',' or ':'",
                ));
            }
            Ok(trimmed.to_string())
        })
        .collect()
}

fn render_journey_task(label: &str, score: &str, actors: &[String]) -> String {
    if actors.is_empty() {
        format!("{label}: {score}")
    } else {
        format!("{label}: {score}: {}", actors.join(", "))
    }
}

fn journey_section_exists(scanned: &JourneyScan, name: &str) -> bool {
    scanned.sections.iter().any(|section| section.name == name)
}

pub(crate) fn apply_journey(
    before: &Diagram,
    edit: &JourneyEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Journey {
        return Err(EditorError::unsupported(format!(
            "{} is not a journey edit",
            describe_journey(edit)
        )));
    }
    let scanned = journey_scan(source);
    match edit {
        JourneyEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        JourneyEdit::AddSection { name } => {
            let name = validate_journey_label(name, "a journey section name")?;
            if journey_section_exists(&scanned, &name) {
                return Err(EditorError::invalid(format!(
                    "journey section '{name}' already exists"
                )));
            }
            let source_edit = append_line(source, &format!("section {name}"), "journey");
            let expected = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_journey(edit),
                move |after, _| {
                    let DiagramDetails::Journey(view) = after.details() else {
                        return Err(EditorError::internal("journey view missing after edit"));
                    };
                    if !view.sections.iter().any(|section| section == &expected) {
                        return Err(EditorError::invalid("the new section did not appear"));
                    }
                    Ok(())
                },
            )
        }
        JourneyEdit::RenameSection { old, new } => {
            let new = validate_journey_label(new, "a journey section name")?;
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *old)
                .ok_or_else(|| EditorError::not_found(format!("section '{old}' was not found")))?;
            let source_edit = SourceEdit {
                range: section.name_range.clone(),
                replacement: new.clone(),
            };
            let expected_old = old.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_journey(edit),
                move |after, _| {
                    let DiagramDetails::Journey(view) = after.details() else {
                        return Err(EditorError::internal("journey view missing after edit"));
                    };
                    if view.sections.iter().any(|section| section == &expected_old)
                        || !view.sections.iter().any(|section| section == &new)
                    {
                        return Err(EditorError::invalid("the section was not renamed"));
                    }
                    Ok(())
                },
            )
        }
        JourneyEdit::DeleteSection { name, if_empty: _ } => {
            if scanned
                .tasks
                .iter()
                .any(|task| task.section.as_deref() == Some(name.as_str()))
            {
                return Err(EditorError::invalid(format!(
                    "journey section '{name}' still has tasks; delete them first"
                )));
            }
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *name)
                .ok_or_else(|| EditorError::not_found(format!("section '{name}' was not found")))?;
            let before_count = scanned.sections.len();
            let source_edit = SourceEdit {
                range: section.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_journey(edit),
                move |after, _| {
                    let DiagramDetails::Journey(view) = after.details() else {
                        return Err(EditorError::internal("journey view missing after edit"));
                    };
                    if view.sections.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the section changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        JourneyEdit::AddTask {
            section,
            label,
            score,
            actors,
        } => {
            let label = validate_journey_label(label, "a journey task label")?;
            let score_text = validate_journey_score(*score)?;
            let actors = validate_actors(actors)?;
            if let Some(section) = section {
                if !journey_section_exists(&scanned, section) {
                    return Err(EditorError::not_found(format!(
                        "journey section '{section}' was not found"
                    )));
                }
            }
            let line = render_journey_task(&label, &score_text, &actors);
            let indent = first_indent(source);
            let full = format!("{indent}{line}");
            let source_edit = if let Some(section_name) = section {
                let section_index = scanned
                    .sections
                    .iter()
                    .position(|section| section.name == *section_name)
                    .unwrap_or(0);
                let next_section_line = scanned
                    .sections
                    .get(section_index + 1)
                    .map(|s| s.line_index);
                let insert_pos = if let Some(next_line) = next_section_line {
                    line_at(source, next_line)
                        .map(|line| line.start)
                        .unwrap_or(source.len())
                } else {
                    source.len()
                };
                if insert_pos >= source.len() {
                    append_line(source, &line, "journey")
                } else {
                    scan::insert_lines_edit(source, insert_pos, &[full])
                }
            } else {
                append_line(source, &line, "journey")
            };
            let expected_label = label.clone();
            let expected_score = score_text.clone();
            let expected_actors = actors.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_journey(edit),
                move |after, _| {
                    let DiagramDetails::Journey(view) = after.details() else {
                        return Err(EditorError::internal("journey view missing after edit"));
                    };
                    let task = view
                        .tasks
                        .iter()
                        .find(|task| {
                            task.label == expected_label
                                && task.score.as_deref() == Some(expected_score.as_str())
                                && task.actors == expected_actors
                        })
                        .ok_or_else(|| EditorError::invalid("the new task did not appear"))?;
                    let _ = task;
                    Ok(())
                },
            )
        }
        JourneyEdit::DeleteTask { index } => {
            let task = scanned
                .tasks
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("task {index} was not found")))?;
            let before_count = scanned.tasks.len();
            let source_edit = SourceEdit {
                range: task.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_journey(edit),
                move |after, _| {
                    let DiagramDetails::Journey(view) = after.details() else {
                        return Err(EditorError::internal("journey view missing after edit"));
                    };
                    if view.tasks.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the task changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        JourneyEdit::EditTask {
            index,
            label,
            score,
            actors,
        } => {
            let task = scanned
                .tasks
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("task {index} was not found")))?;
            let new_label = match label {
                Some(label) => Some(validate_journey_label(label, "a journey task label")?),
                None => None,
            };
            let new_score = match score {
                Some(score) => Some(validate_journey_score(*score)?),
                None => None,
            };
            let new_actors = match actors {
                Some(actors) => Some(validate_actors(actors)?),
                None => None,
            };
            let mut edits = Vec::new();
            let expected_label = new_label.clone().unwrap_or_else(|| task.label.clone());
            let expected_score = new_score.clone().or_else(|| task.score.clone());
            let expected_actors = new_actors.clone().unwrap_or_else(|| task.actors.clone());
            let missing_score = new_score.is_some() && task.score.is_none();
            let missing_actors = new_actors.is_some() && task.actors_range.is_none();
            if missing_score || (missing_actors && task.score.is_none()) {
                let score_text = expected_score.clone().unwrap_or_else(|| "3".to_string());
                let line = render_journey_task(&expected_label, &score_text, &expected_actors);
                edits.push(SourceEdit {
                    range: task.content_range.clone(),
                    replacement: line,
                });
            } else {
                if let Some(label) = &new_label {
                    if label != &task.label {
                        edits.push(SourceEdit {
                            range: task.label_range.clone(),
                            replacement: label.clone(),
                        });
                    }
                }
                if let Some(score) = &new_score {
                    if Some(score) != task.score.as_ref() {
                        if let Some(range) = &task.score_range {
                            edits.push(SourceEdit {
                                range: range.clone(),
                                replacement: score.clone(),
                            });
                        } else {
                            let line =
                                render_journey_task(&expected_label, score, &expected_actors);
                            edits.push(SourceEdit {
                                range: task.content_range.clone(),
                                replacement: line,
                            });
                        }
                    }
                }
                if let Some(actors) = &new_actors {
                    if actors != &task.actors {
                        match &task.actors_range {
                            Some(range) => {
                                let replacement = actors.join(", ");
                                if replacement.is_empty() {
                                    let mut start = range.start;
                                    while start > task.content_range.start
                                        && source.as_bytes()[start - 1] != b':'
                                    {
                                        start -= 1;
                                    }
                                    if start > task.content_range.start {
                                        start -= 1;
                                    }
                                    edits.push(SourceEdit {
                                        range: start..range.end,
                                        replacement: String::new(),
                                    });
                                } else {
                                    edits.push(SourceEdit {
                                        range: range.clone(),
                                        replacement,
                                    });
                                }
                            }
                            None => {
                                let end = task.content_range.end;
                                let replacement = if actors.is_empty() {
                                    String::new()
                                } else {
                                    format!(": {}", actors.join(", "))
                                };
                                if !replacement.is_empty() {
                                    edits.push(SourceEdit {
                                        range: end..end,
                                        replacement,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid("the journey task did not change"));
            }
            finish_edit(source, edits, describe_journey(edit), move |after, _| {
                let DiagramDetails::Journey(view) = after.details() else {
                    return Err(EditorError::internal("journey view missing after edit"));
                };
                let task = view
                    .tasks
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the task disappeared"))?;
                if task.label != expected_label
                    || task.score != expected_score
                    || task.actors != expected_actors
                {
                    return Err(EditorError::invalid("the task did not change as expected"));
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn selection_form_journey(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Journey(view) = diagram.details() else {
        return None;
    };
    let task = view.tasks.iter().find(|task| task.key == key)?;
    Some(FormSpec {
        target: task.key.clone(),
        title: format!("Journey task {}", task.label),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: task.label.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "score".to_string(),
                label: "Score".to_string(),
                value: task.score.clone().unwrap_or_default(),
                kind: FieldKind::Number,
                required: true,
            },
            FieldSpec {
                key: "actors".to_string(),
                label: "Actors".to_string(),
                value: task.actors.join(", "),
                kind: FieldKind::Text,
                required: false,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_journey(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Journey(view) = diagram.details() else {
        return Err(EditorError::internal("journey view missing"));
    };
    let task = view
        .tasks
        .iter()
        .find(|task| task.key == key)
        .ok_or_else(|| {
            EditorError::not_found(format!("journey selection '{key}' was not found"))
        })?;
    let label = optional_form_value(values, "label").filter(|label| label != &task.label);
    let score = optional_form_value(values, "score")
        .map(|raw| scan::parse_finite(&raw, "a journey score"))
        .transpose()?
        .filter(|score| {
            task.score
                .as_ref()
                .and_then(|existing| existing.parse::<f32>().ok())
                .is_none_or(|existing| (score - existing).abs() > 1e-6)
        });
    let actors = optional_form_value(values, "actors").map(|raw| {
        raw.split(',')
            .map(|actor| actor.trim().to_string())
            .filter(|actor| !actor.is_empty())
            .collect::<Vec<_>>()
    });
    let actors = actors.filter(|actors| actors != &task.actors);
    if label.is_none() && score.is_none() && actors.is_none() {
        return Err(EditorError::invalid("the journey task did not change"));
    }
    Ok(Edit::Kind(KindEdit::Journey(JourneyEdit::EditTask {
        index: task.index,
        label,
        score,
        actors,
    })))
}

// ---- Gantt -----------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GanttStatus {
    Done,
    Active,
    Crit,
    Milestone,
}

impl GanttStatus {
    fn token(self) -> &'static str {
        match self {
            GanttStatus::Done => "done",
            GanttStatus::Active => "active",
            GanttStatus::Crit => "crit",
            GanttStatus::Milestone => "milestone",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "done" => Some(GanttStatus::Done),
            "active" => Some(GanttStatus::Active),
            "crit" => Some(GanttStatus::Crit),
            "milestone" => Some(GanttStatus::Milestone),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GanttEdit {
    SetTitle {
        title: String,
    },
    AddSection {
        name: String,
    },
    RenameSection {
        old: String,
        new: String,
    },
    DeleteSection {
        name: String,
        if_empty: bool,
    },
    AddTask {
        section: Option<String>,
        label: String,
        id: Option<String>,
        start: Option<String>,
        duration: Option<String>,
        after: Option<String>,
        status: Option<GanttStatus>,
    },
    DeleteTask {
        index: usize,
        only_if_not_referenced: bool,
    },
    EditTask {
        index: usize,
        label: Option<String>,
        id: Option<Option<String>>,
        start: Option<Option<String>>,
        duration: Option<Option<String>>,
        after: Option<Option<String>>,
        status: Option<Option<GanttStatus>>,
    },
}

pub fn describe_gantt(edit: &GanttEdit) -> String {
    match edit {
        GanttEdit::SetTitle { title } => format!("set title '{title}'"),
        GanttEdit::AddSection { name } => format!("add Gantt section {name}"),
        GanttEdit::RenameSection { new, .. } => format!("rename Gantt section to {new}"),
        GanttEdit::DeleteSection { name, .. } => format!("delete Gantt section {name}"),
        GanttEdit::AddTask { label, .. } => format!("add Gantt task {label}"),
        GanttEdit::DeleteTask { index, .. } => format!("delete Gantt task {index}"),
        GanttEdit::EditTask { index, .. } => format!("edit Gantt task {index}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GanttTokenKind {
    Id,
    Start,
    Duration,
    After,
    Status,
    Other,
}

#[derive(Debug, Clone)]
struct GanttTokenScan {
    raw: String,
    range: Range<usize>,
    kind: GanttTokenKind,
    after_target: Option<String>,
    status: Option<GanttStatus>,
}

#[derive(Debug, Clone)]
struct GanttTaskScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    label: String,
    label_range: Range<usize>,
    tokens: Vec<GanttTokenScan>,
    id: Option<String>,
    start: Option<String>,
    duration: Option<String>,
    after: Option<String>,
    status: Option<GanttStatus>,
    section: Option<String>,
    generated_id: String,
}

#[derive(Debug, Clone)]
struct GanttSectionScan {
    line_index: usize,
    line_range: Range<usize>,
    name: String,
    name_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct GanttScan {
    title: Option<String>,
    sections: Vec<GanttSectionScan>,
    tasks: Vec<GanttTaskScan>,
}

fn looks_like_date_token(token: &str) -> bool {
    !token.is_empty() && (token.contains('-') || token.contains('/') || token.contains('.'))
}

fn looks_like_duration_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    let Some(unit) = lower.chars().last() else {
        return false;
    };
    if !matches!(unit, 'd' | 'h' | 'w' | 'm' | 'y') {
        return false;
    }
    let rest = &lower[..lower.len() - 1];
    !rest.is_empty()
        && rest.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
        && rest.chars().any(|ch| ch.is_ascii_digit())
}

fn gantt_scan(source: &str) -> GanttScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut sections = Vec::new();
    let mut tasks: Vec<GanttTaskScan> = Vec::new();
    let mut current_section: Option<String> = None;
    let mut skip_header = true;
    let mut node_count = 0usize;
    for line in &lines {
        let Some((trimmed, content_range, content_start)) = trimmed_content(line) else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("gantt") {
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
        if lower.starts_with("dateformat")
            || lower.starts_with("axisformat")
            || lower.starts_with("tickinterval")
            || lower.starts_with("todaymarker")
            || lower.starts_with("excludes")
            || lower.starts_with("includes")
            || lower.starts_with("click ")
            || lower.starts_with("click\t")
            || lower.starts_with("acc")
        {
            continue;
        }
        if lower.starts_with("section") {
            let name_part = trimmed[7..].trim();
            if !name_part.is_empty() {
                let lead = trimmed[7..].len() - trimmed[7..].trim_start().len();
                let name_start = content_start + 7 + lead;
                let name_range = name_start..name_start + name_part.len();
                sections.push(GanttSectionScan {
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    name: name_part.to_string(),
                    name_range,
                });
                current_section = Some(name_part.to_string());
            }
            continue;
        }
        if let Some(colon) = trimmed.find(':') {
            let label_raw = trimmed[..colon].trim();
            if label_raw.is_empty() {
                continue;
            }
            let label_lead = trimmed[..colon].len() - trimmed[..colon].trim_start().len();
            let label_start = content_start + label_lead;
            let meta_start = content_start + colon + 1;
            let meta = &trimmed[colon + 1..];
            let mut tokens = Vec::new();
            let mut token_start = 0usize;
            let bytes = meta.as_bytes();
            for index in 0..=meta.len() {
                if index == meta.len() || bytes[index] == b',' {
                    let raw_slice = &meta[token_start..index];
                    let raw = raw_slice.trim();
                    if !raw.is_empty() {
                        let lead = raw_slice.len() - raw_slice.trim_start().len();
                        let start = meta_start + token_start + lead;
                        let range = start..start + raw.len();
                        let lower_tok = raw.to_ascii_lowercase();
                        if lower_tok.strip_prefix("after ").is_some() {
                            let target = raw[6..].trim().to_string();
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::After,
                                after_target: Some(target),
                                status: None,
                            });
                        } else if let Some(status) = GanttStatus::parse(raw) {
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::Status,
                                after_target: None,
                                status: Some(status),
                            });
                        } else if looks_like_date_token(raw) {
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::Start,
                                after_target: None,
                                status: None,
                            });
                        } else if looks_like_duration_token(raw) {
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::Duration,
                                after_target: None,
                                status: None,
                            });
                        } else if !tokens
                            .iter()
                            .any(|t: &GanttTokenScan| t.kind == GanttTokenKind::Id)
                        {
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::Id,
                                after_target: None,
                                status: None,
                            });
                        } else {
                            tokens.push(GanttTokenScan {
                                raw: raw.to_string(),
                                range,
                                kind: GanttTokenKind::Other,
                                after_target: None,
                                status: None,
                            });
                        }
                    }
                    token_start = index + 1;
                }
            }
            let id = tokens
                .iter()
                .find(|token| token.kind == GanttTokenKind::Id)
                .map(|token| token.raw.clone());
            let start = tokens
                .iter()
                .find(|token| token.kind == GanttTokenKind::Start)
                .map(|token| token.raw.clone());
            let duration = tokens
                .iter()
                .find(|token| token.kind == GanttTokenKind::Duration)
                .map(|token| token.raw.clone());
            let after = tokens
                .iter()
                .find(|token| token.kind == GanttTokenKind::After)
                .and_then(|token| token.after_target.clone());
            let status = tokens.iter().filter_map(|token| token.status).last();
            let generated_id = id.clone().unwrap_or_else(|| format!("gantt_{node_count}"));
            node_count += 1;
            if let Some(after_id) = &after {
                if !tasks
                    .iter()
                    .any(|t| t.id.as_deref() == Some(after_id.as_str()))
                {
                    node_count += 1;
                }
            }
            tasks.push(GanttTaskScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                label: label_raw.to_string(),
                label_range: label_start..label_start + label_raw.len(),
                tokens,
                id,
                start,
                duration,
                after,
                status,
                section: current_section.clone(),
                generated_id,
            });
        }
    }
    GanttScan {
        title,
        sections,
        tasks,
    }
}

pub(crate) fn build_gantt(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> GanttView {
    let scanned = gantt_scan(source);
    let tasks = scanned
        .tasks
        .iter()
        .enumerate()
        .map(|(index, task)| GanttTaskItem {
            key: format!("task:{index}"),
            index,
            id: task.id.clone(),
            label: task.label.clone(),
            section: task.section.clone(),
            status: task.status.map(|status| status.token().to_string()),
            start: task.start.clone(),
            duration: task.duration.clone(),
            after: task.after.clone(),
            raw_tokens: task.tokens.iter().map(|token| token.raw.clone()).collect(),
            line_index: task.line_index,
            span: Some(SourceSpan::new(
                task.line_range.start,
                task.line_range.end,
                task.line_index,
            )),
            geometry: layout
                .nodes
                .get(&task.generated_id)
                .map(|node| crate::view::ItemGeometry {
                    x: node.x,
                    y: node.y,
                    width: node.width,
                    height: node.height,
                }),
        })
        .collect();
    let sections = if scanned.sections.is_empty() {
        graph.gantt_sections.clone()
    } else {
        scanned
            .sections
            .iter()
            .map(|section| section.name.clone())
            .collect()
    };
    GanttView {
        title: scanned.title.or_else(|| graph.gantt_title.clone()),
        sections,
        tasks,
    }
}

fn validate_gantt_label(text: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, "a Gantt task label")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid("a Gantt task label must not be empty"));
    }
    if trimmed.contains(':') {
        return Err(EditorError::invalid(
            "a Gantt task label cannot contain ':'",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_gantt_token(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed
        .chars()
        .any(|ch| ch == ',' || ch == ':' || ch.is_whitespace() || ch.is_control())
    {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain commas, colons or whitespace"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_gantt_id(text: &str) -> Result<String, EditorError> {
    validate_gantt_token(text, "a Gantt task id")
}

fn validate_gantt_date(text: &str) -> Result<String, EditorError> {
    let token = validate_gantt_token(text, "a Gantt start date")?;
    if !looks_like_date_token(&token) {
        return Err(EditorError::invalid(format!(
            "Gantt start '{}' is not a date the renderer recognises (needs '-', '/' or '.')",
            token
        )));
    }
    Ok(token)
}

fn validate_gantt_duration(text: &str) -> Result<String, EditorError> {
    let token = validate_gantt_token(text, "a Gantt duration")?;
    if !looks_like_duration_token(&token) {
        return Err(EditorError::invalid(format!(
            "Gantt duration '{}' must be a number followed by d, h, w, m or y",
            token
        )));
    }
    Ok(token)
}

fn gantt_id_exists(scanned: &GanttScan, id: &str) -> bool {
    scanned
        .tasks
        .iter()
        .any(|task| task.id.as_deref() == Some(id))
}

fn gantt_task_referenced(scanned: &GanttScan, task: &GanttTaskScan) -> Vec<String> {
    let Some(id) = &task.id else {
        return Vec::new();
    };
    scanned
        .tasks
        .iter()
        .filter(|other| other.line_index != task.line_index)
        .filter(|other| other.after.as_deref() == Some(id.as_str()))
        .map(|other| other.label.clone())
        .collect()
}

fn render_gantt_task(
    label: &str,
    status: Option<GanttStatus>,
    id: Option<&str>,
    start: Option<&str>,
    duration: Option<&str>,
    after: Option<&str>,
) -> String {
    let mut tokens = Vec::new();
    if let Some(status) = status {
        tokens.push(status.token().to_string());
    }
    if let Some(id) = id {
        tokens.push(id.to_string());
    }
    if let Some(start) = start {
        tokens.push(start.to_string());
    }
    if let Some(duration) = duration {
        tokens.push(duration.to_string());
    }
    if let Some(after) = after {
        tokens.push(format!("after {after}"));
    }
    format!("{label} : {}", tokens.join(", "))
}

fn section_insert_pos(
    source: &str,
    scanned: &GanttScan,
    section: Option<&str>,
) -> Result<usize, EditorError> {
    if let Some(name) = section {
        let index = scanned
            .sections
            .iter()
            .position(|candidate| candidate.name == name)
            .ok_or_else(|| {
                EditorError::not_found(format!("Gantt section '{name}' was not found"))
            })?;
        if let Some(next) = scanned.sections.get(index + 1) {
            if let Some(line) = line_at(source, next.line_index) {
                return Ok(line.start);
            }
        }
        Ok(source.len())
    } else {
        Ok(source.len())
    }
}

pub(crate) fn apply_gantt(
    before: &Diagram,
    edit: &GanttEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Gantt {
        return Err(EditorError::unsupported(format!(
            "{} is not a Gantt edit",
            describe_gantt(edit)
        )));
    }
    let scanned = gantt_scan(source);
    match edit {
        GanttEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        GanttEdit::AddSection { name } => {
            let name = validate_gantt_label(name)?;
            if scanned.sections.iter().any(|section| section.name == name) {
                return Err(EditorError::invalid(format!(
                    "Gantt section '{name}' already exists"
                )));
            }
            let source_edit = append_line(source, &format!("section {name}"), "gantt");
            let expected = name.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_gantt(edit),
                move |after, _| {
                    let DiagramDetails::Gantt(view) = after.details() else {
                        return Err(EditorError::internal("gantt view missing after edit"));
                    };
                    if !view.sections.iter().any(|section| section == &expected) {
                        return Err(EditorError::invalid("the new section did not appear"));
                    }
                    Ok(())
                },
            )
        }
        GanttEdit::RenameSection { old, new } => {
            let new = validate_gantt_label(new)?;
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *old)
                .ok_or_else(|| EditorError::not_found(format!("section '{old}' was not found")))?;
            let source_edit = SourceEdit {
                range: section.name_range.clone(),
                replacement: new.clone(),
            };
            let expected_old = old.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_gantt(edit),
                move |after, _| {
                    let DiagramDetails::Gantt(view) = after.details() else {
                        return Err(EditorError::internal("gantt view missing after edit"));
                    };
                    if view.sections.iter().any(|section| section == &expected_old)
                        || !view.sections.iter().any(|section| section == &new)
                    {
                        return Err(EditorError::invalid("the section was not renamed"));
                    }
                    Ok(())
                },
            )
        }
        GanttEdit::DeleteSection { name, if_empty: _ } => {
            if scanned
                .tasks
                .iter()
                .any(|task| task.section.as_deref() == Some(name.as_str()))
            {
                return Err(EditorError::invalid(format!(
                    "Gantt section '{name}' still has tasks; delete them first"
                )));
            }
            let section = scanned
                .sections
                .iter()
                .find(|section| section.name == *name)
                .ok_or_else(|| EditorError::not_found(format!("section '{name}' was not found")))?;
            let before_count = scanned.sections.len();
            let source_edit = SourceEdit {
                range: section.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_gantt(edit),
                move |after, _| {
                    let DiagramDetails::Gantt(view) = after.details() else {
                        return Err(EditorError::internal("gantt view missing after edit"));
                    };
                    if view.sections.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the section changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        GanttEdit::AddTask {
            section,
            label,
            id,
            start,
            duration,
            after,
            status,
        } => {
            let label = validate_gantt_label(label)?;
            let id = id.as_deref().map(validate_gantt_id).transpose()?;
            if let Some(id) = &id {
                if gantt_id_exists(&scanned, id) {
                    return Err(EditorError::invalid(format!(
                        "Gantt task id '{id}' already exists"
                    )));
                }
            }
            let start = start.as_deref().map(validate_gantt_date).transpose()?;
            let duration = duration
                .as_deref()
                .map(validate_gantt_duration)
                .transpose()?;
            if start.is_none() && after.is_none() {
                return Err(EditorError::invalid(
                    "a Gantt task needs a start date or an after dependency",
                ));
            }
            if duration.is_none() {
                return Err(EditorError::invalid("a Gantt task needs a duration"));
            }
            let after = after.as_deref().map(validate_gantt_id).transpose()?;
            if let Some(after) = &after {
                if !gantt_id_exists(&scanned, after) {
                    return Err(EditorError::invalid(format!(
                        "Gantt dependency after '{after}' refers to an unknown task"
                    )));
                }
            }
            if let Some(section) = section {
                if !scanned.sections.iter().any(|s| s.name == *section) {
                    return Err(EditorError::not_found(format!(
                        "Gantt section '{section}' was not found"
                    )));
                }
            }
            let line = render_gantt_task(
                &label,
                *status,
                id.as_deref(),
                start.as_deref(),
                duration.as_deref(),
                after.as_deref(),
            );
            let insert_pos = section_insert_pos(source, &scanned, section.as_deref())?;
            let full = format!("{}{}", first_indent(source), line);
            let source_edit = if insert_pos >= source.len() {
                append_line(source, &line, "gantt")
            } else {
                scan::insert_lines_edit(source, insert_pos, &[full])
            };
            let expected_label = label.clone();
            let expected_id = id.clone();
            let expected_start = start.clone();
            let expected_duration = duration.clone();
            let expected_after = after.clone();
            let expected_status = status.map(|s| s.token().to_string());
            finish_edit(
                source,
                vec![source_edit],
                describe_gantt(edit),
                move |after, _| {
                    let DiagramDetails::Gantt(view) = after.details() else {
                        return Err(EditorError::internal("gantt view missing after edit"));
                    };
                    let task = view
                        .tasks
                        .iter()
                        .find(|task| {
                            task.label == expected_label
                                && task.id == expected_id
                                && task.start == expected_start
                                && task.duration == expected_duration
                                && task.after == expected_after
                                && task.status == expected_status
                        })
                        .ok_or_else(|| EditorError::invalid("the new task did not round-trip"))?;
                    let _ = task;
                    Ok(())
                },
            )
        }
        GanttEdit::DeleteTask {
            index,
            only_if_not_referenced: _,
        } => {
            let task = scanned
                .tasks
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("task {index} was not found")))?;
            let referencers = gantt_task_referenced(&scanned, task);
            if !referencers.is_empty() {
                return Err(EditorError::invalid(format!(
                    "task '{}' is referenced by after dependencies in: {}",
                    task.label,
                    referencers.join(", ")
                )));
            }
            let before_count = scanned.tasks.len();
            let source_edit = SourceEdit {
                range: task.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_gantt(edit),
                move |after, _| {
                    let DiagramDetails::Gantt(view) = after.details() else {
                        return Err(EditorError::internal("gantt view missing after edit"));
                    };
                    if view.tasks.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the task changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        GanttEdit::EditTask {
            index,
            label,
            id,
            start,
            duration,
            after,
            status,
        } => {
            let task = scanned
                .tasks
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("task {index} was not found")))?;
            let mut edits = Vec::new();
            let new_label = match label {
                Some(label) => validate_gantt_label(label)?,
                None => task.label.clone(),
            };
            if new_label != task.label {
                edits.push(SourceEdit {
                    range: task.label_range.clone(),
                    replacement: new_label.clone(),
                });
            }
            let old_id = task.id.clone();
            let new_id = match id {
                Some(value) => match value {
                    Some(id) => Some(validate_gantt_id(id)?),
                    None => None,
                },
                None => task.id.clone(),
            };
            if let Some(id) = &new_id {
                if new_id != old_id && gantt_id_exists(&scanned, id) {
                    return Err(EditorError::invalid(format!(
                        "Gantt task id '{id}' already exists"
                    )));
                }
            }
            if old_id != new_id {
                if let Some(old) = &old_id {
                    if new_id.is_none() {
                        let referencers = gantt_task_referenced(&scanned, task);
                        if !referencers.is_empty() {
                            return Err(EditorError::invalid(format!(
                                "cannot clear id '{old}' while tasks reference it: {}",
                                referencers.join(", ")
                            )));
                        }
                    }
                }
            }
            let new_start = match start {
                Some(value) => match value {
                    Some(text) => Some(validate_gantt_date(text)?),
                    None => None,
                },
                None => task.start.clone(),
            };
            let new_duration = match duration {
                Some(value) => match value {
                    Some(text) => Some(validate_gantt_duration(text)?),
                    None => None,
                },
                None => task.duration.clone(),
            };
            let new_after = match after {
                Some(value) => match value {
                    Some(text) => Some(validate_gantt_id(text)?),
                    None => None,
                },
                None => task.after.clone(),
            };
            if let Some(after_id) = &new_after {
                if Some(after_id) != task.after.as_ref() {
                    let exists = gantt_id_exists(&scanned, after_id)
                        || new_id.as_deref() == Some(after_id.as_str());
                    if !exists {
                        return Err(EditorError::invalid(format!(
                            "Gantt dependency after '{after_id}' refers to an unknown task"
                        )));
                    }
                    if new_id.as_deref() == Some(after_id.as_str()) {
                        return Err(EditorError::invalid("a Gantt task cannot depend on itself"));
                    }
                }
            }
            let new_status = match status {
                Some(value) => *value,
                None => task.status,
            };
            // Build the mutated token list preserving unknown tokens.
            #[derive(Clone)]
            struct WorkToken {
                raw: String,
                kind_id: bool,
                kind_start: bool,
                kind_duration: bool,
                kind_after: bool,
                kind_status: bool,
            }
            let mut work: Vec<WorkToken> = task
                .tokens
                .iter()
                .map(|token| WorkToken {
                    raw: token.raw.clone(),
                    kind_id: token.kind == GanttTokenKind::Id,
                    kind_start: token.kind == GanttTokenKind::Start,
                    kind_duration: token.kind == GanttTokenKind::Duration,
                    kind_after: token.kind == GanttTokenKind::After,
                    kind_status: token.kind == GanttTokenKind::Status,
                })
                .collect();
            let mut removed_any = false;
            let mut inserted_any = false;
            // id
            if let Some(pos) = work.iter().position(|t| t.kind_id) {
                match &new_id {
                    Some(id) => {
                        if work[pos].raw != *id {
                            work[pos].raw = id.clone();
                        }
                    }
                    None => {
                        work.remove(pos);
                        removed_any = true;
                    }
                }
            } else if let Some(id) = &new_id {
                work.push(WorkToken {
                    raw: id.clone(),
                    kind_id: true,
                    kind_start: false,
                    kind_duration: false,
                    kind_after: false,
                    kind_status: false,
                });
                inserted_any = true;
            }
            // start
            if let Some(pos) = work.iter().position(|t| t.kind_start) {
                match &new_start {
                    Some(text) => {
                        if work[pos].raw != *text {
                            work[pos].raw = text.clone();
                        }
                    }
                    None => {
                        work.remove(pos);
                        removed_any = true;
                    }
                }
            } else if let Some(text) = &new_start {
                work.push(WorkToken {
                    raw: text.clone(),
                    kind_id: false,
                    kind_start: true,
                    kind_duration: false,
                    kind_after: false,
                    kind_status: false,
                });
                inserted_any = true;
            }
            // duration
            if let Some(pos) = work.iter().position(|t| t.kind_duration) {
                match &new_duration {
                    Some(text) => {
                        if work[pos].raw != *text {
                            work[pos].raw = text.clone();
                        }
                    }
                    None => {
                        work.remove(pos);
                        removed_any = true;
                    }
                }
            } else if let Some(text) = &new_duration {
                work.push(WorkToken {
                    raw: text.clone(),
                    kind_id: false,
                    kind_start: false,
                    kind_duration: true,
                    kind_after: false,
                    kind_status: false,
                });
                inserted_any = true;
            }
            // after
            if let Some(pos) = work.iter().position(|t| t.kind_after) {
                match &new_after {
                    Some(target) => {
                        let raw = format!("after {target}");
                        if work[pos].raw != raw {
                            work[pos].raw = raw;
                        }
                    }
                    None => {
                        work.remove(pos);
                        removed_any = true;
                    }
                }
            } else if let Some(target) = &new_after {
                work.push(WorkToken {
                    raw: format!("after {target}"),
                    kind_id: false,
                    kind_start: false,
                    kind_duration: false,
                    kind_after: true,
                    kind_status: false,
                });
                inserted_any = true;
            }
            // status
            if let Some(pos) = work.iter().position(|t| t.kind_status) {
                match new_status {
                    Some(status) => {
                        if work[pos].raw != status.token() {
                            work[pos].raw = status.token().to_string();
                        }
                    }
                    None => {
                        work.remove(pos);
                        removed_any = true;
                    }
                }
            } else if let Some(status) = new_status {
                work.push(WorkToken {
                    raw: status.token().to_string(),
                    kind_id: false,
                    kind_start: false,
                    kind_duration: false,
                    kind_after: false,
                    kind_status: true,
                });
                inserted_any = true;
            }
            let tokens_changed = work.iter().len() != task.tokens.len()
                || work
                    .iter()
                    .zip(task.tokens.iter())
                    .any(|(new, old)| new.raw != old.raw);
            if tokens_changed {
                if !removed_any && !inserted_any && work.len() == task.tokens.len() {
                    // Only in-place raw changes: one or more token replacements.
                    for (new, old) in work.iter().zip(task.tokens.iter()) {
                        if new.raw != old.raw {
                            edits.push(SourceEdit {
                                range: old.range.clone(),
                                replacement: new.raw.clone(),
                            });
                        }
                    }
                } else if task.tokens.is_empty() {
                    let joined = work
                        .iter()
                        .map(|token| token.raw.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if !joined.is_empty() {
                        edits.push(SourceEdit {
                            range: task.content_range.end..task.content_range.end,
                            replacement: format!(" {joined}"),
                        });
                    }
                } else {
                    let start = task.tokens[0].range.start;
                    let end = task.tokens.last().unwrap().range.end;
                    let joined = work
                        .iter()
                        .map(|token| token.raw.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    edits.push(SourceEdit {
                        range: start..end,
                        replacement: joined,
                    });
                }
            }
            // Update `after <old>` references in other tasks when the id changes.
            if old_id != new_id {
                if let (Some(old), Some(new)) = (&old_id, &new_id) {
                    for other in &scanned.tasks {
                        if other.line_index == task.line_index {
                            continue;
                        }
                        if other.after.as_deref() == Some(old.as_str()) {
                            if let Some(token) = other
                                .tokens
                                .iter()
                                .find(|token| token.kind == GanttTokenKind::After)
                            {
                                edits.push(SourceEdit {
                                    range: token.range.clone(),
                                    replacement: format!("after {new}"),
                                });
                            }
                        }
                    }
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid("the Gantt task did not change"));
            }
            let expected_id = new_id.clone();
            let expected_start = new_start.clone();
            let expected_duration = new_duration.clone();
            let expected_after = new_after.clone();
            let expected_status = new_status.map(|status| status.token().to_string());
            let expected_label = new_label.clone();
            let expected_old_id = old_id.clone();
            let expected_new_id = new_id.clone();
            finish_edit(source, edits, describe_gantt(edit), move |after, _| {
                let DiagramDetails::Gantt(view) = after.details() else {
                    return Err(EditorError::internal("gantt view missing after edit"));
                };
                let task = view
                    .tasks
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the task disappeared"))?;
                if task.label != expected_label
                    || task.id != expected_id
                    || task.start != expected_start
                    || task.duration != expected_duration
                    || task.after != expected_after
                    || task.status != expected_status
                {
                    return Err(EditorError::invalid(
                        "the Gantt task did not change as expected",
                    ));
                }
                if let (Some(old), Some(new)) = (&expected_old_id, &expected_new_id) {
                    if old != new {
                        for other in &view.tasks {
                            if other.index != *index && other.after.as_deref() == Some(old.as_str())
                            {
                                return Err(EditorError::invalid(format!(
                                    "task '{}' still depends on the old id '{old}'",
                                    other.label
                                )));
                            }
                        }
                    }
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn selection_form_gantt(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Gantt(view) = diagram.details() else {
        return None;
    };
    let task = view.tasks.iter().find(|task| task.key == key)?;
    Some(FormSpec {
        target: task.key.clone(),
        title: format!("Gantt task {}", task.label),
        fields: vec![
            FieldSpec {
                key: "label".to_string(),
                label: "Label".to_string(),
                value: task.label.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "id".to_string(),
                label: "Id".to_string(),
                value: task.id.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "start".to_string(),
                label: "Start".to_string(),
                value: task.start.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "duration".to_string(),
                label: "Duration".to_string(),
                value: task.duration.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "after".to_string(),
                label: "After".to_string(),
                value: task.after.clone().unwrap_or_default(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                key: "status".to_string(),
                label: "Status".to_string(),
                value: task.status.clone().unwrap_or_default(),
                kind: FieldKind::Choice(
                    ["", "done", "active", "crit", "milestone"]
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                ),
                required: false,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

pub(crate) fn form_edit_gantt(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Gantt(view) = diagram.details() else {
        return Err(EditorError::internal("gantt view missing"));
    };
    let task = view
        .tasks
        .iter()
        .find(|task| task.key == key)
        .ok_or_else(|| EditorError::not_found(format!("Gantt selection '{key}' was not found")))?;
    let label = optional_form_value(values, "label").filter(|label| label != &task.label);
    let id = optional_form_value(values, "id").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let id = id.filter(|value| value != &task.id);
    let start = optional_form_value(values, "start").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let start = start.filter(|value| value != &task.start);
    let duration = optional_form_value(values, "duration").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let duration = duration.filter(|value| value != &task.duration);
    let after = optional_form_value(values, "after").map(|value| {
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    });
    let after = after.filter(|value| value != &task.after);
    let status: Option<Option<GanttStatus>> = match optional_form_value(values, "status") {
        None => None,
        Some(value) if value.trim().is_empty() => Some(None),
        Some(value) => {
            let status = GanttStatus::parse(&value)
                .ok_or_else(|| EditorError::invalid(format!("unknown Gantt status '{value}'")))?;
            if task.status.as_deref() == Some(status.token()) {
                None
            } else {
                Some(Some(status))
            }
        }
    };
    if label.is_none()
        && id.is_none()
        && start.is_none()
        && duration.is_none()
        && after.is_none()
        && status.is_none()
    {
        return Err(EditorError::invalid("the Gantt task did not change"));
    }
    Ok(Edit::Kind(KindEdit::Gantt(GanttEdit::EditTask {
        index: task.index,
        label,
        id,
        start,
        duration,
        after,
        status,
    })))
}

// ---- Radar -----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum RadarEdit {
    AddCurve {
        name: String,
        values: Vec<f64>,
    },
    DeleteCurve {
        index: usize,
    },
    EditCurve {
        index: usize,
        name: Option<String>,
        values: Option<Vec<f64>>,
    },
    AddAxis {
        name: String,
    },
    RenameAxis {
        index: usize,
        name: String,
    },
    DeleteAxis {
        index: usize,
    },
}

pub fn describe_radar(edit: &RadarEdit) -> String {
    match edit {
        RadarEdit::AddCurve { name, .. } => format!("add radar curve {name}"),
        RadarEdit::DeleteCurve { index } => format!("delete radar curve {index}"),
        RadarEdit::EditCurve { index, .. } => format!("edit radar curve {index}"),
        RadarEdit::AddAxis { name } => format!("add radar axis {name}"),
        RadarEdit::RenameAxis { index, name } => {
            format!("rename radar axis {index} to {name}")
        }
        RadarEdit::DeleteAxis { index } => format!("delete radar axis {index}"),
    }
}

#[derive(Debug, Clone)]
struct RadarCurveScan {
    line_index: usize,
    line_range: Range<usize>,
    name: String,
    name_range: Range<usize>,
    values: Vec<String>,
    values_range: Range<usize>,
}

#[derive(Debug, Clone)]
struct RadarScan {
    title: Option<String>,
    axes: Vec<String>,
    axis_line: Option<(usize, Range<usize>, Range<usize>, Range<usize>)>, // line idx, line range, content range, value range
    curves: Vec<RadarCurveScan>,
}

fn split_args_ranges(text: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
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
            let raw = &text[start..index];
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let lead = raw.len() - raw.trim_start().len();
                out.push((
                    trimmed.to_string(),
                    start + lead..start + lead + trimmed.len(),
                ));
            }
            start = index + 1;
        }
    }
    out
}

fn radar_scan(source: &str) -> RadarScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut axes = Vec::new();
    let mut axis_line = None;
    let mut curves = Vec::new();
    let mut skip_header = true;
    for line in &lines {
        let Some((trimmed, content_range, content_start)) = trimmed_content(line) else {
            continue;
        };
        let lower = trimmed.to_ascii_lowercase();
        if skip_header && lower.starts_with("radar") {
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
        if lower.starts_with("axis") {
            let rest_raw = &trimmed[4..];
            let rest = rest_raw.trim();
            let lead = rest_raw.len() - rest_raw.trim_start().len();
            let value_start = content_start + 4 + lead;
            let value_range = value_start..value_start + rest.len();
            axes = split_args_ranges(rest)
                .into_iter()
                .map(|(raw, _)| scan::unquote(&raw).to_string())
                .collect();
            axis_line = Some((
                line.index,
                line.start..line.full_end,
                content_range.clone(),
                value_range,
            ));
            continue;
        }
        if lower.starts_with("curve") {
            let rest = trimmed[5..].trim_start();
            let rest_lead = 5 + (trimmed[5..].len() - trimmed[5..].trim_start().len());
            if let Some(open) = rest.find('{') {
                if let Some(close_rel) = rest[open + 1..].find('}') {
                    let close = open + 1 + close_rel;
                    let name_part = rest[..open].trim();
                    if !name_part.is_empty() {
                        let name = scan::unquote(name_part).to_string();
                        let name_lead = rest[..open].len() - rest[..open].trim_start().len();
                        let name_start = content_start + rest_lead + name_lead;
                        let inner = &rest[open + 1..close];
                        let values_start = content_start + rest_lead + open + 1;
                        let values = split_args_ranges(inner)
                            .into_iter()
                            .map(|(raw, _)| raw)
                            .collect::<Vec<_>>();
                        curves.push(RadarCurveScan {
                            line_index: line.index,
                            line_range: line.start..line.full_end,
                            name,
                            name_range: name_start..name_start + name_part.len(),
                            values,
                            values_range: values_start..values_start + inner.len(),
                        });
                    }
                }
            }
            continue;
        }
    }
    RadarScan {
        title,
        axes,
        axis_line,
        curves,
    }
}

pub(crate) fn build_radar(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> RadarView {
    let scanned = radar_scan(source);
    let curves = scanned
        .curves
        .iter()
        .enumerate()
        .map(|(index, curve)| RadarCurveItem {
            key: format!("curve:{index}"),
            index,
            name: curve.name.clone(),
            values: curve.values.clone(),
            line_index: curve.line_index,
            span: Some(SourceSpan::new(
                curve.line_range.start,
                curve.line_range.end,
                curve.line_index,
            )),
        })
        .collect::<Vec<_>>();
    let _ = (graph, layout);
    RadarView {
        title: scanned.title,
        axes: scanned.axes,
        curves,
    }
}

pub(crate) fn selection_form_radar(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Radar(view) = diagram.details() else {
        return None;
    };
    let curve = view.curves.iter().find(|curve| curve.key == key)?;
    Some(FormSpec {
        target: curve.key.clone(),
        title: format!("Radar curve {}", curve.name),
        fields: vec![
            FieldSpec {
                key: "name".to_string(),
                label: "Name".to_string(),
                value: curve.name.clone(),
                kind: FieldKind::Text,
                required: true,
            },
            FieldSpec {
                key: "values".to_string(),
                label: "Values".to_string(),
                value: curve.values.join(", "),
                kind: FieldKind::Text,
                required: true,
            },
        ],
        submit_label: "Apply".to_string(),
    })
}

fn validate_radar_name(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains('{') || trimmed.contains('}') || trimmed.contains(',') {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain braces or commas"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_radar_values(values: &[f64], axis_count: usize) -> Result<Vec<String>, EditorError> {
    if values.is_empty() || values.len() != axis_count {
        return Err(EditorError::invalid(format!(
            "a radar curve needs {axis_count} values, one per axis"
        )));
    }
    values
        .iter()
        .map(|value| {
            if !value.is_finite() || *value < 0.0 {
                return Err(EditorError::invalid(
                    "radar curve values must be finite non-negative numbers",
                ));
            }
            Ok(format_f64(*value))
        })
        .collect()
}

fn emit_radar_curve(name: &str, values: &[String]) -> String {
    format!("curve {name} {{{}}}", values.join(", "))
}

fn radar_axis_values(scanned: &RadarScan) -> Vec<String> {
    scanned.axes.clone()
}

pub(crate) fn apply_radar(
    before: &Diagram,
    edit: &RadarEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Radar {
        return Err(EditorError::unsupported(format!(
            "{} is not a radar edit",
            describe_radar(edit)
        )));
    }
    let scanned = radar_scan(source);
    match edit {
        RadarEdit::AddCurve { name, values } => {
            let name = validate_radar_name(name, "a radar curve name")?;
            let axis_count = scanned.axes.len();
            if axis_count == 0 {
                return Err(EditorError::invalid(
                    "add a radar axis before adding a curve",
                ));
            }
            if scanned.curves.iter().any(|curve| curve.name == name) {
                return Err(EditorError::invalid(format!(
                    "radar curve '{name}' already exists"
                )));
            }
            let values = validate_radar_values(values, axis_count)?;
            let line = emit_radar_curve(&name, &values);
            let source_edit = append_line(source, &line, "radar-beta");
            let expected_name = name.clone();
            let expected_values = values.clone();
            let new_index = scanned.curves.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_radar(edit),
                move |after, _| {
                    let DiagramDetails::Radar(view) = after.details() else {
                        return Err(EditorError::internal("radar view missing after edit"));
                    };
                    let curve = view
                        .curves
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new curve did not appear"))?;
                    if curve.name != expected_name || curve.values != expected_values {
                        return Err(EditorError::invalid("the radar curve did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        RadarEdit::DeleteCurve { index } => {
            let curve = scanned
                .curves
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("curve {index} was not found")))?;
            let before_count = scanned.curves.len();
            let source_edit = SourceEdit {
                range: curve.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_radar(edit),
                move |after, _| {
                    let DiagramDetails::Radar(view) = after.details() else {
                        return Err(EditorError::internal("radar view missing after edit"));
                    };
                    if view.curves.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the curve changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        RadarEdit::EditCurve {
            index,
            name,
            values,
        } => {
            let curve = scanned
                .curves
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("curve {index} was not found")))?;
            if name.is_none() && values.is_none() {
                return Err(EditorError::invalid("the radar curve edit changes nothing"));
            }
            let new_name = match name {
                Some(name) => Some(validate_radar_name(name, "a radar curve name")?),
                None => None,
            };
            if let Some(new_name) = &new_name {
                if new_name != &curve.name
                    && scanned.curves.iter().any(|other| other.name == *new_name)
                {
                    return Err(EditorError::invalid(format!(
                        "radar curve '{new_name}' already exists"
                    )));
                }
            }
            let new_values = match values {
                Some(values) => {
                    if scanned.axes.is_empty() {
                        return Err(EditorError::invalid("the radar has no axes"));
                    }
                    Some(validate_radar_values(values, scanned.axes.len())?)
                }
                None => None,
            };
            let mut edits = Vec::new();
            let expected_name = new_name.clone().unwrap_or_else(|| curve.name.clone());
            let expected_values = new_values.clone().unwrap_or_else(|| curve.values.clone());
            if let Some(name) = &new_name {
                if name != &curve.name {
                    edits.push(SourceEdit {
                        range: curve.name_range.clone(),
                        replacement: name.clone(),
                    });
                }
            }
            if let Some(values) = &new_values {
                if values != &curve.values {
                    if values.is_empty() {
                        return Err(EditorError::invalid("a radar curve needs values"));
                    }
                    edits.push(SourceEdit {
                        range: curve.values_range.clone(),
                        replacement: format!(" {}", values.join(", ")),
                    });
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid("the radar curve did not change"));
            }
            finish_edit(source, edits, describe_radar(edit), move |after, _| {
                let DiagramDetails::Radar(view) = after.details() else {
                    return Err(EditorError::internal("radar view missing after edit"));
                };
                let curve = view
                    .curves
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the curve disappeared"))?;
                if curve.name != expected_name || curve.values != expected_values {
                    return Err(EditorError::invalid("the radar curve did not change"));
                }
                Ok(())
            })
        }
        RadarEdit::AddAxis { name } => {
            let name = validate_radar_name(name, "a radar axis name")?;
            if !scanned.curves.is_empty() {
                return Err(EditorError::invalid(
                    "radar axes cannot be added while curves exist; their values would not match",
                ));
            }
            let mut axes = radar_axis_values(&scanned);
            if axes.iter().any(|axis| axis == &name) {
                return Err(EditorError::invalid(format!(
                    "radar axis '{name}' already exists"
                )));
            }
            axes.push(name.clone());
            let line = format!("axis {}", axes.join(", "));
            let source_edit =
                if let Some((_line_index, _line_range, content_range, _)) = &scanned.axis_line {
                    SourceEdit {
                        range: content_range.clone(),
                        replacement: line,
                    }
                } else {
                    scan::insert_lines_edit(
                        source,
                        header_end_pos(source),
                        &[format!("{}{}", first_indent(source), line)],
                    )
                };
            let expected_axes = axes.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_radar(edit),
                move |after, _| {
                    let DiagramDetails::Radar(view) = after.details() else {
                        return Err(EditorError::internal("radar view missing after edit"));
                    };
                    if view.axes != expected_axes {
                        return Err(EditorError::invalid("the radar axes did not change"));
                    }
                    Ok(())
                },
            )
        }
        RadarEdit::RenameAxis { index, name } => {
            let name = validate_radar_name(name, "a radar axis name")?;
            let mut axes = radar_axis_values(&scanned);
            let slot = axes
                .get_mut(*index)
                .ok_or_else(|| EditorError::not_found(format!("axis {index} was not found")))?;
            if *slot == name {
                return Err(EditorError::invalid("the radar axis name did not change"));
            }
            *slot = name.clone();
            let line = format!("axis {}", axes.join(", "));
            let source_edit = if let Some((_, _, content_range, _)) = &scanned.axis_line {
                SourceEdit {
                    range: content_range.clone(),
                    replacement: line,
                }
            } else {
                return Err(EditorError::not_found("the radar axis line was not found"));
            };
            let expected_axes = axes.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_radar(edit),
                move |after, _| {
                    let DiagramDetails::Radar(view) = after.details() else {
                        return Err(EditorError::internal("radar view missing after edit"));
                    };
                    if view.axes != expected_axes {
                        return Err(EditorError::invalid("the radar axes did not change"));
                    }
                    Ok(())
                },
            )
        }
        RadarEdit::DeleteAxis { index } => {
            if !scanned.curves.is_empty() {
                return Err(EditorError::invalid(
                    "radar axes cannot be deleted while curves exist; remove the curves first",
                ));
            }
            let mut axes = radar_axis_values(&scanned);
            if *index >= axes.len() {
                return Err(EditorError::not_found(format!(
                    "axis {index} was not found"
                )));
            }
            axes.remove(*index);
            let source_edit =
                if let Some((_, line_range, content_range, _)) = scanned.axis_line.clone() {
                    if axes.is_empty() {
                        SourceEdit {
                            range: line_range,
                            replacement: String::new(),
                        }
                    } else {
                        SourceEdit {
                            range: content_range,
                            replacement: format!("axis {}", axes.join(", ")),
                        }
                    }
                } else {
                    return Err(EditorError::not_found("the radar axis line was not found"));
                };
            let expected_axes = axes.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_radar(edit),
                move |after, _| {
                    let DiagramDetails::Radar(view) = after.details() else {
                        return Err(EditorError::internal("radar view missing after edit"));
                    };
                    if view.axes != expected_axes {
                        return Err(EditorError::invalid("the radar axes did not change"));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn form_edit_radar(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Radar(view) = diagram.details() else {
        return Err(EditorError::internal("radar view missing"));
    };
    let curve = view
        .curves
        .iter()
        .find(|curve| curve.key == key)
        .ok_or_else(|| EditorError::not_found(format!("radar selection '{key}' was not found")))?;
    let name = optional_form_value(values, "name").filter(|name| name != &curve.name);
    let values_parsed = optional_form_value(values, "values")
        .map(|raw| {
            raw.split(',')
                .map(|part| {
                    let trimmed = part.trim();
                    let parsed = trimmed.parse::<f64>().map_err(|_| {
                        EditorError::invalid(format!("invalid radar value '{trimmed}'"))
                    })?;
                    Ok(parsed)
                })
                .collect::<Result<Vec<_>, EditorError>>()
        })
        .transpose()?;
    let values_parsed = values_parsed.filter(|values| {
        values.len() != curve.values.len()
            || values
                .iter()
                .zip(curve.values.iter())
                .any(|(a, b)| (a - b.parse::<f64>().unwrap_or(f64::NAN)).abs() > 1e-9)
    });
    if name.is_none() && values_parsed.is_none() {
        return Err(EditorError::invalid("the radar curve did not change"));
    }
    Ok(Edit::Kind(KindEdit::Radar(RadarEdit::EditCurve {
        index: curve.index,
        name,
        values: values_parsed,
    })))
}
