//! Pie, quadrant and XY chart source scanners and edits (P2).

use std::ops::Range;

use super::*;
use crate::edit::{ApplyResult, Edit, SourceEdit};
use crate::error::EditorError;
use crate::scan::{self, CommentStyle, Line};
use crate::view::{
    DiagramDetails, FieldKind, FieldSpec, FormSpec, PieSliceItem, PieView, QuadrantPointItem,
    QuadrantView, SourceSpan, XYChartView, XYSeriesItem,
};

// ---- Pie -------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum PieEdit {
    SetShowData { on: bool },
    SetTitle { title: String },
    AddSlice { label: String, value: f32 },
    DeleteSlice { index: usize },
    SetSliceLabel { index: usize, label: String },
    SetSliceValue { index: usize, value: f32 },
}

pub fn describe_pie(edit: &PieEdit) -> String {
    match edit {
        PieEdit::SetShowData { on } => {
            if *on {
                "show pie values".to_string()
            } else {
                "hide pie values".to_string()
            }
        }
        PieEdit::SetTitle { title } => format!("set title '{title}'"),
        PieEdit::AddSlice { label, .. } => format!("add slice {label}"),
        PieEdit::DeleteSlice { index } => format!("delete slice {index}"),
        PieEdit::SetSliceLabel { index, label } => {
            format!("rename slice {index} to {label}")
        }
        PieEdit::SetSliceValue { index, .. } => format!("set value of slice {index}"),
    }
}

#[derive(Debug, Clone)]
struct PieSliceScan {
    line_index: usize,
    line_range: Range<usize>,
    label: String,
    label_range: Range<usize>,
    value: String,
    value_range: Range<usize>,
    raw_label: String,
}

#[derive(Debug, Clone)]
struct PieScan {
    header_line: Option<LineSpan>,
    show_data: bool,
    show_data_range: Option<Range<usize>>,
    title: Option<String>,
    slices: Vec<PieSliceScan>,
}

#[derive(Debug, Clone, Copy)]
struct LineSpan {
    index: usize,
}

fn effective<'a>(line: &'a Line<'a>) -> (&'a str, usize) {
    let stripped = scan::strip_trailing_comment(line.text, CommentStyle::PercentPercent);
    (stripped.trim_end(), line.start)
}

fn pie_scan(source: &str) -> PieScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut header_line = None;
    let mut show_data = false;
    let mut show_data_range = None;
    let mut title = None;
    let mut slices = Vec::new();
    for line in &lines {
        let (text, base) = effective(line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lead = text.len() - text.trim_start().len();
        let content_start = base + lead;
        let lower = trimmed.to_ascii_lowercase();
        if header_line.is_none() && lower.starts_with("pie") {
            header_line = Some(LineSpan { index: line.index });
            if let Some(pos) = lower.find("showdata") {
                show_data = true;
                let range = content_start + pos..content_start + pos + "showData".len();
                show_data_range = Some(range);
            }
            continue;
        }
        if lower.starts_with("showdata") {
            show_data = true;
            show_data_range = Some(content_start..content_start + trimmed.len());
            continue;
        }
        if lower.starts_with("title") {
            let rest = trimmed[5..].trim();
            if !rest.is_empty() {
                title = Some(rest.to_string());
            }
            continue;
        }
        if let Some(colon) = trimmed.find(':') {
            let label_raw = trimmed[..colon].trim();
            let value_raw = trimmed[colon + 1..].trim();
            let label = scan::unquote(label_raw).to_string();
            if label.is_empty() || value_raw.is_empty() {
                continue;
            }
            let label_lead = trimmed[..colon].len() - trimmed[..colon].trim_start().len();
            let label_start = content_start + label_lead;
            let value_lead = trimmed[colon + 1..].len() - trimmed[colon + 1..].trim_start().len();
            let value_start = content_start + colon + 1 + value_lead;
            slices.push(PieSliceScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                label,
                label_range: label_start..label_start + label_raw.len(),
                value: value_raw.to_string(),
                value_range: value_start..value_start + value_raw.len(),
                raw_label: label_raw.to_string(),
            });
        }
    }
    PieScan {
        header_line,
        show_data,
        show_data_range,
        title,
        slices,
    }
}

pub(crate) fn build_pie(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> PieView {
    let scanned = pie_scan(source);
    let mut slices: Vec<PieSliceItem> = scanned
        .slices
        .iter()
        .enumerate()
        .map(|(index, slice)| PieSliceItem {
            key: format!("slice:{index}"),
            index,
            label: slice.label.clone(),
            value: slice.value.clone(),
            line_index: slice.line_index,
            span: Some(SourceSpan::new(
                slice.line_range.start,
                slice.line_range.end,
                slice.line_index,
            )),
        })
        .collect();
    if slices.len() != graph.pie_slices.len() {
        slices = graph
            .pie_slices
            .iter()
            .enumerate()
            .map(|(index, slice)| PieSliceItem {
                key: format!("slice:{index}"),
                index,
                label: scan::unquote(&slice.label).to_string(),
                value: scan::format_number(slice.value),
                line_index: 0,
                span: None,
            })
            .collect();
    }
    let title = graph
        .pie_title
        .as_ref()
        .map(|title| scan::unquote(title).to_string())
        .or(scanned.title);
    let _ = layout;
    PieView {
        title,
        show_data: graph.pie_show_data || scanned.show_data,
        slices,
    }
}

fn validate_pie_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a pie slice label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid("a pie slice label must not be empty"));
    }
    if trimmed.contains(':') {
        return Err(EditorError::invalid(
            "a pie slice label cannot contain ':' because the Mermaid renderer splits on the first colon",
        ));
    }
    if trimmed.contains('"') && trimmed.contains('\'') {
        return Err(EditorError::invalid(
            "a pie slice label containing both quote characters cannot be quoted safely",
        ));
    }
    if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        if !((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
        {
            return Err(EditorError::invalid(
                "a pie slice label cannot start with an unmatched quote",
            ));
        }
    }
    Ok(trimmed.to_string())
}

fn emit_pie_label(label: &str, quote_style: Option<char>) -> Result<String, EditorError> {
    let label = validate_pie_label(label)?;
    if let Some(style) = quote_style {
        if !label.contains(style) {
            return Ok(format!("{style}{label}{style}"));
        }
    }
    if label.contains('"') {
        if label.contains('\'') {
            return Err(EditorError::invalid(
                "the pie slice label cannot be quoted safely",
            ));
        }
        Ok(format!("'{label}'"))
    } else if label.contains('\'') {
        Ok(format!("\"{label}\""))
    } else if label.starts_with('"') || label.starts_with('\'') {
        Ok(format!("\"{label}\""))
    } else {
        Ok(label)
    }
}

fn validate_pie_value(value: f32) -> Result<String, EditorError> {
    if !value.is_finite() || value < 0.0 {
        return Err(EditorError::invalid(
            "a pie slice value must be a finite non-negative number",
        ));
    }
    Ok(scan::format_number(value))
}

fn first_indent(source: &str) -> String {
    for line in scan::lines_with_spans(source) {
        let trimmed = line.text.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with("pie") {
            continue;
        }
        if !line.indent().is_empty() {
            return line.indent().to_string();
        }
    }
    "  ".to_string()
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

fn line_at(source: &str, index: usize) -> Option<Line<'_>> {
    scan::lines_with_spans(source)
        .into_iter()
        .find(|line| line.index == index)
}

pub(crate) fn apply_pie(
    before: &Diagram,
    edit: &PieEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Pie {
        return Err(EditorError::unsupported(format!(
            "{} is not a pie chart edit",
            describe_pie(edit)
        )));
    }
    let scanned = pie_scan(source);
    match edit {
        PieEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        PieEdit::SetShowData { on } => {
            let source_edit = if *on {
                if scanned.show_data {
                    return Err(EditorError::invalid("showData is already on"));
                }
                if let Some(header) = scanned.header_line {
                    let line = line_at(source, header.index)
                        .ok_or_else(|| EditorError::internal("pie header missing"))?;
                    let trimmed = line.text.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    let pie_start = lower.find("pie").unwrap_or(0);
                    let insert_at = line.start
                        + (line.text.len() - line.text.trim_start().len())
                        + pie_start
                        + 3;
                    let _ = trimmed;
                    SourceEdit {
                        range: insert_at..insert_at,
                        replacement: " showData".to_string(),
                    }
                } else {
                    append_line(source, "showData", "pie")
                }
            } else {
                let range = scanned
                    .show_data_range
                    .ok_or_else(|| EditorError::invalid("showData is not enabled in the source"))?;
                let mut start = range.start;
                let containing = scan::lines_with_spans(source)
                    .into_iter()
                    .find(|line| range.start >= line.start && range.start <= line.end)
                    .ok_or_else(|| EditorError::internal("showData line missing"))?;
                if containing.trimmed().to_ascii_lowercase().starts_with("pie") {
                    // Removing the token from the header line; also remove one preceding space.
                    if start > 0 && source.as_bytes()[start - 1] == b' ' {
                        start -= 1;
                    }
                    SourceEdit {
                        range: start..range.end,
                        replacement: String::new(),
                    }
                } else {
                    // Standalone `showData` line: remove the whole line.
                    SourceEdit {
                        range: containing.start..containing.full_end,
                        replacement: String::new(),
                    }
                }
            };
            let expected = *on;
            finish_edit(
                source,
                vec![source_edit],
                describe_pie(edit),
                move |after, _| {
                    if after.graph().pie_show_data != expected {
                        return Err(EditorError::invalid(
                            "the pie showData setting did not change",
                        ));
                    }
                    Ok(())
                },
            )
        }
        PieEdit::AddSlice { label, value } => {
            let emitted_label = emit_pie_label(label, None)?;
            let emitted_value = validate_pie_value(*value)?;
            let source_edit =
                append_line(source, &format!("{emitted_label}: {emitted_value}"), "pie");
            let expected_label = validate_pie_label(label)?;
            let expected_value = emitted_value.clone();
            let new_index = scanned.slices.len();
            finish_edit(
                source,
                vec![source_edit],
                describe_pie(edit),
                move |after, _| {
                    let DiagramDetails::Pie(view) = after.details() else {
                        return Err(EditorError::internal("pie view missing after edit"));
                    };
                    let slice = view
                        .slices
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new slice did not appear"))?;
                    if slice.label != expected_label || slice.value != expected_value {
                        return Err(EditorError::invalid("the pie slice did not round-trip"));
                    }
                    Ok(())
                },
            )
        }
        PieEdit::DeleteSlice { index } => {
            let slice = scanned
                .slices
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("slice {index} was not found")))?;
            let before_count = scanned.slices.len();
            let source_edit = SourceEdit {
                range: slice.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_pie(edit),
                move |after, _| {
                    let DiagramDetails::Pie(view) = after.details() else {
                        return Err(EditorError::internal("pie view missing after edit"));
                    };
                    if view.slices.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the slice changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        PieEdit::SetSliceLabel { index, label } => {
            let slice = scanned
                .slices
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("slice {index} was not found")))?;
            let style = slice
                .raw_label
                .chars()
                .next()
                .filter(|ch| (*ch == '"' || *ch == '\'') && slice.raw_label.ends_with(*ch));
            let emitted = emit_pie_label(label, style)?;
            let source_edit = SourceEdit {
                range: slice.label_range.clone(),
                replacement: emitted,
            };
            let expected = validate_pie_label(label)?;
            finish_edit(
                source,
                vec![source_edit],
                describe_pie(edit),
                move |after, _| {
                    let DiagramDetails::Pie(view) = after.details() else {
                        return Err(EditorError::internal("pie view missing after edit"));
                    };
                    let slice = view
                        .slices
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the slice disappeared"))?;
                    if slice.label != expected {
                        return Err(EditorError::invalid("the slice label did not change"));
                    }
                    Ok(())
                },
            )
        }
        PieEdit::SetSliceValue { index, value } => {
            let slice = scanned
                .slices
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("slice {index} was not found")))?;
            let emitted = validate_pie_value(*value)?;
            let source_edit = SourceEdit {
                range: slice.value_range.clone(),
                replacement: emitted.clone(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_pie(edit),
                move |after, _| {
                    let DiagramDetails::Pie(view) = after.details() else {
                        return Err(EditorError::internal("pie view missing after edit"));
                    };
                    let slice = view
                        .slices
                        .get(*index)
                        .ok_or_else(|| EditorError::invalid("the slice disappeared"))?;
                    if slice.value != emitted {
                        return Err(EditorError::invalid("the slice value did not change"));
                    }
                    Ok(())
                },
            )
        }
    }
}

pub(crate) fn selection_form_pie(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Pie(view) = diagram.details() else {
        return None;
    };
    if let Some(slice) = view.slices.iter().find(|slice| slice.key == key) {
        return Some(FormSpec {
            target: slice.key.clone(),
            title: format!("Slice {}", slice.label),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: slice.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "value".to_string(),
                    label: "Value".to_string(),
                    value: slice.value.clone(),
                    kind: FieldKind::Number,
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit_pie(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Pie(view) = diagram.details() else {
        return Err(EditorError::internal("pie view missing"));
    };
    let slice = view
        .slices
        .iter()
        .find(|slice| slice.key == key)
        .ok_or_else(|| EditorError::not_found(format!("pie selection '{key}' was not found")))?;
    if let Some(value) = optional_form_value(values, "value") {
        let parsed = scan::parse_finite(&value, "a pie slice value")?;
        if !value.trim().is_empty() && scan::format_number(parsed) != slice.value {
            return Ok(Edit::Kind(KindEdit::Pie(PieEdit::SetSliceValue {
                index: slice.index,
                value: parsed,
            })));
        }
    }
    if let Some(label) = optional_form_value(values, "label") {
        if label != slice.label {
            return Ok(Edit::Kind(KindEdit::Pie(PieEdit::SetSliceLabel {
                index: slice.index,
                label,
            })));
        }
    }
    Err(EditorError::invalid("the pie slice did not change"))
}

// ---- Quadrant --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum QuadrantEdit {
    SetTitle {
        title: String,
    },
    SetXAxis {
        left: String,
        right: String,
    },
    SetYAxis {
        bottom: String,
        top: String,
    },
    SetQuadrantLabel {
        index: usize,
        label: String,
    },
    AddPoint {
        label: String,
        x: f32,
        y: f32,
    },
    DeletePoint {
        index: usize,
    },
    EditPoint {
        index: usize,
        label: Option<String>,
        x: Option<f32>,
        y: Option<f32>,
    },
}

pub fn describe_quadrant(edit: &QuadrantEdit) -> String {
    match edit {
        QuadrantEdit::SetTitle { title } => format!("set title '{title}'"),
        QuadrantEdit::SetXAxis { .. } => "set quadrant x-axis labels".to_string(),
        QuadrantEdit::SetYAxis { .. } => "set quadrant y-axis labels".to_string(),
        QuadrantEdit::SetQuadrantLabel { index, label } => {
            format!("set quadrant-{index} to {label}")
        }
        QuadrantEdit::AddPoint { label, .. } => format!("add quadrant point {label}"),
        QuadrantEdit::DeletePoint { index } => format!("delete quadrant point {index}"),
        QuadrantEdit::EditPoint { index, .. } => format!("edit quadrant point {index}"),
    }
}

#[derive(Debug, Clone)]
struct QuadrantPointScan {
    line_index: usize,
    line_range: Range<usize>,
    label: String,
    label_range: Range<usize>,
    x: String,
    x_range: Range<usize>,
    y: String,
    y_range: Range<usize>,
    suffix: String,
}

#[derive(Debug, Clone)]
struct AxisScan {
    value_range: Range<usize>,
    left: String,
    right: String,
}

#[derive(Debug, Clone)]
struct QuadrantScan {
    title: Option<String>,
    x_axis: Option<AxisScan>,
    y_axis: Option<AxisScan>,
    quadrant_labels: [Option<String>; 4],
    quadrant_lines: [Option<(usize, Range<usize>, Range<usize>)>; 4], // line idx, line_range, label_range
    points: Vec<QuadrantPointScan>,
    has_class_style: bool,
}

fn parse_axis(text: &str, base: usize) -> Option<AxisScan> {
    let trimmed = text.trim();
    let (kw_len, _) = if trimmed.to_ascii_lowercase().starts_with("x-axis") {
        (6usize, 0)
    } else if trimmed.to_ascii_lowercase().starts_with("y-axis") {
        (6usize, 0)
    } else {
        return None;
    };
    let rest = trimmed[kw_len..].trim();
    if rest.is_empty() {
        return None;
    }
    let (left, right) = rest.split_once("-->")?;
    let left = left.trim().to_string();
    let right = right.trim().to_string();
    let lead = text.len() - text.trim_start().len();
    let value_lead = trimmed[kw_len..].len() - trimmed[kw_len..].trim_start().len();
    let value_start = base + lead + kw_len + value_lead;
    Some(AxisScan {
        value_range: value_start..value_start + trimmed[kw_len..].trim().len(),
        left,
        right,
    })
}

fn quadrant_scan(source: &str) -> QuadrantScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut x_axis = None;
    let mut y_axis = None;
    let mut quadrant_labels: [Option<String>; 4] = [None, None, None, None];
    let mut quadrant_lines: [Option<(usize, Range<usize>, Range<usize>)>; 4] =
        [None, None, None, None];
    let mut points = Vec::new();
    let mut has_class_style = false;
    for line in &lines {
        let (text, base) = effective(line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let lead = text.len() - text.trim_start().len();
        let content_start = base + lead;
        if lower.starts_with("quadrantchart") {
            continue;
        }
        if lower.starts_with("title") {
            let rest = trimmed[5..].trim();
            if !rest.is_empty() {
                title = Some(rest.to_string());
            }
            continue;
        }
        if lower.starts_with("x-axis") {
            if let Some(axis) = parse_axis(text, base) {
                x_axis = Some(axis);
            }
            continue;
        }
        if lower.starts_with("y-axis") {
            if let Some(axis) = parse_axis(text, base) {
                y_axis = Some(axis);
            }
            continue;
        }
        if lower.starts_with("quadrant-") {
            let rest = &trimmed[9..];
            if let Some(ch) = rest.chars().next().and_then(|c| c.to_digit(10)) {
                if (1..=4).contains(&ch) {
                    let label = trimmed[10..].trim();
                    let label_start = content_start
                        + 10
                        + (trimmed[10..].len() - trimmed[10..].trim_start().len());
                    quadrant_labels[(ch - 1) as usize] = Some(label.to_string());
                    quadrant_lines[(ch - 1) as usize] = Some((
                        line.index,
                        line.start..line.full_end,
                        label_start..label_start + label.len(),
                    ));
                }
            }
            continue;
        }
        if lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
        {
            has_class_style = true;
            continue;
        }
        if let Some(colon) = trimmed.find(':') {
            let label_raw = trimmed[..colon].trim();
            let label = label_raw.to_string();
            let right = trimmed[colon + 1..].trim();
            if label.is_empty() || right.is_empty() {
                continue;
            }
            let label_lead = trimmed[..colon].len() - trimmed[..colon].trim_start().len();
            let label_start = content_start + label_lead;
            let right_lead = trimmed[colon + 1..].len() - trimmed[colon + 1..].trim_start().len();
            let right_start = content_start + colon + 1 + right_lead;
            let (x_str, y_str, x_start, y_start, suffix) = if right.starts_with('[') {
                let Some(close) = right.find(']') else {
                    continue;
                };
                let inner = &right[1..close];
                let inner_abs = right_start + 1;
                let mut parts = inner.split(',').map(|part| part.trim());
                let (Some(x_str), Some(y_str)) = (parts.next(), parts.next()) else {
                    continue;
                };
                if x_str.parse::<f32>().is_err() || y_str.parse::<f32>().is_err() {
                    continue;
                }
                let x_rel = inner.find(x_str).unwrap_or(0);
                let x_start = inner_abs + x_rel;
                let after_x = x_rel + x_str.len();
                let comma_rel = inner[after_x..]
                    .find(',')
                    .map(|rel| after_x + rel)
                    .unwrap_or(inner.len());
                let after_comma = &inner[comma_rel + 1..];
                let y_rel = comma_rel + 1 + (after_comma.len() - after_comma.trim_start().len());
                let y_start = inner_abs + y_rel;
                (
                    x_str.to_string(),
                    y_str.to_string(),
                    x_start,
                    y_start,
                    right[close + 1..].trim().to_string(),
                )
            } else {
                let Some(comma) = right.find(',') else {
                    continue;
                };
                let x_raw = right[..comma].trim();
                let rest = &right[comma + 1..];
                let y_raw_full = rest.trim_start();
                if x_raw.is_empty() || y_raw_full.is_empty() {
                    continue;
                }
                let suffix_at = y_raw_full.find(":::").unwrap_or(y_raw_full.len());
                let y_raw = y_raw_full[..suffix_at].trim_end();
                let suffix = y_raw_full[suffix_at..].trim();
                if x_raw.parse::<f32>().is_err() || y_raw.parse::<f32>().is_err() {
                    continue;
                }
                let x_lead = right[..comma].len() - right[..comma].trim_start().len();
                let rest_lead = rest.len() - rest.trim_start().len();
                let y_start = right_start + comma + 1 + rest_lead;
                (
                    x_raw.to_string(),
                    y_raw.to_string(),
                    right_start + x_lead,
                    y_start,
                    suffix.to_string(),
                )
            };
            if !suffix.is_empty() {
                has_class_style = true;
            }
            let x_end = x_start + x_str.len();
            let y_end = y_start + y_str.len();
            points.push(QuadrantPointScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                label: label.clone(),
                label_range: label_start..label_start + label_raw.len(),
                x: x_str.clone(),
                x_range: x_start..x_end,
                y: y_str.clone(),
                y_range: y_start..y_end,
                suffix,
            });
        }
    }
    QuadrantScan {
        title,
        x_axis,
        y_axis,
        quadrant_labels,
        quadrant_lines,
        points,
        has_class_style,
    }
}

pub(crate) fn build_quadrant(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> QuadrantView {
    let scanned = quadrant_scan(source);
    let title = scanned.title.or_else(|| graph.quadrant.title.clone());
    let points: Vec<QuadrantPointItem> = scanned
        .points
        .iter()
        .enumerate()
        .map(|(index, point)| QuadrantPointItem {
            key: format!("point:{index}"),
            index,
            label: point.label.clone(),
            x: point.x.clone(),
            y: point.y.clone(),
            suffix: point.suffix.clone(),
            line_index: point.line_index,
            span: Some(SourceSpan::new(
                point.line_range.start,
                point.line_range.end,
                point.line_index,
            )),
        })
        .collect();
    let _ = layout;
    QuadrantView {
        title,
        x_left: scanned
            .x_axis
            .as_ref()
            .map(|axis| axis.left.clone())
            .or_else(|| graph.quadrant.x_axis_left.clone()),
        x_right: scanned
            .x_axis
            .as_ref()
            .map(|axis| axis.right.clone())
            .or_else(|| graph.quadrant.x_axis_right.clone()),
        y_bottom: scanned
            .y_axis
            .as_ref()
            .map(|axis| axis.left.clone())
            .or_else(|| graph.quadrant.y_axis_bottom.clone()),
        y_top: scanned
            .y_axis
            .as_ref()
            .map(|axis| axis.right.clone())
            .or_else(|| graph.quadrant.y_axis_top.clone()),
        quadrant_labels: scanned.quadrant_labels,
        points,
    }
}

fn validate_axis_part(text: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(text, what)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains("-->") {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain '-->' because the renderer splits the axis on it"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_quadrant_point_label(label: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, "a quadrant point label")?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(
            "a quadrant point label must not be empty",
        ));
    }
    if trimmed.contains(':') || trimmed.contains('[') || trimmed.contains(']') {
        return Err(EditorError::invalid(
            "a quadrant point label cannot contain ':' or brackets",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_quadrant_coord(value: f32, what: &str) -> Result<String, EditorError> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(EditorError::invalid(format!(
            "{what} must be between 0 and 1"
        )));
    }
    Ok(scan::format_number(value))
}

fn append_quadrant_line(source: &str, text: &str) -> SourceEdit {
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
            replacement: format!("quadrantChart\n{line}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{line}"),
        }
    }
}

pub(crate) fn apply_quadrant(
    before: &Diagram,
    edit: &QuadrantEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::Quadrant {
        return Err(EditorError::unsupported(format!(
            "{} is not a quadrant chart edit",
            describe_quadrant(edit)
        )));
    }
    let scanned = quadrant_scan(source);
    match edit {
        QuadrantEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        QuadrantEdit::SetXAxis { left, right } => {
            let left = validate_axis_part(left, "an x-axis left label")?;
            let right = validate_axis_part(right, "an x-axis right label")?;
            let emitted = format!("{left} --> {right}");
            let source_edit = if let Some(axis) = &scanned.x_axis {
                SourceEdit {
                    range: axis.value_range.clone(),
                    replacement: emitted,
                }
            } else {
                append_quadrant_line(source, &format!("x-axis {emitted}"))
            };
            if let Some(axis) = &scanned.x_axis {
                if axis.left == left && axis.right == right {
                    return Ok(super::no_op_result(source, describe_quadrant(edit)));
                }
            }
            let expected_left = left.clone();
            let expected_right = right.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_quadrant(edit),
                move |after, _| {
                    let DiagramDetails::Quadrant(view) = after.details() else {
                        return Err(EditorError::internal("quadrant view missing after edit"));
                    };
                    if view.x_left != Some(expected_left) || view.x_right != Some(expected_right) {
                        return Err(EditorError::invalid("the x-axis labels did not change"));
                    }
                    Ok(())
                },
            )
        }
        QuadrantEdit::SetYAxis { bottom, top } => {
            let bottom = validate_axis_part(bottom, "a y-axis bottom label")?;
            let top = validate_axis_part(top, "a y-axis top label")?;
            let emitted = format!("{bottom} --> {top}");
            let source_edit = if let Some(axis) = &scanned.y_axis {
                SourceEdit {
                    range: axis.value_range.clone(),
                    replacement: emitted,
                }
            } else {
                append_quadrant_line(source, &format!("y-axis {emitted}"))
            };
            if let Some(axis) = &scanned.y_axis {
                if axis.left == bottom && axis.right == top {
                    return Ok(super::no_op_result(source, describe_quadrant(edit)));
                }
            }
            let expected_bottom = bottom.clone();
            let expected_top = top.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_quadrant(edit),
                move |after, _| {
                    let DiagramDetails::Quadrant(view) = after.details() else {
                        return Err(EditorError::internal("quadrant view missing after edit"));
                    };
                    if view.y_bottom != Some(expected_bottom) || view.y_top != Some(expected_top) {
                        return Err(EditorError::invalid("the y-axis labels did not change"));
                    }
                    Ok(())
                },
            )
        }
        QuadrantEdit::SetQuadrantLabel { index, label } => {
            if !(1..=4).contains(index) {
                return Err(EditorError::invalid(
                    "a quadrant number must be 1, 2, 3 or 4",
                ));
            }
            scan::require_one_line(label, "a quadrant label")?;
            let label = label.trim().to_string();
            if label.is_empty() {
                return Err(EditorError::invalid("a quadrant label must not be empty"));
            }
            let slot = *index - 1;
            let source_edit =
                if let Some((_, _, label_range)) = scanned.quadrant_lines[slot].clone() {
                    SourceEdit {
                        range: label_range,
                        replacement: label.clone(),
                    }
                } else {
                    append_quadrant_line(source, &format!("quadrant-{index} {label}"))
                };
            let expected_index = *index - 1;
            let expected_label = label.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_quadrant(edit),
                move |after, _| {
                    let DiagramDetails::Quadrant(view) = after.details() else {
                        return Err(EditorError::internal("quadrant view missing after edit"));
                    };
                    if view.quadrant_labels[expected_index].as_deref()
                        != Some(expected_label.as_str())
                    {
                        return Err(EditorError::invalid("the quadrant label did not change"));
                    }
                    Ok(())
                },
            )
        }
        QuadrantEdit::AddPoint { label, x, y } => {
            let label = validate_quadrant_point_label(label)?;
            let x_text = validate_quadrant_coord(*x, "a quadrant x coordinate")?;
            let y_text = validate_quadrant_coord(*y, "a quadrant y coordinate")?;
            let line = format!("{label}: [{x_text}, {y_text}]");
            let source_edit = append_quadrant_line(source, &line);
            let new_index = scanned.points.len();
            let expected_label = label.clone();
            let expected_x = *x;
            let expected_y = *y;
            let has_class_style = scanned.has_class_style;
            finish_edit(
                source,
                vec![source_edit],
                describe_quadrant(edit),
                move |after, _| {
                    let DiagramDetails::Quadrant(view) = after.details() else {
                        return Err(EditorError::internal("quadrant view missing after edit"));
                    };
                    let point = view
                        .points
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new point did not appear"))?;
                    if point.label != expected_label {
                        return Err(EditorError::invalid("the point label is wrong"));
                    }
                    let parsed_x = point.x.parse::<f32>().unwrap_or(f32::NAN);
                    let parsed_y = point.y.parse::<f32>().unwrap_or(f32::NAN);
                    if (parsed_x - expected_x).abs() > 1e-4 || (parsed_y - expected_y).abs() > 1e-4
                    {
                        return Err(EditorError::invalid("the point coordinates are wrong"));
                    }
                    if !has_class_style && point.suffix.is_empty() {
                        let graph_point = after.graph().quadrant.points.get(new_index);
                        if graph_point.is_some_and(|gp| {
                            (gp.x - expected_x).abs() > 1e-4 || (gp.y - expected_y).abs() > 1e-4
                        }) {
                            return Err(EditorError::invalid(
                                "the renderer parsed different point coordinates",
                            ));
                        }
                    }
                    Ok(())
                },
            )
        }
        QuadrantEdit::DeletePoint { index } => {
            let point = scanned
                .points
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("point {index} was not found")))?;
            let before_count = scanned.points.len();
            let source_edit = SourceEdit {
                range: point.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_quadrant(edit),
                move |after, _| {
                    let DiagramDetails::Quadrant(view) = after.details() else {
                        return Err(EditorError::internal("quadrant view missing after edit"));
                    };
                    if view.points.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the point changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        QuadrantEdit::EditPoint { index, label, x, y } => {
            let point = scanned
                .points
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("point {index} was not found")))?;
            let mut edits = Vec::new();
            let mut expected_label = point.label.clone();
            let mut expected_x = point.x.clone();
            let mut expected_y = point.y.clone();
            if let Some(new_label) = label {
                let validated = validate_quadrant_point_label(new_label)?;
                if validated != point.label {
                    expected_label = validated.clone();
                    edits.push(SourceEdit {
                        range: point.label_range.clone(),
                        replacement: validated,
                    });
                }
            }
            if let Some(new_x) = x {
                let text = validate_quadrant_coord(*new_x, "a quadrant x coordinate")?;
                if (*new_x - point.x.parse::<f32>().unwrap_or(f32::NAN)).abs() > 1e-6 {
                    expected_x = text.clone();
                    edits.push(SourceEdit {
                        range: point.x_range.clone(),
                        replacement: text,
                    });
                }
            }
            if let Some(new_y) = y {
                let text = validate_quadrant_coord(*new_y, "a quadrant y coordinate")?;
                if (*new_y - point.y.parse::<f32>().unwrap_or(f32::NAN)).abs() > 1e-6 {
                    expected_y = text.clone();
                    edits.push(SourceEdit {
                        range: point.y_range.clone(),
                        replacement: text,
                    });
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid("the point did not change"));
            }
            finish_edit(source, edits, describe_quadrant(edit), move |after, _| {
                let DiagramDetails::Quadrant(view) = after.details() else {
                    return Err(EditorError::internal("quadrant view missing after edit"));
                };
                let point = view
                    .points
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the point disappeared"))?;
                if point.label != expected_label || point.x != expected_x || point.y != expected_y {
                    return Err(EditorError::invalid("the point did not change as expected"));
                }
                Ok(())
            })
        }
    }
}

pub(crate) fn selection_form_quadrant(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::Quadrant(view) = diagram.details() else {
        return None;
    };
    if let Some(point) = view.points.iter().find(|point| point.key == key) {
        return Some(FormSpec {
            target: point.key.clone(),
            title: format!("Point {}", point.label),
            fields: vec![
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: point.label.clone(),
                    kind: FieldKind::Text,
                    required: true,
                },
                FieldSpec {
                    key: "x".to_string(),
                    label: "X".to_string(),
                    value: point.x.clone(),
                    kind: FieldKind::Number,
                    required: true,
                },
                FieldSpec {
                    key: "y".to_string(),
                    label: "Y".to_string(),
                    value: point.y.clone(),
                    kind: FieldKind::Number,
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit_quadrant(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::Quadrant(view) = diagram.details() else {
        return Err(EditorError::internal("quadrant view missing"));
    };
    let point = view
        .points
        .iter()
        .find(|point| point.key == key)
        .ok_or_else(|| {
            EditorError::not_found(format!("quadrant selection '{key}' was not found"))
        })?;
    let label = optional_form_value(values, "label");
    let x = optional_form_value(values, "x")
        .map(|value| scan::parse_finite(&value, "a quadrant x coordinate"))
        .transpose()?;
    let y = optional_form_value(values, "y")
        .map(|value| scan::parse_finite(&value, "a quadrant y coordinate"))
        .transpose()?;
    let label = label.filter(|value| value != &point.label);
    let x = x.filter(|value| (value - point.x.parse::<f32>().unwrap_or(f32::NAN)).abs() > 1e-6);
    let y = y.filter(|value| (value - point.y.parse::<f32>().unwrap_or(f32::NAN)).abs() > 1e-6);
    if label.is_none() && x.is_none() && y.is_none() {
        return Err(EditorError::invalid("the quadrant point did not change"));
    }
    Ok(Edit::Kind(KindEdit::Quadrant(QuadrantEdit::EditPoint {
        index: point.index,
        label,
        x,
        y,
    })))
}

// ---- XYChart ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesKind {
    Bar,
    Line,
}

impl SeriesKind {
    fn keyword(self) -> &'static str {
        match self {
            SeriesKind::Bar => "bar",
            SeriesKind::Line => "line",
        }
    }

    fn name(self) -> &'static str {
        match self {
            SeriesKind::Bar => "Bar",
            SeriesKind::Line => "Line",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum XYChartEdit {
    SetTitle {
        title: String,
    },
    SetXAxisLabel {
        label: String,
    },
    SetXAxisCategories {
        categories: Vec<String>,
    },
    SetYAxis {
        label: Option<String>,
        min: Option<f32>,
        max: Option<f32>,
    },
    AddSeries {
        kind: SeriesKind,
        label: Option<String>,
        values: Vec<f32>,
    },
    DeleteSeries {
        index: usize,
    },
    EditSeries {
        index: usize,
        kind: Option<SeriesKind>,
        label: Option<Option<String>>,
        values: Option<Vec<f32>>,
    },
}

pub fn describe_xychart(edit: &XYChartEdit) -> String {
    match edit {
        XYChartEdit::SetTitle { title } => format!("set title '{title}'"),
        XYChartEdit::SetXAxisLabel { label } => format!("set x-axis label '{label}'"),
        XYChartEdit::SetXAxisCategories { .. } => "set x-axis categories".to_string(),
        XYChartEdit::SetYAxis { .. } => "set y-axis".to_string(),
        XYChartEdit::AddSeries { kind, .. } => format!("add {} series", kind.keyword()),
        XYChartEdit::DeleteSeries { index } => format!("delete series {index}"),
        XYChartEdit::EditSeries { index, .. } => format!("edit series {index}"),
    }
}

#[derive(Debug, Clone)]
struct XAxisScan {
    line_index: usize,
    line_range: Range<usize>,
    value_range: Range<usize>,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    categories_range: Option<Range<usize>>,
    categories: Vec<String>,
    range_form: bool,
}

#[derive(Debug, Clone)]
struct YAxisScan {
    value_range: Range<usize>,
    label: Option<String>,
    min: Option<String>,
    max: Option<String>,
}

#[derive(Debug, Clone)]
struct SeriesScan {
    line_index: usize,
    line_range: Range<usize>,
    content_range: Range<usize>,
    kind: SeriesKind,
    kind_range: Range<usize>,
    label: Option<String>,
    label_range: Option<Range<usize>>,
    values: Vec<String>,
    values_inner_range: Option<Range<usize>>,
}

#[derive(Debug, Clone)]
struct XYScan {
    title: Option<String>,
    x_axis: Option<XAxisScan>,
    y_axis: Option<YAxisScan>,
    series: Vec<SeriesScan>,
}

fn quote_category(category: &str) -> Result<String, EditorError> {
    let trimmed = category.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid("an x-axis category must not be empty"));
    }
    if trimmed.contains(',') || trimmed.contains('[') || trimmed.contains(']') {
        return scan::double_quoted(trimmed, "an x-axis category");
    }
    Ok(trimmed.to_string())
}

fn parse_categories(raw: &str) -> Vec<String> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    scan::split_outside_quotes(inner, ',')
        .into_iter()
        .map(|(start, end)| scan::unquote(inner[start..end].trim()).to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

fn xy_scan(source: &str) -> XYScan {
    let lines = scan::code_lines(source, CommentStyle::PercentPercent);
    let mut title = None;
    let mut x_axis = None;
    let mut y_axis = None;
    let mut series = Vec::new();
    for line in &lines {
        let (text, base) = effective(line);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let lead = text.len() - text.trim_start().len();
        let content_start = base + lead;
        let content_range = content_start..content_start + trimmed.len();
        if lower.starts_with("xychart") {
            continue;
        }
        if lower.starts_with("title") {
            let rest = trimmed[5..].trim();
            if !rest.is_empty() {
                title = Some(scan::unquote(rest).to_string());
            }
            continue;
        }
        if lower.starts_with("x-axis") {
            let rest_raw = &trimmed[6..];
            let rest = rest_raw.trim();
            if rest.is_empty() {
                x_axis = Some(XAxisScan {
                    line_index: line.index,
                    line_range: line.start..line.full_end,
                    value_range: content_start + 6..content_start + 6,
                    label: None,
                    label_range: None,
                    categories_range: None,
                    categories: Vec::new(),
                    range_form: false,
                });
                continue;
            }
            let value_lead = rest_raw.len() - rest_raw.trim_start().len();
            let value_start = content_start + 6 + value_lead;
            let value_range = value_start..value_start + rest.len();
            let bracket = rest.find('[');
            let range_form = rest.contains("-->");
            let (label, label_range, categories_range, categories) = if let Some(bracket_idx) =
                bracket
            {
                let label_part = rest[..bracket_idx].trim();
                let label = if label_part.is_empty() {
                    None
                } else {
                    Some(scan::unquote(label_part).to_string())
                };
                let label_lead = rest[..bracket_idx].len() - rest[..bracket_idx].trim_start().len();
                let label_range = label.as_ref().map(|label| {
                    let quote = if rest[..bracket_idx].trim_start().starts_with('"') {
                        1
                    } else {
                        0
                    };
                    let start = value_start + label_lead + quote;
                    start..start + label.len()
                });
                let close = rest.rfind(']').unwrap_or(rest.len());
                let cat_range = value_start + bracket_idx + 1..value_start + close;
                let cats = parse_categories(&rest[bracket_idx..=close]);
                (label, label_range, Some(cat_range), cats)
            } else {
                (None, None, None, parse_categories(rest))
            };
            x_axis = Some(XAxisScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                value_range,
                label,
                label_range,
                categories_range,
                categories,
                range_form,
            });
            continue;
        }
        if lower.starts_with("y-axis") {
            let rest_raw = &trimmed[6..];
            let rest = rest_raw.trim();
            let value_lead = rest_raw.len() - rest_raw.trim_start().len();
            let value_start = content_start + 6 + value_lead;
            let value_range = value_start..value_start + rest.len();
            let (label, min, max) = if let Some(arrow) = rest.find("-->") {
                let before = rest[..arrow].trim();
                let after = rest[arrow + 3..].trim();
                let min_str = before.split_whitespace().last().unwrap_or("");
                let min = if min_str.parse::<f32>().is_ok() {
                    Some(min_str.to_string())
                } else {
                    None
                };
                let max = if after.parse::<f32>().is_ok() {
                    Some(after.to_string())
                } else {
                    None
                };
                let label_part = before.trim_end_matches(min_str).trim();
                let label = if label_part.is_empty() {
                    None
                } else {
                    Some(scan::unquote(label_part).to_string())
                };
                (label, min, max)
            } else if rest.is_empty() {
                (None, None, None)
            } else {
                (Some(scan::unquote(rest).to_string()), None, None)
            };
            if !rest.is_empty() {
                y_axis = Some(YAxisScan {
                    value_range,
                    label,
                    min,
                    max,
                });
            }
            continue;
        }
        if lower.starts_with("bar") || lower.starts_with("line") {
            let (kind, kw_len) = if lower.starts_with("bar") {
                (SeriesKind::Bar, 3usize)
            } else {
                (SeriesKind::Line, 4usize)
            };
            let rest_raw = &trimmed[kw_len..];
            let rest = rest_raw.trim();
            if rest.is_empty() {
                continue;
            }
            let value_lead = rest_raw.len() - rest_raw.trim_start().len();
            let after_kind = content_start + kw_len + value_lead;
            let (label, label_range, values_part, values_part_start, has_brackets) =
                if let Some(bracket_idx) = rest.find('[') {
                    let label_part = rest[..bracket_idx].trim();
                    let label = if label_part.is_empty() {
                        None
                    } else {
                        Some(scan::unquote(label_part).to_string())
                    };
                    let label_lead =
                        rest[..bracket_idx].len() - rest[..bracket_idx].trim_start().len();
                    let label_range = label.as_ref().map(|_| {
                        let start = after_kind + label_lead;
                        start..start + label_part.len()
                    });
                    (
                        label,
                        label_range,
                        &rest[bracket_idx..],
                        after_kind + bracket_idx,
                        true,
                    )
                } else {
                    (None, None, rest, after_kind, false)
                };
            let values = parse_categories(values_part)
                .into_iter()
                .collect::<Vec<_>>();
            let values = if values.is_empty() {
                values_part
                    .trim()
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .split(',')
                    .map(|part| part.trim().to_string())
                    .filter(|part| !part.is_empty())
                    .collect()
            } else {
                values
            };
            let values_inner_range = if has_brackets {
                let open = values_part.find('[').unwrap_or(0);
                let close = values_part.rfind(']').unwrap_or(values_part.len());
                if close > open {
                    Some(values_part_start + open + 1..values_part_start + close)
                } else {
                    None
                }
            } else {
                None
            };
            let kind_quote = 0;
            let _ = kind_quote;
            series.push(SeriesScan {
                line_index: line.index,
                line_range: line.start..line.full_end,
                content_range: content_range.clone(),
                kind,
                kind_range: content_start..content_start + kw_len,
                label,
                label_range,
                values,
                values_inner_range,
            });
            continue;
        }
    }
    XYScan {
        title,
        x_axis,
        y_axis,
        series,
    }
}

pub(crate) fn build_xychart(
    source: &str,
    graph: &mermaid_rs_renderer::Graph,
    layout: &mermaid_rs_renderer::Layout,
) -> XYChartView {
    let scanned = xy_scan(source);
    let x_label = scanned
        .x_axis
        .as_ref()
        .and_then(|axis| axis.label.clone())
        .or_else(|| graph.xychart.x_axis_label.clone());
    let x_categories = scanned
        .x_axis
        .as_ref()
        .map(|axis| axis.categories.clone())
        .unwrap_or_default();
    let x_categories = if x_categories.is_empty() {
        graph.xychart.x_axis_categories.clone()
    } else {
        x_categories
    };
    let x_range_form = scanned.x_axis.as_ref().is_some_and(|axis| axis.range_form)
        || (x_categories.is_empty()
            && graph.xychart.x_axis_label.is_none()
            && source.to_ascii_lowercase().contains("x-axis")
            && source.contains("-->"));
    let series = if scanned.series.len() == graph.xychart.series.len() && !scanned.series.is_empty()
    {
        scanned
            .series
            .iter()
            .enumerate()
            .map(|(index, item)| XYSeriesItem {
                key: format!("series:{index}"),
                index,
                kind: item.kind.name().to_string(),
                label: item.label.clone(),
                values: item.values.clone(),
                line_index: item.line_index,
                span: Some(SourceSpan::new(
                    item.line_range.start,
                    item.line_range.end,
                    item.line_index,
                )),
            })
            .collect()
    } else {
        graph
            .xychart
            .series
            .iter()
            .enumerate()
            .map(|(index, series)| XYSeriesItem {
                key: format!("series:{index}"),
                index,
                kind: match series.kind {
                    mermaid_rs_renderer::ir::XYSeriesKind::Bar => "Bar".to_string(),
                    mermaid_rs_renderer::ir::XYSeriesKind::Line => "Line".to_string(),
                },
                label: series.label.clone(),
                values: series
                    .values
                    .iter()
                    .map(|value| scan::format_number(*value))
                    .collect(),
                line_index: 0,
                span: None,
            })
            .collect()
    };
    let y_label = scanned
        .y_axis
        .as_ref()
        .and_then(|axis| axis.label.clone())
        .or_else(|| graph.xychart.y_axis_label.clone());
    let y_min = scanned
        .y_axis
        .as_ref()
        .and_then(|axis| axis.min.clone())
        .or_else(|| graph.xychart.y_axis_min.map(scan::format_number));
    let y_max = scanned
        .y_axis
        .as_ref()
        .and_then(|axis| axis.max.clone())
        .or_else(|| graph.xychart.y_axis_max.map(scan::format_number));
    let _ = layout;
    XYChartView {
        title: scanned.title.or_else(|| graph.xychart.title.clone()),
        x_label,
        x_categories,
        x_range_form,
        y_label,
        y_min,
        y_max,
        series,
    }
}

fn validate_xy_label(label: &str, what: &str) -> Result<String, EditorError> {
    scan::require_one_line(label, what)?;
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(EditorError::invalid(format!("{what} must not be empty")));
    }
    if trimmed.contains('[')
        || trimmed.contains(']')
        || trimmed.contains("-->")
        || trimmed.contains('"')
        || trimmed.contains('\'')
    {
        return Err(EditorError::invalid(format!(
            "{what} cannot contain brackets, quotes or '-->'"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_xy_values(values: &[f32]) -> Result<Vec<String>, EditorError> {
    if values.is_empty() {
        return Err(EditorError::invalid("a series needs at least one value"));
    }
    values
        .iter()
        .map(|value| {
            if !value.is_finite() {
                Err(EditorError::invalid("series values must be finite numbers"))
            } else {
                Ok(scan::format_number(*value))
            }
        })
        .collect()
}

fn emit_series_line(
    kind: SeriesKind,
    label: Option<&str>,
    values: &[String],
) -> Result<String, EditorError> {
    let mut line = kind.keyword().to_string();
    if let Some(label) = label {
        let label = validate_xy_label(label, "a series label")?;
        let needs_quotes = label.contains('"') || label.contains('\'') || label.starts_with('"');
        let emitted = if needs_quotes {
            scan::double_quoted(&label, "a series label")?
        } else {
            label
        };
        line.push(' ');
        line.push_str(&emitted);
    }
    line.push_str(" [");
    line.push_str(&values.join(", "));
    line.push(']');
    Ok(line)
}

fn append_xy_line(source: &str, text: &str) -> SourceEdit {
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
            replacement: format!("xychart-beta\n{line}"),
        }
    } else {
        let newline = scan::line_ending(source);
        SourceEdit {
            range: source.len()..source.len(),
            replacement: format!("{newline}{line}"),
        }
    }
}

pub(crate) fn apply_xychart(
    before: &Diagram,
    edit: &XYChartEdit,
    source: &str,
) -> Result<ApplyResult, EditorError> {
    if before.kind != DiagramKind::XYChart {
        return Err(EditorError::unsupported(format!(
            "{} is not an XY chart edit",
            describe_xychart(edit)
        )));
    }
    let scanned = xy_scan(source);
    match edit {
        XYChartEdit::SetTitle { title } => super::apply_set_title(before, title, source),
        XYChartEdit::SetXAxisLabel { label } => {
            let label = validate_xy_label(label, "an x-axis label")?;
            if scanned.x_axis.as_ref().is_some_and(|axis| axis.range_form) {
                return Err(EditorError::unsupported(
                    "numeric x-axis ranges are edited in the source box",
                ));
            }
            let (source_edit, expected_categories) = if let Some(axis) = &scanned.x_axis {
                if axis.categories.is_empty() && axis.categories_range.is_none() && !axis.range_form
                {
                    let emitted = format!("{label} []");
                    (
                        SourceEdit {
                            range: axis.line_range.clone(),
                            replacement: format!(
                                "{}{}",
                                line_indent_text(source, axis.line_index),
                                format!("x-axis {emitted}")
                            ),
                        },
                        axis.categories.clone(),
                    )
                } else if let Some(range) = &axis.label_range {
                    (
                        SourceEdit {
                            range: range.clone(),
                            replacement: label.clone(),
                        },
                        axis.categories.clone(),
                    )
                } else if let Some(cat_range) = &axis.categories_range {
                    let insert_at = cat_range.start.saturating_sub(1);
                    (
                        SourceEdit {
                            range: insert_at..insert_at,
                            replacement: format!("{label} "),
                        },
                        axis.categories.clone(),
                    )
                } else {
                    let emitted = format!("{label} [{}]", axis.categories.join(", "));
                    (
                        SourceEdit {
                            range: axis.value_range.clone(),
                            replacement: emitted,
                        },
                        axis.categories.clone(),
                    )
                }
            } else {
                (
                    append_xy_line(source, &format!("x-axis \"{label}\" []")),
                    Vec::new(),
                )
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_xychart(edit),
                move |after, _| {
                    let DiagramDetails::XYChart(view) = after.details() else {
                        return Err(EditorError::internal("xychart view missing after edit"));
                    };
                    if view.x_label.as_deref() != Some(label.as_str()) {
                        return Err(EditorError::invalid("the x-axis label did not change"));
                    }
                    let _ = &expected_categories;
                    Ok(())
                },
            )
        }
        XYChartEdit::SetXAxisCategories { categories } => {
            if categories.is_empty() {
                return Err(EditorError::invalid(
                    "an x-axis needs at least one category",
                ));
            }
            let emitted = categories
                .iter()
                .map(|category| quote_category(category))
                .collect::<Result<Vec<_>, _>>()?;
            if scanned.x_axis.as_ref().is_some_and(|axis| axis.range_form) {
                return Err(EditorError::unsupported(
                    "numeric x-axis ranges are edited in the source box",
                ));
            }
            let joined = format!("[{}]", emitted.join(", "));
            let source_edit = if let Some(axis) = &scanned.x_axis {
                if let Some(range) = &axis.categories_range {
                    SourceEdit {
                        range: range.clone(),
                        replacement: emitted.join(", "),
                    }
                } else {
                    SourceEdit {
                        range: axis.value_range.clone(),
                        replacement: joined,
                    }
                }
            } else {
                append_xy_line(source, &format!("x-axis {joined}"))
            };
            let expected_categories: Vec<String> = categories
                .iter()
                .map(|category| category.trim().to_string())
                .collect();
            finish_edit(
                source,
                vec![source_edit],
                describe_xychart(edit),
                move |after, _| {
                    let DiagramDetails::XYChart(view) = after.details() else {
                        return Err(EditorError::internal("xychart view missing after edit"));
                    };
                    if view.x_categories != expected_categories {
                        return Err(EditorError::invalid("the x-axis categories did not change"));
                    }
                    Ok(())
                },
            )
        }
        XYChartEdit::SetYAxis { label, min, max } => {
            let existing = scanned.y_axis.as_ref();
            let new_label = match label {
                Some(label) if label.trim().is_empty() => None,
                Some(label) => Some(validate_xy_label(label, "a y-axis label")?),
                None => existing.and_then(|axis| axis.label.clone()),
            };
            let new_min = match min {
                Some(value) => {
                    if !value.is_finite() {
                        return Err(EditorError::invalid("y-axis minimum must be finite"));
                    }
                    Some(scan::format_number(*value))
                }
                None => existing.and_then(|axis| axis.min.clone()),
            };
            let new_max = match max {
                Some(value) => {
                    if !value.is_finite() {
                        return Err(EditorError::invalid("y-axis maximum must be finite"));
                    }
                    Some(scan::format_number(*value))
                }
                None => existing.and_then(|axis| axis.max.clone()),
            };
            let (min_text, max_text) = match (new_min.clone(), new_max.clone()) {
                (Some(min_text), Some(max_text)) => (min_text, max_text),
                _ => {
                    let Some(label_text) = new_label.clone() else {
                        return Err(EditorError::invalid(
                            "the y-axis needs a label or a numeric range",
                        ));
                    };
                    let emitted = format!("\"{label_text}\"");
                    let source_edit = if let Some(axis) = existing {
                        SourceEdit {
                            range: axis.value_range.clone(),
                            replacement: emitted,
                        }
                    } else {
                        append_xy_line(source, &format!("y-axis {emitted}"))
                    };
                    let expected_label = label_text.clone();
                    return finish_edit(
                        source,
                        vec![source_edit],
                        describe_xychart(edit),
                        move |after, _| {
                            let DiagramDetails::XYChart(view) = after.details() else {
                                return Err(EditorError::internal(
                                    "xychart view missing after edit",
                                ));
                            };
                            if view.y_label.as_deref() != Some(expected_label.as_str()) {
                                return Err(EditorError::invalid(
                                    "the y-axis label did not change",
                                ));
                            }
                            Ok(())
                        },
                    );
                }
            };
            let emitted = match &new_label {
                Some(label) => format!("\"{label}\" {min_text} --> {max_text}"),
                None => format!("{min_text} --> {max_text}"),
            };
            let source_edit = if let Some(axis) = existing {
                SourceEdit {
                    range: axis.value_range.clone(),
                    replacement: emitted,
                }
            } else {
                append_xy_line(source, &format!("y-axis {emitted}"))
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_xychart(edit),
                move |after, _| {
                    let DiagramDetails::XYChart(view) = after.details() else {
                        return Err(EditorError::internal("xychart view missing after edit"));
                    };
                    if view.y_min.as_deref() != Some(min_text.as_str())
                        || view.y_max.as_deref() != Some(max_text.as_str())
                        || view.y_label != new_label
                    {
                        return Err(EditorError::invalid("the y-axis did not change"));
                    }
                    Ok(())
                },
            )
        }
        XYChartEdit::AddSeries {
            kind,
            label,
            values,
        } => {
            let emitted_values = validate_xy_values(values)?;
            if let Some(label) = label {
                validate_xy_label(label, "a series label")?;
            }
            let line = emit_series_line(*kind, label.as_deref(), &emitted_values)?;
            let source_edit = append_xy_line(source, &line);
            let new_index = scanned.series.len();
            let expected_kind = kind.name().to_string();
            let expected_label = label.clone();
            let expected_values: Vec<f32> = values.clone();
            finish_edit(
                source,
                vec![source_edit],
                describe_xychart(edit),
                move |after, _| {
                    let DiagramDetails::XYChart(view) = after.details() else {
                        return Err(EditorError::internal("xychart view missing after edit"));
                    };
                    let series = view
                        .series
                        .get(new_index)
                        .ok_or_else(|| EditorError::invalid("the new series did not appear"))?;
                    if series.kind != expected_kind || series.label != expected_label {
                        return Err(EditorError::invalid("the series fields are wrong"));
                    }
                    let parsed: Vec<f32> = series
                        .values
                        .iter()
                        .filter_map(|value| value.parse::<f32>().ok())
                        .collect();
                    if parsed.len() != expected_values.len()
                        || parsed
                            .iter()
                            .zip(expected_values.iter())
                            .any(|(a, b)| (a - b).abs() > 1e-4)
                    {
                        return Err(EditorError::invalid("the series values are wrong"));
                    }
                    Ok(())
                },
            )
        }
        XYChartEdit::DeleteSeries { index } => {
            let series = scanned
                .series
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("series {index} was not found")))?;
            let before_count = scanned.series.len();
            let source_edit = SourceEdit {
                range: series.line_range.clone(),
                replacement: String::new(),
            };
            finish_edit(
                source,
                vec![source_edit],
                describe_xychart(edit),
                move |after, _| {
                    let DiagramDetails::XYChart(view) = after.details() else {
                        return Err(EditorError::internal("xychart view missing after edit"));
                    };
                    if view.series.len() != before_count - 1 {
                        return Err(EditorError::invalid(
                            "deleting the series changed the wrong count",
                        ));
                    }
                    Ok(())
                },
            )
        }
        XYChartEdit::EditSeries {
            index,
            kind,
            label,
            values,
        } => {
            let series = scanned
                .series
                .get(*index)
                .ok_or_else(|| EditorError::not_found(format!("series {index} was not found")))?;
            let mut edits: Vec<SourceEdit> = Vec::new();
            if let Some(kind) = kind {
                if *kind != series.kind {
                    edits.push(SourceEdit {
                        range: series.kind_range.clone(),
                        replacement: kind.keyword().to_string(),
                    });
                }
            }
            let new_label = match label {
                Some(label) => {
                    if let Some(label) = label {
                        Some(validate_xy_label(label, "a series label")?)
                    } else {
                        None
                    }
                }
                None => series.label.clone(),
            };
            if &new_label != &series.label {
                match (&series.label_range, &new_label) {
                    (Some(range), Some(label)) => edits.push(SourceEdit {
                        range: range.clone(),
                        replacement: label.clone(),
                    }),
                    (Some(range), None) => {
                        let mut start = range.start;
                        if start > 0 && source.as_bytes()[start - 1] == b' ' {
                            start -= 1;
                        }
                        edits.push(SourceEdit {
                            range: start..range.end,
                            replacement: String::new(),
                        });
                    }
                    (None, Some(label)) => {
                        let bracket = series
                            .values_inner_range
                            .as_ref()
                            .map(|range| range.start.saturating_sub(1));
                        let insert_at = bracket.unwrap_or(series.content_range.end);
                        edits.push(SourceEdit {
                            range: insert_at..insert_at,
                            replacement: format!("{label} "),
                        });
                    }
                    (None, None) => {}
                }
            }
            if let Some(new_values) = values {
                let emitted = validate_xy_values(new_values)?;
                if emitted != series.values {
                    if let Some(inner) = &series.values_inner_range {
                        edits.push(SourceEdit {
                            range: inner.clone(),
                            replacement: format!(" {}", emitted.join(", ")),
                        });
                    } else {
                        let line = emit_series_line(
                            kind.unwrap_or(series.kind),
                            new_label.as_deref(),
                            &emitted,
                        )?;
                        edits.push(SourceEdit {
                            range: series.line_range.clone(),
                            replacement: format!(
                                "{}{}",
                                line_indent_text(source, series.line_index),
                                line
                            ),
                        });
                    }
                }
            }
            if edits.is_empty() {
                return Err(EditorError::invalid("the series did not change"));
            }
            let expected_kind = kind.unwrap_or(series.kind).name().to_string();
            let expected_label = new_label.clone();
            finish_edit(source, edits, describe_xychart(edit), move |after, _| {
                let DiagramDetails::XYChart(view) = after.details() else {
                    return Err(EditorError::internal("xychart view missing after edit"));
                };
                let series = view
                    .series
                    .get(*index)
                    .ok_or_else(|| EditorError::invalid("the series disappeared"))?;
                if series.kind != expected_kind || series.label != expected_label {
                    return Err(EditorError::invalid(
                        "the series did not change as expected",
                    ));
                }
                Ok(())
            })
        }
    }
}

fn line_indent_text(source: &str, line_index: usize) -> String {
    line_at(source, line_index)
        .map(|line| line.indent().to_string())
        .unwrap_or_else(|| first_indent(source))
}

pub(crate) fn selection_form_xychart(diagram: &Diagram, key: &str) -> Option<FormSpec> {
    let DiagramDetails::XYChart(view) = diagram.details() else {
        return None;
    };
    if let Some(series) = view.series.iter().find(|series| series.key == key) {
        return Some(FormSpec {
            target: series.key.clone(),
            title: format!(
                "Series {}",
                series.label.clone().unwrap_or_else(|| series.kind.clone())
            ),
            fields: vec![
                FieldSpec {
                    key: "kind".to_string(),
                    label: "Kind".to_string(),
                    value: series.kind.clone(),
                    kind: FieldKind::Choice(
                        ["Bar", "Line"].iter().map(|s| s.to_string()).collect(),
                    ),
                    required: true,
                },
                FieldSpec {
                    key: "label".to_string(),
                    label: "Label".to_string(),
                    value: series.label.clone().unwrap_or_default(),
                    kind: FieldKind::Text,
                    required: false,
                },
                FieldSpec {
                    key: "values".to_string(),
                    label: "Values".to_string(),
                    value: series.values.join(", "),
                    kind: FieldKind::Text,
                    required: true,
                },
            ],
            submit_label: "Apply".to_string(),
        });
    }
    None
}

pub(crate) fn form_edit_xychart(
    diagram: &Diagram,
    key: &str,
    values: &[(String, String)],
) -> Result<Edit, EditorError> {
    let DiagramDetails::XYChart(view) = diagram.details() else {
        return Err(EditorError::internal("xychart view missing"));
    };
    let series = view
        .series
        .iter()
        .find(|series| series.key == key)
        .ok_or_else(|| {
            EditorError::not_found(format!("xychart selection '{key}' was not found"))
        })?;
    let kind_text = optional_form_value(values, "kind");
    let kind = match kind_text.as_deref() {
        Some("Bar" | "bar") => Some(SeriesKind::Bar),
        Some("Line" | "line") => Some(SeriesKind::Line),
        Some(other) => {
            return Err(EditorError::invalid(format!(
                "unknown series kind '{other}'"
            )));
        }
        None => None,
    };
    let label = optional_form_value(values, "label")
        .map(|value| if value.is_empty() { None } else { Some(value) });
    let values_parsed = optional_form_value(values, "values")
        .map(|raw| {
            raw.split(',')
                .map(|part| scan::parse_finite(part, "a series value"))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let kind = kind.filter(|kind| kind.name() != series.kind);
    let label = label.filter(|label| label != &series.label);
    let values_parsed = values_parsed.filter(|values| {
        values.len() != series.values.len()
            || values
                .iter()
                .zip(series.values.iter())
                .any(|(a, b)| (a - b.parse::<f32>().unwrap_or(f32::NAN)).abs() > 1e-4)
    });
    if kind.is_none() && label.is_none() && values_parsed.is_none() {
        return Err(EditorError::invalid("the series did not change"));
    }
    Ok(Edit::Kind(KindEdit::XYChart(XYChartEdit::EditSeries {
        index: series.index,
        kind,
        label,
        values: values_parsed,
    })))
}
