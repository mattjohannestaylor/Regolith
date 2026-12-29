//! Span-minimal `.base` edits.
//!
//! Every action locates the current YAML node in a freshly parsed document and produces one or
//! more byte-range [`Patch`]es. Untouched bytes are never reserialized: comments, blank lines,
//! quoting style, CRLF line endings, unknown keys and unrelated views survive an edit byte for
//! byte. Adding a missing section/key builds only the new lines; setting an existing scalar
//! replaces only that scalar's span; removing a key removes only its lines. The touched-range
//! rules are pinned by acceptance tests.

use std::fmt;
use std::ops::Range;

use crate::schema::{
    BaseDoc, Direction, GroupOrderValue, ImageFit, ListMarkers, RowHeight, parse_base_doc,
};
use crate::value::js_number_to_string;
use crate::yaml::{
    ScalarStyle, SourceMap, Span, YamlEntry, YamlKind, YamlNode, detect_line_ending, emit_like,
    emit_scalar, quote_double,
};

/// A single byte-range replacement in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// Source bytes to replace.
    pub range: Range<usize>,
    /// Replacement text (may be empty to delete).
    pub replacement: String,
}

impl Patch {
    /// Build a patch.
    pub fn new(range: Range<usize>, replacement: impl Into<String>) -> Patch {
        Patch {
            range,
            replacement: replacement.into(),
        }
    }
}

/// Why an edit could not be planned or applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditError {
    /// Human-readable reason (shown to the user; the document is left unchanged).
    pub message: String,
}

impl EditError {
    fn new(message: impl Into<String>) -> EditError {
        EditError {
            message: message.into(),
        }
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EditError {}

/// Result of applying an edit: the new source and the patches that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditResult {
    /// New source text.
    pub source: String,
    /// Patches applied (in ascending source order).
    pub patches: Vec<Patch>,
}

/// A scalar value to write into a YAML view/property option.
#[derive(Clone, Debug, PartialEq)]
pub enum EditScalar {
    /// Text (quoted when needed, or in the existing scalar's style).
    String(String),
    /// Number.
    Number(f64),
    /// Boolean.
    Bool(bool),
    /// Null / empty.
    Null,
}

impl From<&str> for EditScalar {
    fn from(s: &str) -> EditScalar {
        EditScalar::String(s.to_string())
    }
}

impl From<String> for EditScalar {
    fn from(s: String) -> EditScalar {
        EditScalar::String(s)
    }
}

/// A sort key to write into a view's `sort`.
#[derive(Clone, Debug, PartialEq)]
pub struct SortInput {
    /// Property id.
    pub property: String,
    /// Direction (written uppercase ASC/DESC).
    pub direction: Direction,
}

impl SortInput {
    /// Build a sort input.
    pub fn new(property: impl Into<String>, direction: Direction) -> SortInput {
        SortInput {
            property: property.into(),
            direction,
        }
    }
}

/// Where a filter lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterTarget {
    /// Top-level `filters` (All views).
    Global,
    /// A view's `filters` (This view).
    View(usize),
}

/// A semantic `.base` edit. Each variant changes only the bytes of the targeted node/list.
#[derive(Clone, Debug, PartialEq)]
pub enum EditAction {
    /// Set or clear a property's `displayName` (canonical `note.` keys written for bare ids).
    SetDisplayName {
        /// Property id as written in the view (`price`, `note.price`, `formula.x`).
        property: String,
        /// Display name, or `None` to remove/clear it.
        display_name: Option<String>,
    },
    /// Set or remove a formula definition.
    SetFormula {
        /// Formula name.
        name: String,
        /// Expression, or `None` to remove the formula.
        expr: Option<String>,
    },
    /// Set or remove a custom summary definition.
    SetSummary {
        /// Summary name.
        name: String,
        /// Expression, or `None` to remove the summary.
        expr: Option<String>,
    },
    /// Set a view's name.
    SetViewName {
        /// View index in the document.
        view: usize,
        /// New name.
        name: String,
    },
    /// Set a view's layout type (existing layout keys and unknowns are preserved).
    SetViewType {
        /// View index.
        view: usize,
        /// New type string.
        view_type: String,
    },
    /// Add a new view block (table by default) at `at` or at the end.
    AddView {
        /// View type (`table`, `cards`, `list`, `kanban`, ...).
        view_type: String,
        /// View name.
        name: String,
        /// Initial visible property order, if provided.
        order: Option<Vec<String>>,
        /// Insertion position among views (`None` appends).
        at: Option<usize>,
    },
    /// Remove a view block.
    RemoveView {
        /// View index.
        view: usize,
    },
    /// Move a view block to another index.
    MoveView {
        /// Current view index.
        from: usize,
        /// Destination index (clamped to the last view).
        to: usize,
    },
    /// Replace a view's `order` list.
    SetViewOrder {
        /// View index.
        view: usize,
        /// Property ids.
        order: Vec<String>,
    },
    /// Replace a view's `sort` list (an empty list removes the key).
    SetViewSort {
        /// View index.
        view: usize,
        /// Sort keys.
        sort: Vec<SortInput>,
    },
    /// Set or clear a view's `groupBy`.
    SetViewGroupBy {
        /// View index.
        view: usize,
        /// `(property, direction)` or `None` to remove.
        group_by: Option<(String, Direction)>,
    },
    /// Set or clear a view's `groupOrder` (an empty list is kept: it hides all groups).
    SetViewGroupOrder {
        /// View index.
        view: usize,
        /// Values, or `None` to remove.
        group_order: Option<Vec<GroupOrderValue>>,
    },
    /// Set or clear a view's `limit`.
    SetViewLimit {
        /// View index.
        view: usize,
        /// Limit or `None` to remove.
        limit: Option<usize>,
    },
    /// Set or remove one entry of a view's `summaries` map.
    SetViewSummary {
        /// View index.
        view: usize,
        /// Property id.
        property: String,
        /// Summary name, or `None` to remove the binding.
        summary: Option<String>,
    },
    /// Set or remove a scalar layout key (e.g. `rowHeight`, `cardSize`, `markers`).
    SetViewOption {
        /// View index.
        view: usize,
        /// Key name.
        key: String,
        /// Value, or `None` to remove the key.
        value: Option<EditScalar>,
    },
    /// Replace a filter (global or view) with a single expression string, or remove it.
    SetFilter {
        /// Which filter section to edit.
        target: FilterTarget,
        /// Expression string, or `None` to remove the filter.
        filter: Option<String>,
    },
    /// Add one filter expression row to a filter list (creating an `and` group if needed).
    AddFilterRow {
        /// Which filter section to edit.
        target: FilterTarget,
        /// Expression string.
        expr: String,
        /// Insertion index among the rows (`None` appends).
        at: Option<usize>,
    },
    /// Replace one filter row's expression.
    SetFilterRow {
        /// Which filter section to edit.
        target: FilterTarget,
        /// Row index.
        index: usize,
        /// New expression string.
        expr: String,
    },
    /// Remove one filter row.
    RemoveFilterRow {
        /// Which filter section to edit.
        target: FilterTarget,
        /// Row index.
        index: usize,
    },
    /// Move a filter row within its list or between All views and This view.
    MoveFilterRow {
        /// Source filter section.
        from: FilterTarget,
        /// Row index in the source.
        index: usize,
        /// Destination filter section.
        to: FilterTarget,
        /// Insertion index in the destination (`None` appends).
        to_index: Option<usize>,
    },
    /// Set or remove one column width in a view's `columnSize` map.
    SetColumnSize {
        /// View index.
        view: usize,
        /// Property id key.
        property: String,
        /// Width in pixels, or `None` to remove the entry.
        width: Option<f64>,
    },
}

fn line_end_after(source: &str, offset: usize) -> usize {
    let map = SourceMap::new(source);
    if source.is_empty() {
        return 0;
    }
    let probe = if offset == 0 {
        0
    } else {
        offset.saturating_sub(1).min(source.len().saturating_sub(1))
    };
    let line_start = map.line_start(probe);
    map.next_line(line_start)
}

fn full_entry_span(source: &str, key_start: usize, value_end: usize) -> Range<usize> {
    let map = SourceMap::new(source);
    let start = map.line_start(key_start);
    let end = line_end_after(source, value_end.max(key_start));
    start..end
}

fn entry_prefix(source: &str, key_span: Span) -> &str {
    let map = SourceMap::new(source);
    let line_start = map.line_start(key_span.start);
    &source[line_start..key_span.start]
}

fn key_indent_column(source: &str, key_span: Span) -> usize {
    let map = SourceMap::new(source);
    let line_start = map.line_start(key_span.start);
    key_span.start.saturating_sub(line_start)
}

fn mapping_indent(source: &str, entries: &[YamlEntry]) -> usize {
    entries
        .first()
        .map(|e| key_indent_column(source, e.key_span))
        .unwrap_or(0)
}

fn key_token(source: &str, key_span: Span) -> &str {
    &source[key_span.range()]
}

fn insert_lines_patch(source: &str, pos: usize, lines: &[String]) -> Patch {
    let ending = detect_line_ending(source);
    let mut text = String::new();
    if pos > 0 && !source[..pos.min(source.len())].ends_with('\n') {
        text.push_str(ending);
    }
    for line in lines {
        text.push_str(line);
        text.push_str(ending);
    }
    Patch::new(pos..pos, text)
}

fn push_line(lines: &mut Vec<String>, indent: usize, key: &str, value: &str) {
    lines.push(format!("{}{}: {}", " ".repeat(indent), key, value));
}

fn yaml_number(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{:.0}", n)
    } else if n.is_infinite() {
        ".inf".to_string()
    } else if n.is_nan() {
        ".nan".to_string()
    } else {
        js_number_to_string(n)
    }
}

fn edit_scalar_text(value: &EditScalar) -> String {
    match value {
        EditScalar::String(s) => emit_scalar(s, ScalarStyle::Plain),
        EditScalar::Number(n) => yaml_number(*n),
        EditScalar::Bool(b) => b.to_string(),
        EditScalar::Null => "null".to_string(),
    }
}

fn replace_full_entry(source: &str, key_span: Span, value_end: usize, value_text: &str) -> Patch {
    let span = full_entry_span(source, key_span.start, value_end);
    let prefix = entry_prefix(source, key_span);
    let key = key_token(source, key_span);
    let ending = detect_line_ending(source);
    let had_newline = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
    let mut text = format!("{prefix}{key}: {value_text}");
    if had_newline {
        text.push_str(ending);
    }
    Patch::new(span, text)
}

fn remove_full_entry(source: &str, key_start: usize, value_end: usize) -> Patch {
    Patch::new(full_entry_span(source, key_start, value_end), String::new())
}

fn section_null_insert_pos(source: &str, section: &YamlEntry) -> usize {
    line_end_after(source, section.key_span.end.max(section.value.raw_span.end))
}

fn replace_scalar_node(_source: &str, node: &YamlNode, text: &str) -> Option<Patch> {
    if matches!(
        node.kind,
        YamlKind::String(_)
            | YamlKind::Integer(_)
            | YamlKind::Float(_)
            | YamlKind::Bool(_)
            | YamlKind::Null
    ) && node.span.end > node.span.start
    {
        Some(Patch::new(node.span.range(), text.to_string()))
    } else {
        None
    }
}

fn set_map_scalar(
    source: &str,
    entries: &[YamlEntry],
    fallback_pos: usize,
    indent_fallback: usize,
    key: &str,
    value: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    if let Some(entry) = entries.iter().find(|e| e.key == key) {
        match value {
            None => Ok(vec![remove_full_entry(
                source,
                entry.key_span.start,
                entry.value.raw_span.end,
            )]),
            Some(v) => {
                if let Some(patch) = replace_scalar_node(source, &entry.value, v) {
                    // An empty Null span would glue to the colon; replace the whole entry line.
                    if matches!(&entry.value.kind, YamlKind::Null) {
                        Ok(vec![replace_full_entry(
                            source,
                            entry.key_span,
                            entry.value.raw_span.end,
                            v,
                        )])
                    } else {
                        Ok(vec![patch])
                    }
                } else {
                    Ok(vec![replace_full_entry(
                        source,
                        entry.key_span,
                        entry.value.raw_span.end,
                        v,
                    )])
                }
            }
        }
    } else {
        let Some(v) = value else {
            return Ok(Vec::new());
        };
        let indent = if entries.is_empty() {
            indent_fallback
        } else {
            mapping_indent(source, entries)
        };
        let pos = entries
            .last()
            .map(|e| line_end_after(source, e.value.raw_span.end))
            .unwrap_or(fallback_pos);
        let mut lines = Vec::new();
        push_line(&mut lines, indent, &emit_scalar(key, ScalarStyle::Plain), v);
        Ok(vec![insert_lines_patch(source, pos, &lines)])
    }
}

fn root_entries(doc: &BaseDoc) -> Result<&[YamlEntry], EditError> {
    match doc.raw_root.as_ref() {
        None => Ok(&[]),
        Some(root) => match &root.kind {
            YamlKind::Mapping(entries) => Ok(entries),
            YamlKind::Null => Ok(&[]),
            _ => Err(EditError::new("the top level of a base must be a mapping")),
        },
    }
}

fn root_append_pos(source: &str, doc: &BaseDoc, entries: &[YamlEntry]) -> usize {
    if let Some(last) = entries.last() {
        return line_end_after(source, last.value.raw_span.end);
    }
    // Empty or comment-only source: append at the end rather than before comments.
    let _ = doc;
    source.len()
}

fn root_indent(source: &str, entries: &[YamlEntry]) -> usize {
    if entries.is_empty() {
        0
    } else {
        mapping_indent(source, entries)
    }
}

fn set_named_expression(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    section: &str,
    name: &str,
    expr: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    let entry = root.iter().find(|e| e.key == section);
    let mut patches = Vec::new();
    match entry {
        None => {
            let Some(expr) = expr else {
                return Ok(Vec::new());
            };
            let pos = root_append_pos(source, doc, root);
            let indent = root_indent(source, root);
            let mut lines = vec![format!("{}{}:", " ".repeat(indent), section)];
            let key = emit_scalar(name, ScalarStyle::Plain);
            let value = quote_double(expr);
            push_line(&mut lines, indent + 2, &key, &value);
            patches.push(insert_lines_patch(source, pos, &lines));
            Ok(patches)
        }
        Some(sec) => match &sec.value.kind {
            YamlKind::Mapping(entries) => {
                if let Some(e) = entries.iter().find(|e| e.key == name) {
                    match expr {
                        None => patches.push(remove_full_entry(
                            source,
                            e.key_span.start,
                            e.value.raw_span.end,
                        )),
                        Some(expr) => {
                            if let YamlKind::String(_) = &e.value.kind {
                                let text = emit_like(source, &e.value, expr);
                                patches.push(Patch::new(e.value.span.range(), text));
                            } else if let Some(p) =
                                replace_scalar_node(source, &e.value, &quote_double(expr))
                            {
                                patches.push(p);
                            } else {
                                patches.push(replace_full_entry(
                                    source,
                                    e.key_span,
                                    e.value.raw_span.end,
                                    &quote_double(expr),
                                ));
                            }
                        }
                    }
                } else if let Some(expr) = expr {
                    let indent = mapping_indent(source, entries).max(root_indent(source, root) + 2);
                    let pos = entries
                        .last()
                        .map(|e| line_end_after(source, e.value.raw_span.end))
                        .unwrap_or_else(|| section_null_insert_pos(source, sec));
                    let mut lines = Vec::new();
                    push_line(
                        &mut lines,
                        indent,
                        &emit_scalar(name, ScalarStyle::Plain),
                        &quote_double(expr),
                    );
                    patches.push(insert_lines_patch(source, pos, &lines));
                }
                Ok(patches)
            }
            YamlKind::Null => {
                let Some(expr) = expr else {
                    return Ok(Vec::new());
                };
                let indent = root_indent(source, root) + 2;
                let pos = section_null_insert_pos(source, sec);
                let mut lines = Vec::new();
                push_line(
                    &mut lines,
                    indent,
                    &emit_scalar(name, ScalarStyle::Plain),
                    &quote_double(expr),
                );
                patches.push(insert_lines_patch(source, pos, &lines));
                Ok(patches)
            }
            _ => Err(EditError::new(format!(
                "`{section}` must be a mapping to edit it"
            ))),
        },
    }
}

fn set_display_name(
    source: &str,
    doc: &BaseDoc,
    property: &str,
    display_name: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    let root = root_entries(doc)?;
    let canonical = crate::schema::canonical_property_id(property);
    let bare = canonical
        .strip_prefix("note.")
        .or_else(|| canonical.strip_prefix("file."))
        .or_else(|| canonical.strip_prefix("formula."))
        .unwrap_or(canonical.as_str())
        .to_string();
    let display_emitted = display_name
        .filter(|s| !s.is_empty())
        .map(|s| emit_scalar(s, ScalarStyle::Double));
    let mut patches = Vec::new();
    match root.iter().find(|e| e.key == "properties") {
        None => {
            let Some(display) = display_emitted else {
                return Ok(Vec::new());
            };
            let pos = root_append_pos(source, doc, root);
            let indent = root_indent(source, root);
            let mut lines = vec![format!("{}{}:", " ".repeat(indent), "properties")];
            lines.push(format!(
                "{}{}:",
                " ".repeat(indent + 2),
                emit_scalar(&canonical, ScalarStyle::Plain)
            ));
            lines.push(format!(
                "{}displayName: {}",
                " ".repeat(indent + 4),
                display
            ));
            patches.push(insert_lines_patch(source, pos, &lines));
            Ok(patches)
        }
        Some(sec) => match &sec.value.kind {
            YamlKind::Null => {
                let Some(display) = display_emitted else {
                    return Ok(Vec::new());
                };
                let pos = section_null_insert_pos(source, sec);
                let indent = root_indent(source, root) + 2;
                let mut lines = Vec::new();
                lines.push(format!(
                    "{}{}:",
                    " ".repeat(indent),
                    emit_scalar(&canonical, ScalarStyle::Plain)
                ));
                lines.push(format!(
                    "{}displayName: {}",
                    " ".repeat(indent + 2),
                    display
                ));
                patches.push(insert_lines_patch(source, pos, &lines));
                Ok(patches)
            }
            YamlKind::Mapping(prop_entries) => {
                // Find a config entry matching the canonical or bare key.
                let found = prop_entries
                    .iter()
                    .find(|e| e.key == canonical || e.key == bare || e.key == property);
                match found {
                    Some(cfg) => match &cfg.value.kind {
                        YamlKind::Mapping(cfg_fields) => {
                            let has_extra = cfg_fields.iter().any(|f| f.key != "displayName");
                            match display_emitted {
                                Some(display) => {
                                    if let Some(dn) =
                                        cfg_fields.iter().find(|f| f.key == "displayName")
                                    {
                                        if matches!(&dn.value.kind, YamlKind::String(_)) {
                                            let original = display_name.unwrap_or("");
                                            let style =
                                                crate::yaml::scalar_style(source, dn.value.span);
                                            let emitted = emit_scalar(original, style);
                                            patches
                                                .push(Patch::new(dn.value.span.range(), emitted));
                                        } else if let Some(p) =
                                            replace_scalar_node(source, &dn.value, &display)
                                        {
                                            patches.push(p);
                                        } else {
                                            patches.push(replace_full_entry(
                                                source,
                                                dn.key_span,
                                                dn.value.raw_span.end,
                                                &display,
                                            ));
                                        }
                                    } else {
                                        let indent = mapping_indent(source, cfg_fields)
                                            .max(key_indent_column(source, cfg.key_span) + 2);
                                        let pos = cfg_fields
                                            .last()
                                            .map(|e| line_end_after(source, e.value.raw_span.end))
                                            .unwrap_or_else(|| {
                                                line_end_after(source, cfg.value.raw_span.end)
                                            });
                                        let mut lines = Vec::new();
                                        push_line(&mut lines, indent, "displayName", &display);
                                        patches.push(insert_lines_patch(source, pos, &lines));
                                    }
                                }
                                None => {
                                    if let Some(dn) =
                                        cfg_fields.iter().find(|f| f.key == "displayName")
                                    {
                                        if has_extra {
                                            patches.push(remove_full_entry(
                                                source,
                                                dn.key_span.start,
                                                dn.value.raw_span.end,
                                            ));
                                        } else {
                                            patches.push(remove_full_entry(
                                                source,
                                                cfg.key_span.start,
                                                cfg.value.raw_span.end,
                                            ));
                                        }
                                    }
                                }
                            }
                            Ok(patches)
                        }
                        YamlKind::Null if display_emitted.is_some() => {
                            // `properties:` entry with no mapping body yet.
                            let display = display_emitted.unwrap();
                            let indent = key_indent_column(source, cfg.key_span) + 2;
                            let pos = line_end_after(source, cfg.value.raw_span.end);
                            let mut lines = Vec::new();
                            push_line(&mut lines, indent, "displayName", &display);
                            patches.push(insert_lines_patch(source, pos, &lines));
                            Ok(patches)
                        }
                        _ if display_emitted.is_some() => {
                            let display = display_emitted.unwrap();
                            let prefix = entry_prefix(source, cfg.key_span);
                            let key = key_token(source, cfg.key_span);
                            let span =
                                full_entry_span(source, cfg.key_span.start, cfg.value.raw_span.end);
                            let ending = detect_line_ending(source);
                            let had_newline =
                                span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                            let mut text = format!("{prefix}{key}:{ending}");
                            text.push_str(&format!(
                                "{}displayName: {display}",
                                " ".repeat(key_indent_column(source, cfg.key_span) + 2),
                            ));
                            if had_newline {
                                text.push_str(ending);
                            }
                            patches.push(Patch::new(span, text));
                            Ok(patches)
                        }
                        _ => Ok(Vec::new()),
                    },
                    None => {
                        let Some(display) = display_emitted else {
                            return Ok(Vec::new());
                        };
                        let indent =
                            mapping_indent(source, prop_entries).max(root_indent(source, root) + 2);
                        let pos = prop_entries
                            .last()
                            .map(|e| line_end_after(source, e.value.raw_span.end))
                            .unwrap_or_else(|| line_end_after(source, sec.value.raw_span.end));
                        let mut lines = Vec::new();
                        lines.push(format!(
                            "{}{}:",
                            " ".repeat(indent),
                            emit_scalar(&canonical, ScalarStyle::Plain)
                        ));
                        lines.push(format!(
                            "{}displayName: {}",
                            " ".repeat(indent + 2),
                            display
                        ));
                        patches.push(insert_lines_patch(source, pos, &lines));
                        Ok(patches)
                    }
                }
            }
            _ => Err(EditError::new("`properties` must be a mapping to edit it")),
        },
    }
}

fn locate_view<'a>(
    doc: &'a BaseDoc,
    root: &'a [YamlEntry],
    index: usize,
) -> Result<(&'a YamlNode, &'a [YamlEntry]), EditError> {
    let Some(view) = doc.views.get(index) else {
        return Err(EditError::new(format!("view {index} does not exist")));
    };
    if doc.synthesized_views {
        return Err(EditError::new(
            "this view is not written in the file yet; add the view first",
        ));
    }
    let views_entry = root
        .iter()
        .find(|e| e.key == "views")
        .ok_or_else(|| EditError::new("`views` is missing"))?;
    let items = views_entry
        .value
        .as_seq()
        .ok_or_else(|| EditError::new("`views` must be a list to edit views"))?;
    let node = items
        .iter()
        .find(|n| n.span == view.raw.span)
        .ok_or_else(|| EditError::new("the selected view could not be located in the source"))?;
    match &node.kind {
        YamlKind::Mapping(entries) => Ok((node, entries)),
        _ => Err(EditError::new("the selected view is not a mapping")),
    }
}

fn view_set_scalar(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    key: &str,
    value: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let fallback = line_end_after(source, view_node.raw_span.end);
    let indent = mapping_indent(source, entries).max(
        entries
            .first()
            .map(|e| key_indent_column(source, e.key_span))
            .unwrap_or(0),
    );
    set_map_scalar(source, entries, fallback, indent, key, value)
}

#[allow(clippy::too_many_arguments)]
fn set_sequence_key(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: Option<usize>,
    view_node: Option<&YamlNode>,
    entries: &[YamlEntry],
    key: &str,
    items: &[String],
    empty_removes: bool,
    keep_empty_flow: bool,
) -> Result<Vec<Patch>, EditError> {
    let existing = entries.iter().find(|e| e.key == key);
    if items.is_empty() && empty_removes {
        if let Some(e) = existing {
            return Ok(vec![remove_full_entry(
                source,
                e.key_span.start,
                e.value.raw_span.end,
            )]);
        }
        return Ok(Vec::new());
    }
    let _ = view_index;
    let _ = doc;
    let _ = root;
    let _ = view_node;
    match existing {
        Some(e) => {
            // Preserve flow style when the existing value is a flow list.
            if matches!(&e.value.kind, YamlKind::Sequence(_))
                && source.as_bytes().get(e.value.span.start) == Some(&b'[')
            {
                let inner = items.join(", ");
                let text = format!("[{inner}]");
                return Ok(vec![Patch::new(e.value.span.range(), text)]);
            }
            let prefix = entry_prefix(source, e.key_span);
            let key_tok = key_token(source, e.key_span);
            let indent = key_indent_column(source, e.key_span);
            let ending = detect_line_ending(source);
            let span = full_entry_span(source, e.key_span.start, e.value.raw_span.end);
            let had_newline = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
            let mut text = String::new();
            if items.is_empty() {
                // Empty sequence kept as flow `[]`.
                text.push_str(&format!("{prefix}{key_tok}: []"));
            } else {
                let in_flow = matches!(&e.value.kind, YamlKind::Sequence(_))
                    && source.as_bytes().get(e.value.span.start) == Some(&b'[');
                if in_flow && keep_empty_flow {
                    let inner = items.join(", ");
                    text.push_str(&format!("{prefix}{key_tok}: [{inner}]"));
                } else {
                    text.push_str(&format!("{prefix}{key_tok}:"));
                    for item in items {
                        text.push_str(ending);
                        text.push_str(&" ".repeat(indent + 2));
                        text.push_str("- ");
                        text.push_str(item);
                    }
                }
            }
            if had_newline {
                text.push_str(ending);
            }
            Ok(vec![Patch::new(span, text)])
        }
        None => {
            if items.is_empty() && !keep_empty_flow {
                return Ok(Vec::new());
            }
            let indent = mapping_indent(source, entries);
            let pos = entries
                .last()
                .map(|e| line_end_after(source, e.value.raw_span.end))
                .unwrap_or_else(|| {
                    view_node
                        .map(|n| line_end_after(source, n.raw_span.end))
                        .unwrap_or(source.len())
                });
            let ending = detect_line_ending(source);
            let mut lines = Vec::new();
            if items.is_empty() {
                lines.push(format!(
                    "{}{}: []",
                    " ".repeat(indent),
                    emit_scalar(key, ScalarStyle::Plain)
                ));
            } else {
                lines.push(format!(
                    "{}{}:",
                    " ".repeat(indent),
                    emit_scalar(key, ScalarStyle::Plain)
                ));
                for item in items {
                    lines.push(format!("{}- {}", " ".repeat(indent + 2), item));
                }
            }
            let mut patch = insert_lines_patch(source, pos, &lines);
            if !ending.is_empty() {
                // insert_lines_patch already uses the detected ending.
            }
            let _ = &mut patch;
            Ok(vec![patch])
        }
    }
}

fn yaml_list_item(text: &str) -> String {
    emit_scalar(text, ScalarStyle::Plain)
}

fn set_view_order(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    order: &[String],
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let items: Vec<String> = order.iter().map(|s| yaml_list_item(s)).collect();
    set_sequence_key(
        source,
        doc,
        root,
        Some(view_index),
        Some(view_node),
        entries,
        "order",
        &items,
        false,
        true,
    )
}

/// Replace one mapping entry's scalar value, preserving an existing scalar's quoting style; a
/// null or collection value is replaced as a whole line.
fn entry_value_patch(source: &str, entry: &YamlEntry, value: &str) -> Patch {
    let text = if matches!(&entry.value.kind, YamlKind::String(_)) {
        emit_like(source, &entry.value, value)
    } else {
        emit_scalar(value, ScalarStyle::Plain)
    };
    if matches!(
        &entry.value.kind,
        YamlKind::String(_) | YamlKind::Integer(_) | YamlKind::Float(_) | YamlKind::Bool(_)
    ) && entry.value.span.end > entry.value.span.start
    {
        Patch::new(entry.value.span.range(), text)
    } else {
        replace_full_entry(source, entry.key_span, entry.value.raw_span.end, &text)
    }
}

/// Patch only the named scalar fields of a non-empty block mapping, leaving unknown keys,
/// comments and other entries untouched; add missing fields as new lines after the last field.
fn mapping_field_patches(
    source: &str,
    entries: &[YamlEntry],
    fields: &[(&str, &str)],
) -> Vec<Patch> {
    let mut patches = Vec::new();
    let mut missing: Vec<(&str, &str)> = Vec::new();
    for &(key, value) in fields {
        if let Some(entry) = entries.iter().find(|e| e.key == key) {
            patches.push(entry_value_patch(source, entry, value));
        } else {
            missing.push((key, value));
        }
    }
    if !missing.is_empty() && !entries.is_empty() {
        let indent = mapping_indent(source, entries);
        let pos = entries
            .last()
            .map(|e| line_end_after(source, e.value.raw_span.end))
            .unwrap_or(0);
        let mut lines = Vec::new();
        for (key, value) in missing {
            push_line(
                &mut lines,
                indent,
                &emit_scalar(key, ScalarStyle::Plain),
                &emit_scalar(value, ScalarStyle::Plain),
            );
        }
        patches.push(insert_lines_patch(source, pos, &lines));
    }
    patches
}

fn sort_item_lines(indent: usize, item: &SortInput) -> Vec<String> {
    vec![
        format!(
            "{}- property: {}",
            " ".repeat(indent),
            emit_scalar(&item.property, ScalarStyle::Plain)
        ),
        format!(
            "{}  direction: {}",
            " ".repeat(indent),
            item.direction.as_str()
        ),
    ]
}

fn line_indent_width(source: &str, offset: usize) -> usize {
    let line_start = SourceMap::new(source).line_start(offset);
    source[line_start..]
        .chars()
        .take_while(|c| *c == ' ')
        .count()
}

fn set_view_sort(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    sort: &[SortInput],
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let existing = entries.iter().find(|e| e.key == "sort");
    if sort.is_empty() {
        if let Some(e) = existing {
            return Ok(vec![remove_full_entry(
                source,
                e.key_span.start,
                e.value.raw_span.end,
            )]);
        }
        return Ok(Vec::new());
    }
    let ending = detect_line_ending(source);
    match existing {
        Some(e) => match &e.value.kind {
            YamlKind::Sequence(items) => {
                let flow = source.as_bytes().get(e.value.span.start) == Some(&b'[');
                if flow {
                    let mut parts = Vec::new();
                    for (i, s) in sort.iter().enumerate() {
                        let prop = emit_scalar(&s.property, ScalarStyle::Plain);
                        let dir = s.direction.as_str();
                        if let Some(node) = items.get(i)
                            && let YamlKind::Mapping(fields) = &node.kind
                            && !fields.is_empty()
                        {
                            let mut out_fields = Vec::new();
                            let mut saw_prop = false;
                            let mut saw_dir = false;
                            for f in fields {
                                let key_text = source[f.key_span.range()].trim().to_string();
                                let value_text = match f.key.as_str() {
                                    "property" => {
                                        saw_prop = true;
                                        if matches!(&f.value.kind, YamlKind::String(_)) {
                                            emit_like(source, &f.value, &s.property)
                                        } else {
                                            prop.clone()
                                        }
                                    }
                                    "direction" => {
                                        saw_dir = true;
                                        dir.to_string()
                                    }
                                    _ => source[f.value.span.range()].trim().to_string(),
                                };
                                out_fields.push(format!("{key_text}: {value_text}"));
                            }
                            if !saw_prop {
                                out_fields.push(format!("property: {prop}"));
                            }
                            if !saw_dir {
                                out_fields.push(format!("direction: {dir}"));
                            }
                            parts.push(format!("{{{}}}", out_fields.join(", ")));
                        } else {
                            parts.push(format!("{{property: {prop}, direction: {dir}}}"));
                        }
                    }
                    return Ok(vec![Patch::new(
                        e.value.span.range(),
                        format!("[{}]", parts.join(", ")),
                    )]);
                }
                let mut patches = Vec::new();
                let mut appended = Vec::new();
                for (i, item) in sort.iter().enumerate() {
                    if let Some(node) = items.get(i) {
                        let mut handled = false;
                        if let YamlKind::Mapping(fields) = &node.kind
                            && !fields.is_empty()
                        {
                            let mut field_patches = mapping_field_patches(
                                source,
                                fields,
                                &[
                                    ("property", item.property.as_str()),
                                    ("direction", item.direction.as_str()),
                                ],
                            );
                            if !field_patches.is_empty() {
                                patches.append(&mut field_patches);
                                handled = true;
                            }
                        }
                        if handled {
                            continue;
                        }
                        let indent = line_indent_width(source, node.span.start);
                        let span = full_entry_span(source, node.span.start, node.span.end);
                        let had_newline =
                            span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                        let mut text = sort_item_lines(indent, item).join(ending);
                        if had_newline {
                            text.push_str(ending);
                        }
                        patches.push(Patch::new(span, text));
                    } else {
                        appended.push(item);
                    }
                }
                for node in items.iter().skip(sort.len()) {
                    patches.push(remove_full_entry(source, node.span.start, node.span.end));
                }
                if !appended.is_empty() {
                    let indent = items
                        .last()
                        .map(|n| line_indent_width(source, n.span.start))
                        .unwrap_or_else(|| mapping_indent(source, entries));
                    let pos = items
                        .last()
                        .map(|n| line_end_after(source, n.span.end))
                        .unwrap_or_else(|| line_end_after(source, e.value.raw_span.end));
                    let mut lines = Vec::new();
                    for item in appended {
                        lines.extend(sort_item_lines(indent, item));
                    }
                    patches.push(insert_lines_patch(source, pos, &lines));
                }
                Ok(patches)
            }
            YamlKind::Null => {
                let prefix = entry_prefix(source, e.key_span);
                let key = key_token(source, e.key_span);
                let indent = key_indent_column(source, e.key_span);
                let span = full_entry_span(source, e.key_span.start, e.value.raw_span.end);
                let had_newline = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                let mut text = format!("{prefix}{key}:");
                for item in sort {
                    for line in sort_item_lines(indent + 2, item) {
                        text.push_str(ending);
                        text.push_str(&line);
                    }
                }
                if had_newline {
                    text.push_str(ending);
                }
                Ok(vec![Patch::new(span, text)])
            }
            _ => Err(EditError::new("`sort` must be a list")),
        },
        None => {
            let indent = mapping_indent(source, entries);
            let pos = entries
                .last()
                .map(|e| line_end_after(source, e.value.raw_span.end))
                .unwrap_or_else(|| line_end_after(source, view_node.raw_span.end));
            let mut lines = Vec::new();
            lines.push(format!("{}sort:", " ".repeat(indent)));
            for item in sort {
                lines.extend(sort_item_lines(indent + 2, item));
            }
            Ok(vec![insert_lines_patch(source, pos, &lines)])
        }
    }
}

fn set_view_group_by(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    group_by: Option<(&str, Direction)>,
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let existing = entries.iter().find(|e| e.key == "groupBy");
    let Some((property, direction)) = group_by else {
        if let Some(e) = existing {
            return Ok(vec![remove_full_entry(
                source,
                e.key_span.start,
                e.value.raw_span.end,
            )]);
        }
        return Ok(Vec::new());
    };
    let ending = detect_line_ending(source);
    match existing {
        Some(e) => match &e.value.kind {
            YamlKind::Mapping(fields) => {
                let flow = source.as_bytes().get(e.value.span.start) == Some(&b'{');
                if flow {
                    let mut parts = Vec::new();
                    let mut saw_prop = false;
                    let mut saw_dir = false;
                    for f in fields {
                        let key_text = source[f.key_span.range()].trim().to_string();
                        let value_text = match f.key.as_str() {
                            "property" => {
                                saw_prop = true;
                                if matches!(&f.value.kind, YamlKind::String(_)) {
                                    emit_like(source, &f.value, property)
                                } else {
                                    emit_scalar(property, ScalarStyle::Plain)
                                }
                            }
                            "direction" => {
                                saw_dir = true;
                                direction.as_str().to_string()
                            }
                            _ => source[f.value.span.range()].trim().to_string(),
                        };
                        parts.push(format!("{key_text}: {value_text}"));
                    }
                    if !saw_prop {
                        parts.push(format!(
                            "property: {}",
                            emit_scalar(property, ScalarStyle::Plain)
                        ));
                    }
                    if !saw_dir {
                        parts.push(format!("direction: {}", direction.as_str()));
                    }
                    return Ok(vec![Patch::new(
                        e.value.span.range(),
                        format!("{{{}}}", parts.join(", ")),
                    )]);
                }
                if fields.is_empty() {
                    return Err(EditError::new("`groupBy` must be a non-empty mapping"));
                }
                Ok(mapping_field_patches(
                    source,
                    fields,
                    &[("property", property), ("direction", direction.as_str())],
                ))
            }
            YamlKind::Null => {
                let prefix = entry_prefix(source, e.key_span);
                let key = key_token(source, e.key_span);
                let indent = key_indent_column(source, e.key_span) + 2;
                let span = full_entry_span(source, e.key_span.start, e.value.raw_span.end);
                let had_newline = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                let mut text = format!("{prefix}{key}:");
                text.push_str(ending);
                text.push_str(&format!(
                    "{}property: {}",
                    " ".repeat(indent),
                    emit_scalar(property, ScalarStyle::Plain)
                ));
                text.push_str(ending);
                text.push_str(&format!(
                    "{}direction: {}",
                    " ".repeat(indent),
                    direction.as_str()
                ));
                if had_newline {
                    text.push_str(ending);
                }
                Ok(vec![Patch::new(span, text)])
            }
            _ => Err(EditError::new("`groupBy` must be a mapping")),
        },
        None => {
            let indent = mapping_indent(source, entries);
            let pos = entries
                .last()
                .map(|e| line_end_after(source, e.value.raw_span.end))
                .unwrap_or_else(|| line_end_after(source, view_node.raw_span.end));
            let lines = vec![
                format!("{}groupBy:", " ".repeat(indent)),
                format!(
                    "{}property: {}",
                    " ".repeat(indent + 2),
                    emit_scalar(property, ScalarStyle::Plain)
                ),
                format!(
                    "{}direction: {}",
                    " ".repeat(indent + 2),
                    direction.as_str()
                ),
            ];
            Ok(vec![insert_lines_patch(source, pos, &lines)])
        }
    }
}

fn group_order_scalar_text(v: &GroupOrderValue) -> String {
    match v {
        GroupOrderValue::Null => "null".to_string(),
        GroupOrderValue::Bool(b) => b.to_string(),
        GroupOrderValue::Number(n) => yaml_number(*n),
        GroupOrderValue::String(s) => emit_scalar(s, ScalarStyle::Plain),
    }
}

fn set_view_group_order(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    group_order: Option<&[GroupOrderValue]>,
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let Some(values) = group_order else {
        if let Some(e) = entries.iter().find(|e| e.key == "groupOrder") {
            return Ok(vec![remove_full_entry(
                source,
                e.key_span.start,
                e.value.raw_span.end,
            )]);
        }
        return Ok(Vec::new());
    };
    let items: Vec<String> = values.iter().map(group_order_scalar_text).collect();
    set_sequence_key(
        source,
        doc,
        root,
        Some(view_index),
        Some(view_node),
        entries,
        "groupOrder",
        &items,
        false,
        true,
    )
}

fn set_view_summary(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    property: &str,
    summary: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let existing = entries.iter().find(|e| e.key == "summaries");
    let emitted = summary.map(|s| emit_scalar(s, ScalarStyle::Plain));
    match existing {
        Some(e) => match &e.value.kind {
            YamlKind::Mapping(sentries) => {
                let fallback = line_end_after(source, e.value.raw_span.end);
                let indent =
                    mapping_indent(source, sentries).max(key_indent_column(source, e.key_span) + 2);
                set_map_scalar(
                    source,
                    sentries,
                    fallback,
                    indent,
                    property,
                    emitted.as_deref(),
                )
            }
            YamlKind::Null => {
                let Some(value) = emitted else {
                    return Ok(Vec::new());
                };
                let indent = key_indent_column(source, e.key_span) + 2;
                let pos = line_end_after(source, e.value.raw_span.end);
                let mut lines = Vec::new();
                push_line(
                    &mut lines,
                    indent,
                    &emit_scalar(property, ScalarStyle::Plain),
                    &value,
                );
                Ok(vec![insert_lines_patch(source, pos, &lines)])
            }
            _ if emitted.is_some() => Err(EditError::new("`summaries` must be a mapping")),
            _ => Ok(Vec::new()),
        },
        None => {
            let Some(value) = emitted else {
                return Ok(Vec::new());
            };
            let indent = mapping_indent(source, entries);
            let pos = entries
                .last()
                .map(|e| line_end_after(source, e.value.raw_span.end))
                .unwrap_or_else(|| line_end_after(source, view_node.raw_span.end));
            let lines = vec![
                format!("{}summaries:", " ".repeat(indent)),
                format!(
                    "{}{}: {}",
                    " ".repeat(indent + 2),
                    emit_scalar(property, ScalarStyle::Plain),
                    value
                ),
            ];
            Ok(vec![insert_lines_patch(source, pos, &lines)])
        }
    }
}

fn set_filter(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    target: FilterTarget,
    filter: Option<&str>,
) -> Result<Vec<Patch>, EditError> {
    match target {
        FilterTarget::Global => {
            let emitted = filter.map(|f| emit_scalar(f, ScalarStyle::Double));
            let fallback = root_append_pos(source, doc, root);
            let indent = root_indent(source, root);
            set_map_scalar(
                source,
                root,
                fallback,
                indent,
                "filters",
                emitted.as_deref(),
            )
        }
        FilterTarget::View(index) => {
            let (view_node, entries) = locate_view(doc, root, index)?;
            let emitted = filter.map(|f| emit_scalar(f, ScalarStyle::Double));
            let fallback = line_end_after(source, view_node.raw_span.end);
            let indent = mapping_indent(source, entries);
            set_map_scalar(
                source,
                entries,
                fallback,
                indent,
                "filters",
                emitted.as_deref(),
            )
        }
    }
}

fn add_view(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_type: &str,
    name: &str,
    order: Option<&[String]>,
    at: Option<usize>,
) -> Result<Vec<Patch>, EditError> {
    let ending = detect_line_ending(source);
    let views_entry = root.iter().find(|e| e.key == "views");
    let (item_indent, insert_pos, view_entries_indent) = match views_entry {
        Some(sec) => match &sec.value.kind {
            YamlKind::Sequence(items) => {
                if source.as_bytes().get(sec.value.span.start) == Some(&b'[') {
                    if !items.is_empty() {
                        return Err(EditError::new(
                            "flow-style `views` lists cannot be edited in place; convert to block style first",
                        ));
                    }
                    // An empty flow list `views: []` has no items to preserve; convert it to a
                    // block list containing the new view.
                    let key_indent = key_indent_column(source, sec.key_span);
                    let item_indent = key_indent + 2;
                    let key_pad = item_indent + 2;
                    let span = full_entry_span(source, sec.key_span.start, sec.value.raw_span.end);
                    let prefix = entry_prefix(source, sec.key_span);
                    let key = key_token(source, sec.key_span);
                    let had_newline =
                        span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                    let mut text = format!("{prefix}{key}:");
                    text.push_str(ending);
                    let pad = " ".repeat(item_indent);
                    let entry_pad = " ".repeat(key_pad);
                    text.push_str(&format!(
                        "{pad}- type: {}{ending}",
                        emit_scalar(view_type, ScalarStyle::Plain)
                    ));
                    text.push_str(&format!(
                        "{entry_pad}name: {}{ending}",
                        emit_scalar(name, ScalarStyle::Double)
                    ));
                    if let Some(order) = order {
                        text.push_str(&format!("{entry_pad}order:{ending}"));
                        for id in order {
                            text.push_str(&format!(
                                "{entry_pad}  - {}{ending}",
                                emit_scalar(id, ScalarStyle::Plain)
                            ));
                        }
                    }
                    let mut text = text.trim_end_matches(['\r', '\n']).to_string();
                    // Keep one trailing line ending when the original entry had one.
                    if had_newline {
                        text.push_str(ending);
                    }
                    return Ok(vec![Patch::new(span, text)]);
                }
                let first_line = items
                    .first()
                    .map(|n| SourceMap::new(source).line_start(n.span.start))
                    .unwrap_or_else(|| line_end_after(source, sec.value.raw_span.end));
                let item_indent = source[first_line..]
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count();
                let pos = match at {
                    Some(idx) if idx < items.len() => {
                        SourceMap::new(source).line_start(items[idx].span.start)
                    }
                    _ => items
                        .last()
                        .map(|n| line_end_after(source, n.span.end))
                        .unwrap_or_else(|| line_end_after(source, sec.value.raw_span.end)),
                };
                (item_indent.max(2), pos, item_indent.max(2) + 2)
            }
            YamlKind::Null => {
                let root_ind = root_indent(source, root);
                (
                    root_ind + 2,
                    line_end_after(source, sec.value.raw_span.end),
                    root_ind + 4,
                )
            }
            _ => return Err(EditError::new("`views` must be a list to add a view")),
        },
        None => {
            let ind = root_indent(source, root);
            (ind + 2, root_append_pos(source, doc, root), ind + 4)
        }
    };
    let mut lines = Vec::new();
    if views_entry.is_none() {
        lines.push(format!("{}views:", " ".repeat(root_indent(source, root))));
    }
    let pad = " ".repeat(item_indent);
    let key_pad = " ".repeat(view_entries_indent);
    lines.push(format!(
        "{pad}- type: {}",
        emit_scalar(view_type, ScalarStyle::Plain)
    ));
    lines.push(format!(
        "{key_pad}name: {}",
        emit_scalar(name, ScalarStyle::Double)
    ));
    if let Some(order) = order {
        lines.push(format!("{key_pad}order:"));
        for id in order {
            lines.push(format!(
                "{}  - {}",
                key_pad,
                emit_scalar(id, ScalarStyle::Plain)
            ));
        }
    }
    let _ = ending;
    Ok(vec![insert_lines_patch(source, insert_pos, &lines)])
}

fn remove_or_move_view(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    action: &EditAction,
) -> Result<Vec<Patch>, EditError> {
    let views_entry = root
        .iter()
        .find(|e| e.key == "views")
        .ok_or_else(|| EditError::new("there is no `views` list to edit"))?;
    if source.as_bytes().get(views_entry.value.span.start) == Some(&b'[') {
        return Err(EditError::new(
            "flow-style `views` lists cannot be edited in place; convert to block style first",
        ));
    }
    let items = views_entry
        .value
        .as_seq()
        .ok_or_else(|| EditError::new("`views` must be a block list"))?;
    if items.is_empty() {
        return Err(EditError::new("the `views` list is empty"));
    }
    match action {
        EditAction::RemoveView { view } => {
            let _view = doc
                .views
                .get(*view)
                .ok_or_else(|| EditError::new(format!("view {view} does not exist")))?;
            let node = items
                .get(*view)
                .ok_or_else(|| EditError::new(format!("view {view} does not exist")))?;
            let span = full_entry_span(source, node.span.start, node.span.end);
            Ok(vec![Patch::new(span, String::new())])
        }
        EditAction::MoveView { from, to } => {
            if *from >= items.len() {
                return Err(EditError::new(format!("view {from} does not exist")));
            }
            let to = (*to).min(items.len().saturating_sub(1));
            if to == *from {
                return Ok(Vec::new());
            }
            let blocks: Vec<(Range<usize>, String)> = items
                .iter()
                .map(|n| {
                    let span = full_entry_span(source, n.span.start, n.span.end);
                    let text = source[span.clone()].to_string();
                    (span, text)
                })
                .collect();
            let first_start = blocks.first().map(|(r, _)| r.start).unwrap_or(0);
            let last_end = blocks.last().map(|(r, _)| r.end).unwrap_or(first_start);
            let mut order: Vec<usize> = (0..blocks.len()).collect();
            let moved = order.remove(*from);
            order.insert(to.min(order.len()), moved);
            let mut text = String::new();
            for (slot, idx) in order.iter().enumerate() {
                let (_, block) = &blocks[*idx];
                text.push_str(block);
                let next_has_newline = blocks
                    .get(*idx)
                    .is_some_and(|(r, _)| r.end > r.start && source.as_bytes()[r.end - 1] == b'\n');
                if slot + 1 == order.len() {
                    // keep as is
                } else if !next_has_newline {
                    text.push_str(detect_line_ending(source));
                }
            }
            // Ensure last block keeps its own newline if it had one.
            if let Some(last_idx) = order.last() {
                let (r, b) = &blocks[*last_idx];
                let had_nl = r.end > r.start && source.as_bytes()[r.end - 1] == b'\n';
                if had_nl && !text.ends_with('\n') {
                    text.push_str(detect_line_ending(source));
                } else if had_nl {
                    // text already contains b's newline
                    let _ = b;
                }
            }
            Ok(vec![Patch::new(first_start..last_end, text)])
        }
        _ => Err(EditError::new("not a view removal/move action")),
    }
}

struct FilterCtx<'a> {
    existing: Option<&'a YamlEntry>,
    key_indent: usize,
    fallback_pos: usize,
}

fn filter_ctx<'a>(
    source: &str,
    doc: &'a BaseDoc,
    root: &'a [YamlEntry],
    target: FilterTarget,
) -> Result<FilterCtx<'a>, EditError> {
    match target {
        FilterTarget::Global => Ok(FilterCtx {
            existing: root.iter().find(|e| e.key == "filters"),
            key_indent: root_indent(source, root),
            fallback_pos: root_append_pos(source, doc, root),
        }),
        FilterTarget::View(index) => {
            let (view_node, entries) = locate_view(doc, root, index)?;
            let key_indent = if entries.is_empty() {
                root_indent(source, root) + 2
            } else {
                mapping_indent(source, entries)
            };
            Ok(FilterCtx {
                existing: entries.iter().find(|e| e.key == "filters"),
                key_indent,
                fallback_pos: line_end_after(source, view_node.raw_span.end),
            })
        }
    }
}

fn expr_text(s: &str) -> String {
    emit_scalar(s, ScalarStyle::Double)
}

fn filter_group_block(key_indent: usize, exprs: &[String]) -> Vec<String> {
    let pad = " ".repeat(key_indent);
    let mut lines = vec![format!("{pad}filters:")];
    lines.push(format!("{pad}  and:"));
    for e in exprs {
        lines.push(format!("{pad}    - {}", expr_text(e)));
    }
    lines
}

fn filter_group_parts<'a>(
    entry: &'a YamlEntry,
) -> Result<(&'a YamlEntry, &'a YamlNode, &'a [YamlNode]), EditError> {
    let YamlKind::Mapping(entries) = &entry.value.kind else {
        return Err(EditError::new(
            "`filters` must be a string or a group mapping",
        ));
    };
    let group = entries
        .iter()
        .find(|e| matches!(e.key.as_str(), "and" | "or" | "not"))
        .ok_or_else(|| EditError::new("filter group needs `and`, `or` or `not`"))?;
    let items = group
        .value
        .as_seq()
        .ok_or_else(|| EditError::new("filter group value must be a list"))?;
    Ok((group, &group.value, items))
}

fn add_filter_row(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    target: FilterTarget,
    expr: &str,
    at: Option<usize>,
) -> Result<Vec<Patch>, EditError> {
    let ctx = filter_ctx(source, doc, root, target)?;
    let pad = " ".repeat(ctx.key_indent);
    let Some(entry) = ctx.existing else {
        let lines = filter_group_block(ctx.key_indent, &[expr.to_string()]);
        return Ok(vec![insert_lines_patch(source, ctx.fallback_pos, &lines)]);
    };
    match &entry.value.kind {
        YamlKind::Null => {
            let span = full_entry_span(source, entry.key_span.start, entry.value.raw_span.end);
            let prefix = entry_prefix(source, entry.key_span);
            let key = key_token(source, entry.key_span);
            let ending = detect_line_ending(source);
            let had_nl = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
            let mut text = format!("{prefix}{key}:");
            text.push_str(ending);
            text.push_str(&format!("{pad}  and:"));
            text.push_str(ending);
            text.push_str(&format!("{pad}    - {}", expr_text(expr)));
            if had_nl {
                text.push_str(ending);
            }
            Ok(vec![Patch::new(span, text)])
        }
        YamlKind::String(old) => {
            let mut exprs = vec![old.clone()];
            let idx = at.unwrap_or(exprs.len()).min(exprs.len());
            exprs.insert(idx, expr.to_string());
            let span = full_entry_span(source, entry.key_span.start, entry.value.raw_span.end);
            let prefix = entry_prefix(source, entry.key_span);
            let key = key_token(source, entry.key_span);
            let ending = detect_line_ending(source);
            let had_nl = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
            let mut text = format!("{prefix}{key}:");
            for (i, e) in exprs.iter().enumerate() {
                if i == 0 {
                    text.push_str(ending);
                    text.push_str(&format!("{pad}  and:"));
                }
                text.push_str(ending);
                text.push_str(&format!("{pad}    - {}", expr_text(e)));
            }
            if had_nl {
                text.push_str(ending);
            }
            Ok(vec![Patch::new(span, text)])
        }
        YamlKind::Mapping(map_entries) => {
            let group = map_entries
                .iter()
                .find(|e| matches!(e.key.as_str(), "and" | "or" | "not"))
                .ok_or_else(|| EditError::new("filter group needs `and`, `or` or `not`"))?;
            let items: &[YamlNode] = match &group.value.kind {
                YamlKind::Sequence(items) => items,
                YamlKind::Null => &[],
                _ => return Err(EditError::new("filter group value must be a list")),
            };
            let flow = source.as_bytes().get(group.value.span.start) == Some(&b'[');
            if flow || matches!(group.value.kind, YamlKind::Null) {
                if matches!(group.value.kind, YamlKind::Null) {
                    let span =
                        full_entry_span(source, group.key_span.start, group.value.raw_span.end);
                    let prefix = entry_prefix(source, group.key_span);
                    let key = key_token(source, group.key_span);
                    let ending = detect_line_ending(source);
                    let had_nl = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                    let group_indent = key_indent_column(source, group.key_span);
                    let mut text = format!("{prefix}{key}:");
                    text.push_str(ending);
                    text.push_str(&format!(
                        "{}- {}",
                        " ".repeat(group_indent + 2),
                        expr_text(expr)
                    ));
                    if had_nl {
                        text.push_str(ending);
                    }
                    Ok(vec![Patch::new(span, text)])
                } else {
                    let mut raws: Vec<String> = items
                        .iter()
                        .map(|n| source[n.span.range()].trim().to_string())
                        .collect();
                    let idx = at.unwrap_or(raws.len()).min(raws.len());
                    raws.insert(idx, expr_text(expr));
                    Ok(vec![Patch::new(
                        group.value.span.range(),
                        format!("[{}]", raws.join(", ")),
                    )])
                }
            } else if items.is_empty() {
                Err(EditError::new("filter group list is empty"))
            } else {
                let first_line = SourceMap::new(source).line_start(items[0].span.start);
                let item_indent = source[first_line..]
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count();
                let idx = at.unwrap_or(items.len()).min(items.len());
                let pos = if idx < items.len() {
                    SourceMap::new(source).line_start(items[idx].span.start)
                } else {
                    line_end_after(source, items.last().unwrap().span.end)
                };
                let line = format!("{}- {}", " ".repeat(item_indent), expr_text(expr));
                Ok(vec![insert_lines_patch(source, pos, &[line])])
            }
        }
        _ => Err(EditError::new(
            "`filters` must be a string or group mapping",
        )),
    }
}

fn set_filter_row(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    target: FilterTarget,
    index: usize,
    expr: &str,
) -> Result<Vec<Patch>, EditError> {
    let ctx = filter_ctx(source, doc, root, target)?;
    let Some(entry) = ctx.existing else {
        return Err(EditError::new("there is no filter row to edit"));
    };
    match &entry.value.kind {
        YamlKind::String(_) => {
            if index != 0 {
                return Err(EditError::new(format!("filter row {index} does not exist")));
            }
            let text = emit_like(source, &entry.value, expr);
            Ok(vec![Patch::new(entry.value.span.range(), text)])
        }
        YamlKind::Mapping(_) => {
            let (_, seq, items) = filter_group_parts(entry)?;
            let node = items
                .get(index)
                .ok_or_else(|| EditError::new(format!("filter row {index} does not exist")))?;
            let flow = source.as_bytes().get(seq.span.start) == Some(&b'[');
            if flow {
                let mut raws: Vec<String> = items
                    .iter()
                    .map(|n| source[n.span.range()].trim().to_string())
                    .collect();
                raws[index] = expr_text(expr);
                Ok(vec![Patch::new(
                    seq.span.range(),
                    format!("[{}]", raws.join(", ")),
                )])
            } else if let YamlKind::String(_) = node.kind {
                let text = emit_like(source, node, expr);
                Ok(vec![Patch::new(node.span.range(), text)])
            } else {
                let span = full_entry_span(source, node.span.start, node.span.end);
                let line_start = SourceMap::new(source).line_start(node.span.start);
                let indent = source[line_start..]
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count();
                let ending = detect_line_ending(source);
                let mut text = format!("{}- {}", " ".repeat(indent), expr_text(expr));
                if span.end > span.start && source.as_bytes()[span.end - 1] == b'\n' {
                    text.push_str(ending);
                }
                Ok(vec![Patch::new(span, text)])
            }
        }
        _ => Err(EditError::new("`filters` has no edit row")),
    }
}

fn remove_filter_row(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    target: FilterTarget,
    index: usize,
) -> Result<Vec<Patch>, EditError> {
    let ctx = filter_ctx(source, doc, root, target)?;
    let Some(entry) = ctx.existing else {
        return Err(EditError::new("there is no filter row to remove"));
    };
    match &entry.value.kind {
        YamlKind::String(_) => {
            if index != 0 {
                return Err(EditError::new(format!("filter row {index} does not exist")));
            }
            Ok(vec![remove_full_entry(
                source,
                entry.key_span.start,
                entry.value.raw_span.end,
            )])
        }
        YamlKind::Mapping(_) => {
            let (_, seq, items) = filter_group_parts(entry)?;
            let node = items
                .get(index)
                .ok_or_else(|| EditError::new(format!("filter row {index} does not exist")))?;
            if items.len() == 1 {
                return Ok(vec![remove_full_entry(
                    source,
                    entry.key_span.start,
                    entry.value.raw_span.end,
                )]);
            }
            let flow = source.as_bytes().get(seq.span.start) == Some(&b'[');
            if flow {
                let raws: Vec<String> = items
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != index)
                    .map(|(_, n)| source[n.span.range()].trim().to_string())
                    .collect();
                Ok(vec![Patch::new(
                    seq.span.range(),
                    format!("[{}]", raws.join(", ")),
                )])
            } else {
                Ok(vec![remove_full_entry(
                    source,
                    node.span.start,
                    node.span.end,
                )])
            }
        }
        _ => Err(EditError::new("`filters` has no row to remove")),
    }
}

fn move_filter_row(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    from: FilterTarget,
    index: usize,
    to: FilterTarget,
    to_index: Option<usize>,
) -> Result<Vec<Patch>, EditError> {
    let expr = {
        let node = match from {
            FilterTarget::Global => doc.filters.as_ref(),
            FilterTarget::View(v) => doc.views.get(v).and_then(|view| view.filters.as_ref()),
        }
        .ok_or_else(|| EditError::new("there is no source filter row to move"))?;
        match node {
            crate::schema::FilterNode::Expr { expr, .. } => {
                if index != 0 {
                    return Err(EditError::new(format!("filter row {index} does not exist")));
                }
                expr.clone()
            }
            crate::schema::FilterNode::Group { items, .. } => match items.get(index) {
                Some(crate::schema::FilterNode::Expr { expr, .. }) => expr.clone(),
                _ => {
                    return Err(EditError::new(
                        "only expression filter rows can be moved between lists",
                    ));
                }
            },
        }
    };
    if from != to {
        let mut patches = remove_filter_row(source, doc, root, from, index)?;
        let add = add_filter_row(source, doc, root, to, &expr, to_index)?;
        patches.extend(add);
        return Ok(patches);
    }
    let ctx = filter_ctx(source, doc, root, from)?;
    let entry = ctx
        .existing
        .ok_or_else(|| EditError::new("there is no filter list to reorder"))?;
    if let YamlKind::String(_) = &entry.value.kind {
        return Ok(Vec::new());
    }
    let (_, seq, items) = filter_group_parts(entry)?;
    let flow = source.as_bytes().get(seq.span.start) == Some(&b'[');
    if flow {
        let mut raws: Vec<String> = items
            .iter()
            .map(|n| source[n.span.range()].trim().to_string())
            .collect();
        let moved = raws.remove(index);
        let insert_at = to_index.unwrap_or(raws.len()).min(raws.len());
        raws.insert(insert_at, moved);
        return Ok(vec![Patch::new(
            seq.span.range(),
            format!("[{}]", raws.join(", ")),
        )]);
    }
    let blocks: Vec<(Range<usize>, String)> = items
        .iter()
        .map(|n| {
            let span = full_entry_span(source, n.span.start, n.span.end);
            let text = source[span.clone()].to_string();
            (span, text)
        })
        .collect();
    let start = blocks.first().unwrap().0.start;
    let end = blocks.last().unwrap().0.end;
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    let moved = order.remove(index);
    let insert_at = to_index.unwrap_or(order.len()).min(order.len());
    order.insert(insert_at, moved);
    let ending = detect_line_ending(source);
    let mut text = String::new();
    for (pos, idx) in order.iter().enumerate() {
        let block = &blocks[*idx].1;
        text.push_str(block);
        if pos + 1 < order.len() && !block.ends_with('\n') {
            text.push_str(ending);
        }
    }
    Ok(vec![Patch::new(start..end, text)])
}

fn set_column_size(
    source: &str,
    doc: &BaseDoc,
    root: &[YamlEntry],
    view_index: usize,
    property: &str,
    width: Option<f64>,
) -> Result<Vec<Patch>, EditError> {
    let (view_node, entries) = locate_view(doc, root, view_index)?;
    let key_entry = entries.iter().find(|e| e.key == "columnSize");
    let Some(entry) = key_entry else {
        let Some(w) = width else {
            return Ok(Vec::new());
        };
        let indent = mapping_indent(source, entries);
        let pos = entries
            .last()
            .map(|e| line_end_after(source, e.value.raw_span.end))
            .unwrap_or_else(|| line_end_after(source, view_node.raw_span.end));
        let lines = vec![
            format!("{}columnSize:", " ".repeat(indent)),
            format!(
                "{}  {}: {}",
                " ".repeat(indent),
                emit_scalar(property, ScalarStyle::Plain),
                yaml_number(w)
            ),
        ];
        return Ok(vec![insert_lines_patch(source, pos, &lines)]);
    };
    match &entry.value.kind {
        YamlKind::Null => match width {
            None => Ok(vec![remove_full_entry(
                source,
                entry.key_span.start,
                entry.value.raw_span.end,
            )]),
            Some(w) => {
                let span = full_entry_span(source, entry.key_span.start, entry.value.raw_span.end);
                let prefix = entry_prefix(source, entry.key_span);
                let key = key_token(source, entry.key_span);
                let ending = detect_line_ending(source);
                let had_nl = span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                let indent = key_indent_column(source, entry.key_span);
                let mut text = format!("{prefix}{key}:");
                text.push_str(ending);
                text.push_str(&format!(
                    "{}{}: {}",
                    " ".repeat(indent + 2),
                    emit_scalar(property, ScalarStyle::Plain),
                    yaml_number(w)
                ));
                if had_nl {
                    text.push_str(ending);
                }
                Ok(vec![Patch::new(span, text)])
            }
        },
        YamlKind::Mapping(cols) => {
            let flow = source.as_bytes().get(entry.value.span.start) == Some(&b'{');
            if flow {
                let mut parts: Vec<(String, String)> = cols
                    .iter()
                    .filter(|c| c.key != property || width.is_some())
                    .map(|c| {
                        let key_text = source[c.key_span.range()].to_string();
                        let val_text = if c.key == property {
                            yaml_number(width.unwrap_or(0.0))
                        } else {
                            source[c.value.span.range()].to_string()
                        };
                        (key_text, val_text)
                    })
                    .collect();
                if width.is_some() && !cols.iter().any(|c| c.key == property) {
                    parts.push((
                        emit_scalar(property, ScalarStyle::Plain),
                        yaml_number(width.unwrap_or(0.0)),
                    ));
                }
                let text = format!(
                    "{{{}}}",
                    parts
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                return Ok(vec![Patch::new(entry.value.span.range(), text)]);
            }
            let existing = cols.iter().find(|c| c.key == property);
            match (existing, width) {
                (Some(col), Some(w)) => {
                    if matches!(col.value.kind, YamlKind::Integer(_) | YamlKind::Float(_)) {
                        Ok(vec![Patch::new(col.value.span.range(), yaml_number(w))])
                    } else {
                        let span =
                            full_entry_span(source, col.key_span.start, col.value.raw_span.end);
                        let prefix = entry_prefix(source, col.key_span);
                        let key = key_token(source, col.key_span);
                        let ending = detect_line_ending(source);
                        let had_nl =
                            span.end > span.start && source.as_bytes()[span.end - 1] == b'\n';
                        let mut text = format!("{prefix}{key}: {}", yaml_number(w));
                        if had_nl {
                            text.push_str(ending);
                        }
                        Ok(vec![Patch::new(span, text)])
                    }
                }
                (Some(col), None) => {
                    if cols.len() == 1 {
                        Ok(vec![remove_full_entry(
                            source,
                            entry.key_span.start,
                            entry.value.raw_span.end,
                        )])
                    } else {
                        Ok(vec![remove_full_entry(
                            source,
                            col.key_span.start,
                            col.value.raw_span.end,
                        )])
                    }
                }
                (None, Some(w)) => {
                    let indent = cols
                        .first()
                        .map(|c| key_indent_column(source, c.key_span))
                        .unwrap_or(key_indent_column(source, entry.key_span) + 2);
                    let pos = cols
                        .last()
                        .map(|c| line_end_after(source, c.value.raw_span.end))
                        .unwrap_or_else(|| line_end_after(source, entry.value.raw_span.end));
                    let line = format!(
                        "{}{}: {}",
                        " ".repeat(indent),
                        emit_scalar(property, ScalarStyle::Plain),
                        yaml_number(w)
                    );
                    Ok(vec![insert_lines_patch(source, pos, &[line])])
                }
                (None, None) => Ok(Vec::new()),
            }
        }
        _ => Err(EditError::new("`columnSize` must be a mapping")),
    }
}

fn apply_action(source: &str, doc: &BaseDoc, action: &EditAction) -> Result<Vec<Patch>, EditError> {
    let root = root_entries(doc)?;
    match action {
        EditAction::SetDisplayName {
            property,
            display_name,
        } => set_display_name(source, doc, property, display_name.as_deref()),
        EditAction::SetFormula { name, expr } => {
            set_named_expression(source, doc, root, "formulas", name, expr.as_deref())
        }
        EditAction::SetSummary { name, expr } => {
            set_named_expression(source, doc, root, "summaries", name, expr.as_deref())
        }
        EditAction::SetViewName { view, name } => {
            let text = emit_scalar(name, ScalarStyle::Plain);
            view_set_scalar(source, doc, root, *view, "name", Some(&text))
        }
        EditAction::SetViewType { view, view_type } => {
            let text = emit_scalar(view_type, ScalarStyle::Plain);
            view_set_scalar(source, doc, root, *view, "type", Some(&text))
        }
        EditAction::AddView {
            view_type,
            name,
            order,
            at,
        } => add_view(source, doc, root, view_type, name, order.as_deref(), *at),
        EditAction::RemoveView { .. } | EditAction::MoveView { .. } => {
            remove_or_move_view(source, doc, root, action)
        }
        EditAction::SetViewOrder { view, order } => set_view_order(source, doc, root, *view, order),
        EditAction::SetViewSort { view, sort } => set_view_sort(source, doc, root, *view, sort),
        EditAction::SetViewGroupBy { view, group_by } => set_view_group_by(
            source,
            doc,
            root,
            *view,
            group_by.as_ref().map(|(p, d)| (p.as_str(), *d)),
        ),
        EditAction::SetViewGroupOrder { view, group_order } => {
            set_view_group_order(source, doc, root, *view, group_order.as_deref())
        }
        EditAction::SetViewLimit { view, limit } => match limit {
            Some(n) => {
                let text = n.to_string();
                view_set_scalar(source, doc, root, *view, "limit", Some(&text))
            }
            None => view_set_scalar(source, doc, root, *view, "limit", None),
        },
        EditAction::SetViewSummary {
            view,
            property,
            summary,
        } => set_view_summary(source, doc, root, *view, property, summary.as_deref()),
        EditAction::SetViewOption { view, key, value } => {
            let (view_node, entries) = locate_view(doc, root, *view)?;
            let emitted = value.as_ref().map(edit_scalar_text);
            // Style-aware string replacement when the existing value is a string scalar.
            if let Some(EditScalar::String(s)) = value
                && let Some(e) = entries.iter().find(|e| e.key.as_str() == key.as_str())
                && matches!(&e.value.kind, YamlKind::String(_))
            {
                let text = emit_like(source, &e.value, s);
                return Ok(vec![Patch::new(e.value.span.range(), text)]);
            }
            let fallback = line_end_after(source, view_node.raw_span.end);
            let indent = mapping_indent(source, entries);
            set_map_scalar(source, entries, fallback, indent, key, emitted.as_deref())
        }
        EditAction::SetFilter { target, filter } => {
            set_filter(source, doc, root, *target, filter.as_deref())
        }
        EditAction::AddFilterRow { target, expr, at } => {
            add_filter_row(source, doc, root, *target, expr, *at)
        }
        EditAction::SetFilterRow {
            target,
            index,
            expr,
        } => set_filter_row(source, doc, root, *target, *index, expr),
        EditAction::RemoveFilterRow { target, index } => {
            remove_filter_row(source, doc, root, *target, *index)
        }
        EditAction::MoveFilterRow {
            from,
            index,
            to,
            to_index,
        } => move_filter_row(source, doc, root, *from, *index, *to, *to_index),
        EditAction::SetColumnSize {
            view,
            property,
            width,
        } => set_column_size(source, doc, root, *view, property, *width),
    }
}

/// Validate a patch range and splice one patch into `source`.
pub fn apply_patch(source: &str, patch: &Patch) -> Result<String, EditError> {
    apply_patches(source, std::slice::from_ref(patch))
}

/// Apply non-overlapping patches in ascending source order (or any order; sorted here).
pub fn apply_patches(source: &str, patches: &[Patch]) -> Result<String, EditError> {
    let mut ordered: Vec<&Patch> = patches.iter().collect();
    ordered.sort_by_key(|p| (p.range.start, p.range.end));
    let mut last_end = 0usize;
    for p in &ordered {
        if p.range.start > p.range.end
            || p.range.end > source.len()
            || !source.is_char_boundary(p.range.start)
            || !source.is_char_boundary(p.range.end)
        {
            return Err(EditError::new("edit patch has an invalid byte range"));
        }
        if p.range.start < last_end {
            return Err(EditError::new("edit patches overlap"));
        }
        last_end = p.range.end;
    }
    let mut out = String::with_capacity(source.len() + 64);
    let mut cursor = 0;
    for p in ordered {
        out.push_str(&source[cursor..p.range.start]);
        out.push_str(&p.replacement);
        cursor = p.range.end;
    }
    out.push_str(&source[cursor..]);
    Ok(out)
}

fn source_hash(source: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in source.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Plan patches for one edit action against `source`. The action is refused when the source is
/// unparsable, the target is missing or the edit cannot be expressed safely.
pub fn plan_edit(source: &str, action: &EditAction) -> Result<Vec<Patch>, EditError> {
    let doc = parse_base_doc(source);
    if doc.fatal {
        return Err(EditError::new(
            "the base source does not parse; fix the YAML before editing through the form",
        ));
    }
    plan_edit_with_doc(source, &doc, action)
}

/// Plan patches against an already-parsed document, refusing stale spans if the document does not
/// match `source`.
pub fn plan_edit_with_doc(
    source: &str,
    doc: &BaseDoc,
    action: &EditAction,
) -> Result<Vec<Patch>, EditError> {
    if doc.source_len != source.len() || doc.source_hash != source_hash(source) {
        return Err(EditError::new(
            "the document is stale; re-parse the source before editing",
        ));
    }
    if let Some(root) = &doc.raw_root
        && (root.raw_span.end > source.len() || root.raw_span.start > root.raw_span.end)
    {
        return Err(EditError::new(
            "the document spans do not match the source; reload before editing",
        ));
    }
    let mut patches = apply_action(source, doc, action)?;
    patches.sort_by_key(|p| (p.range.start, p.range.end));
    // Validate that applying the patches produces parsable YAML and semantic doc.
    let mut candidate = source.to_string();
    for patch in patches.iter().rev() {
        candidate = apply_patch(&candidate, patch)?;
    }
    let parsed = parse_base_doc(&candidate);
    if parsed.fatal {
        return Err(EditError::new(
            "the edit would produce invalid YAML; refused without changing the document",
        ));
    }
    Ok(patches)
}

/// Apply an edit action atomically: plan patches, apply them as one transaction, validate the
/// result parses, and return the new source with the patches.
pub fn apply_edit(source: &str, action: &EditAction) -> Result<EditResult, EditError> {
    let doc = parse_base_doc(source);
    if doc.fatal {
        return Err(EditError::new(
            "the base source does not parse; fix the YAML before editing",
        ));
    }
    let patches = plan_edit_with_doc(source, &doc, action)?;
    let mut new_source = source.to_string();
    for patch in patches.iter().rev() {
        new_source = apply_patch(&new_source, patch)?;
    }
    Ok(EditResult {
        source: new_source,
        patches,
    })
}

/// Apply an action to an already-parsed document, refusing if the source changed since parsing.
pub fn apply_edit_with_doc(
    source: &str,
    doc: &BaseDoc,
    action: &EditAction,
) -> Result<EditResult, EditError> {
    let patches = plan_edit_with_doc(source, doc, action)?;
    let mut new_source = source.to_string();
    for patch in patches.iter().rev() {
        new_source = apply_patch(&new_source, patch)?;
    }
    Ok(EditResult {
        source: new_source,
        patches,
    })
}

/// Default template for a new `.base` file (one table view named `View`).
pub fn new_base_template(name: &str) -> String {
    let ending = "\n";
    format!(
        "views:{e}  - type: table{e}    name: {}{e}    order:{e}      - file.name{e}",
        emit_scalar(name, ScalarStyle::Double),
        e = ending
    )
}

/// Convenience: set a layout key from a string value.
pub fn set_view_option_string(
    source: &str,
    view: usize,
    key: &str,
    value: Option<&str>,
) -> Result<EditResult, EditError> {
    apply_edit(
        source,
        &EditAction::SetViewOption {
            view,
            key: key.to_string(),
            value: value.map(|s| EditScalar::String(s.to_string())),
        },
    )
}

/// Convenience: set row height.
pub fn set_row_height(
    source: &str,
    view: usize,
    height: Option<RowHeight>,
) -> Result<EditResult, EditError> {
    set_view_option_string(source, view, "rowHeight", height.map(|h| h.as_str()))
}

/// Convenience: set image fit.
pub fn set_image_fit(
    source: &str,
    view: usize,
    fit: Option<ImageFit>,
) -> Result<EditResult, EditError> {
    set_view_option_string(source, view, "imageFit", fit.map(|f| f.as_str()))
}

/// Convenience: set list markers.
pub fn set_list_markers(
    source: &str,
    view: usize,
    markers: Option<ListMarkers>,
) -> Result<EditResult, EditError> {
    set_view_option_string(source, view, "markers", markers.map(|m| m.as_str()))
}
