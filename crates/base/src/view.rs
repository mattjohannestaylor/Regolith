//! Pure view models for the table, cards, list and kanban layouts.
//!
//! These types contain no GPUI imports: `app-ui` draws them, tests assert on them directly, and
//! formatting/color/image-source rules live here so they are identical in the window, embeds and
//! CSV export. Remote images are never fetched in this crate; they are represented as remote
//! sources for the UI to render as a labelled placeholder/link.

use std::collections::BTreeMap;

use crate::plan::{BaseResult, Cell, ResultRow};
use crate::schema::{BaseDoc, BaseView, ImageFit, ListMarkers, RowHeight, ViewLayout, ViewType};
use crate::value::{Value, display_text};

/// A CSS color parsed from a small allowlist (hex, rgb/rgba, named, theme variable).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CssColor {
    /// `#rrggbb` / `#rrggbbaa` packed as `0xRRGGBBAA`.
    Hex(u32),
    /// `rgb(r,g,b)` or `rgba(r,g,b,a)`.
    Rgba(u8, u8, u8, u8),
    /// A small named-color allowlist.
    Named(String),
    /// A theme variable reference (`var(--token)`), validated to a safe token name.
    ThemeVar(String),
}

/// Parse a safe card cover color. Anything outside the allowlist returns `None` (no raw CSS
/// injection from note frontmatter).
pub fn parse_css_color(input: &str) -> Option<CssColor> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let digits: Vec<char> = hex.chars().collect();
        let parse_hex = |slice: &[char]| -> Option<u32> {
            let text: String = slice.iter().collect();
            u32::from_str_radix(&text, 16).ok()
        };
        return match digits.len() {
            3 => {
                let r = parse_hex(&digits[0..1])?;
                let g = parse_hex(&digits[1..2])?;
                let b = parse_hex(&digits[2..3])?;
                Some(CssColor::Hex(
                    (r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | 0xFF,
                ))
            }
            4 => {
                let r = parse_hex(&digits[0..1])?;
                let g = parse_hex(&digits[1..2])?;
                let b = parse_hex(&digits[2..3])?;
                let a = parse_hex(&digits[3..4])?;
                Some(CssColor::Hex(
                    (r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | (a * 17),
                ))
            }
            6 => parse_hex(&digits[0..6]).map(|v| CssColor::Hex((v << 8) | 0xFF)),
            8 => parse_hex(&digits[0..8]).map(CssColor::Hex),
            _ => None,
        };
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<&str> = rest.split(',').map(str::trim).collect();
        if parts.len() == 3
            && let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
            )
        {
            return Some(CssColor::Rgba(r, g, b, 255));
        }
        return None;
    }
    if let Some(rest) = lower
        .strip_prefix("rgba(")
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<&str> = rest.split(',').map(str::trim).collect();
        if parts.len() == 4
            && let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
                parts[3].parse::<f64>(),
            )
            && (0.0..=1.0).contains(&a)
        {
            return Some(CssColor::Rgba(r, g, b, (a * 255.0).round() as u8));
        }
        return None;
    }
    if let Some(var) = lower.strip_prefix("var(").and_then(|r| r.strip_suffix(')')) {
        let name = var.trim();
        if let Some(token) = name.strip_prefix("--")
            && !token.is_empty()
            && token.len() <= 64
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Some(CssColor::ThemeVar(format!("--{token}")));
        }
        return None;
    }
    let named = [
        "black",
        "white",
        "red",
        "green",
        "blue",
        "yellow",
        "orange",
        "purple",
        "pink",
        "gray",
        "grey",
        "silver",
        "maroon",
        "olive",
        "navy",
        "teal",
        "aqua",
        "fuchsia",
        "lime",
        "transparent",
    ];
    if named.contains(&lower.as_str()) {
        return Some(CssColor::Named(lower));
    }
    None
}

/// A card/list field value ready for rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewCell {
    /// Display text (escaped text; HTML cells are sanitized by the UI before display).
    pub text: String,
    /// The underlying value for typed rendering (link/file/url/image/icon/html/bool/date).
    pub value: Value,
    /// Error text when evaluation failed.
    pub error: Option<String>,
    /// Presentation kind.
    pub kind: CellKind,
}

/// How a cell should be presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// Null/empty.
    Empty,
    /// Plain text.
    Text,
    /// Number.
    Number,
    /// Boolean (render as checkbox).
    Bool,
    /// Date or date-time.
    Date,
    /// List joined with commas.
    List,
    /// Clickable link value.
    Link,
    /// Clickable vault file.
    File,
    /// External URL.
    Url,
    /// Image source (local path or remote placeholder).
    Image,
    /// Icon name.
    Icon,
    /// HTML (must go through the sanitizer in the UI).
    Html,
    /// Evaluation error.
    Error,
}

impl CellKind {
    /// Classify a value.
    pub fn of(value: &Value, error: bool) -> CellKind {
        if error {
            return CellKind::Error;
        }
        match value {
            Value::Null => CellKind::Empty,
            Value::Bool(_) => CellKind::Bool,
            Value::Number(_) => CellKind::Number,
            Value::String(_) => CellKind::Text,
            Value::Date(_) | Value::Duration(_) => CellKind::Date,
            Value::List(_) => CellKind::List,
            Value::Object(_) | Value::Regex(_) => CellKind::Text,
            Value::File(_) => CellKind::File,
            Value::Link(_) => CellKind::Link,
            Value::Url(_) => CellKind::Url,
            Value::Image(_) => CellKind::Image,
            Value::Icon(_) => CellKind::Icon,
            Value::Html(_) => CellKind::Html,
        }
    }
}

impl ViewCell {
    /// Build from a plan cell.
    pub fn from_cell(cell: &Cell) -> ViewCell {
        let error = cell.error.clone();
        ViewCell {
            text: cell.display(),
            kind: CellKind::of(&cell.value, error.is_some()),
            value: cell.value.clone(),
            error,
        }
    }

    /// Build from a bare value.
    pub fn from_value(value: Value) -> ViewCell {
        ViewCell {
            text: display_text(&value),
            kind: CellKind::of(&value, false),
            value,
            error: None,
        }
    }

    /// Whether the cell is an error.
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }
}

/// A clip/cover for a card or kanban card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    /// No cover configured or the property is empty.
    None,
    /// A local vault image path (UI resolves via the thumbnail cache).
    LocalImage(String),
    /// A remote image URL: never fetched offline; rendered as a labelled link/placeholder.
    RemoteImage(String),
    /// A CSS color cover from a hex/rgb/named/theme value.
    Color(CssColor),
}

impl Cover {
    /// Build a cover from a property value (already the configured `image` property).
    pub fn from_value(value: &Value) -> Cover {
        match value {
            Value::Null => Cover::None,
            Value::Image(s) => image_source(s),
            Value::Url(u) => image_source(u),
            Value::Link(l) => {
                let source = l.resolved.clone().unwrap_or_else(|| l.target.clone());
                image_source(&source)
            }
            Value::File(p) => match safe_image_source(p) {
                Some(ImageSource::Local(path)) => Cover::LocalImage(path),
                Some(ImageSource::Remote(url)) => Cover::RemoteImage(url),
                None => Cover::None,
            },
            Value::String(s) => image_source(s),
            other => {
                let text = display_text(other);
                if text.is_empty() {
                    Cover::None
                } else {
                    image_source(&text)
                }
            }
        }
    }
}

fn image_source(s: &str) -> Cover {
    let t = s.trim();
    if t.is_empty() {
        return Cover::None;
    }
    if (t.starts_with('#')
        || t.starts_with("rgb(")
        || t.starts_with("rgba(")
        || t.starts_with("var("))
        && let Some(c) = parse_css_color(t)
    {
        return Cover::Color(c);
    }
    // Allow wikilink text `[[file.png]]` in a plain string property.
    let stripped = t
        .strip_prefix("[[")
        .and_then(|r| r.strip_suffix("]]"))
        .unwrap_or(t);
    let path = stripped.split('|').next().unwrap_or(stripped).trim();
    // Named colors are valid covers too.
    if let Some(c) = parse_css_color(path) {
        return Cover::Color(c);
    }
    match safe_image_source(path) {
        Some(ImageSource::Local(path)) => Cover::LocalImage(path),
        Some(ImageSource::Remote(url)) => Cover::RemoteImage(url),
        None => Cover::None,
    }
}

/// Format a value for display (helper around `display_text`).
pub fn format_value(value: &Value) -> String {
    display_text(value)
}

/// One field rendered inside a card or list item.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewField {
    /// Property id.
    pub property: String,
    /// Display title.
    pub title: String,
    /// Cell value.
    pub cell: ViewCell,
}

/// A card (cards and kanban layouts).
#[derive(Clone, Debug, PartialEq)]
pub struct CardModel {
    /// Row file path.
    pub path: String,
    /// Primary title text (first `order` property, or file name).
    pub title: String,
    /// Primary title cell.
    pub title_cell: ViewCell,
    /// Remaining configured properties.
    pub fields: Vec<ViewField>,
    /// Cover image/color from the configured `image` property.
    pub cover: Cover,
    /// Optional accent color when the first field is a color (cards only).
    pub color: Option<CssColor>,
}

/// One group header.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupModel {
    /// Typed key (`None` for the no-value group).
    pub key: Option<Value>,
    /// Header text (`None` for no value).
    pub label: String,
    /// Indices into the flat row list, in display order.
    pub rows: Vec<usize>,
    /// Whether this group is explicitly empty from `groupOrder`.
    pub explicit_empty: bool,
}

/// Tables.
#[derive(Clone, Debug, PartialEq)]
pub struct TableView {
    /// Row height setting.
    pub row_height: RowHeight,
    /// Columns in `order`.
    pub columns: Vec<TableColumnModel>,
    /// Visible rows.
    pub rows: Vec<TableRowModel>,
    /// Groups in display order, if grouped.
    pub groups: Vec<GroupModel>,
    /// Overall summary cells keyed by canonical property key.
    pub summaries: BTreeMap<String, ViewCell>,
    /// Per-group summaries keyed by group index then property key.
    pub group_summaries: BTreeMap<usize, BTreeMap<String, ViewCell>>,
    /// Explicit `columnSize` widths.
    pub column_widths: BTreeMap<String, f64>,
    /// Limit/search/group notice.
    pub notice: Option<String>,
    /// Total matched rows before limit.
    pub total_matched: usize,
}

/// A table column view model.
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumnModel {
    /// Property id.
    pub id: String,
    /// Canonical key.
    pub key: String,
    /// Display title.
    pub title: String,
    /// Property namespace.
    pub root: crate::schema::PropertyRoot,
    /// Read-only cell rule (file/formula properties).
    pub read_only: bool,
}

/// A table row view model.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRowModel {
    /// Row file path.
    pub path: String,
    /// Cells matching the columns.
    pub cells: Vec<ViewCell>,
}

/// Cards layout.
#[derive(Clone, Debug, PartialEq)]
pub struct CardsView {
    /// Card width in pixels (default 200, clamped 50..=800).
    pub card_size: f64,
    /// Cover fit.
    pub image_fit: ImageFit,
    /// Cover aspect ratio (default 1.0).
    pub aspect_ratio: f64,
    /// Cards in display order.
    pub cards: Vec<CardModel>,
    /// Groups when grouped; cards are in group order.
    pub groups: Vec<GroupModel>,
    /// Notice.
    pub notice: Option<String>,
}

/// List layout.
#[derive(Clone, Debug, PartialEq)]
pub struct ListView {
    /// Marker style.
    pub markers: ListMarkers,
    /// Indent remaining properties under the title.
    pub indent_properties: bool,
    /// Separator between properties when not indented.
    pub separator: String,
    /// Items in display order.
    pub items: Vec<ListItemModel>,
    /// Groups when grouped.
    pub groups: Vec<GroupModel>,
    /// Notice.
    pub notice: Option<String>,
}

/// One list item.
#[derive(Clone, Debug, PartialEq)]
pub struct ListItemModel {
    /// File path.
    pub path: String,
    /// Primary first-property text.
    pub title: String,
    /// Primary cell.
    pub title_cell: ViewCell,
    /// Remaining fields.
    pub fields: Vec<ViewField>,
    /// One-line rendering with the separator applied (when not indented).
    pub line: String,
}

/// Kanban layout.
#[derive(Clone, Debug, PartialEq)]
pub struct KanbanView {
    /// Column width in pixels (default 280, clamped 200..=500).
    pub column_width: f64,
    /// Cover fit.
    pub image_fit: ImageFit,
    /// Cover aspect ratio.
    pub aspect_ratio: f64,
    /// Columns in display order.
    pub columns: Vec<KanbanColumnModel>,
    /// Grouping property id.
    pub group_by: Option<String>,
    /// How a card move maps back to a vault edit.
    pub move_kind: KanbanMove,
    /// Reason moves are disabled, if any.
    pub move_blocked: Option<String>,
    /// Notice.
    pub notice: Option<String>,
}

/// One kanban column.
#[derive(Clone, Debug, PartialEq)]
pub struct KanbanColumnModel {
    /// Group key.
    pub key: Option<Value>,
    /// Column label (`None` for no value).
    pub label: String,
    /// Cards in this column.
    pub cards: Vec<CardModel>,
    /// Whether cards in this column can be dropped into another column.
    pub movable: bool,
    /// Whether a new note can be created in this column.
    pub can_create_note: bool,
}

/// How a kanban move changes the vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KanbanMove {
    /// Set a note frontmatter property to the destination column value.
    NoteProperty(String),
    /// Move the file into the destination folder (`file.folder` grouping).
    Folder,
    /// Moves are not allowed for this grouping.
    Disabled,
}

/// The classified surface for a result.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewSurface {
    /// Table.
    Table(TableView),
    /// Cards.
    Cards(CardsView),
    /// List.
    List(ListView),
    /// Kanban.
    Kanban(KanbanView),
    /// Unsupported/unknown layout or an unparsable base; preserve the view config.
    Unsupported {
        /// View type label.
        view_type: String,
        /// Reason shown to the user.
        reason: String,
        /// Original view name.
        view_name: String,
    },
}

/// Classify how a kanban move is performed from a `groupBy` property id.
pub fn kanban_move_for(group_property: &str) -> (KanbanMove, Option<String>) {
    let trimmed = group_property.trim();
    if trimmed == "file.folder" {
        return (KanbanMove::Folder, None);
    }
    if trimmed.starts_with("formula.") {
        return (
            KanbanMove::Disabled,
            Some("Cards cannot be moved when grouping by a formula".to_string()),
        );
    }
    if trimmed.starts_with("file.")
        || trimmed == "file"
        || trimmed == "this"
        || trimmed.starts_with("this.")
    {
        return (
            KanbanMove::Disabled,
            Some(format!(
                "Cards cannot be moved when grouping by `{trimmed}`; only note properties and `file.folder` allow moves"
            )),
        );
    }
    let key = trimmed.strip_prefix("note.").unwrap_or(trimmed).to_string();
    (KanbanMove::NoteProperty(key), None)
}

/// Find the selected view in a document (by result view index).
pub fn view_for_result<'a>(doc: &'a BaseDoc, result: &BaseResult) -> Option<&'a BaseView> {
    doc.views
        .iter()
        .find(|v| v.index == result.view_index)
        .or_else(|| doc.views.get(result.view_index))
        .or_else(|| doc.default_view())
}

fn clamp_card_size(value: Option<f64>) -> f64 {
    value.unwrap_or(200.0).clamp(50.0, 800.0)
}

fn clamp_column_width(value: Option<f64>) -> f64 {
    value.unwrap_or(280.0).clamp(200.0, 500.0)
}

fn aspect(value: Option<f64>) -> f64 {
    value.filter(|v| *v > 0.0).unwrap_or(1.0)
}

fn order_ids(view: &BaseView) -> Vec<String> {
    if view.order.is_empty() {
        vec!["file.name".to_string()]
    } else {
        view.order.clone()
    }
}

fn title_and_fields(
    result: &BaseResult,
    view: &BaseView,
    row: &ResultRow,
) -> (ViewCell, String, Vec<ViewField>, Vec<ViewField>) {
    let order = order_ids(view);
    let title_id = order
        .first()
        .cloned()
        .unwrap_or_else(|| "file.name".to_string());
    let title_cell = row
        .value(&title_id)
        .map(ViewCell::from_cell)
        .unwrap_or_else(|| ViewCell::from_value(Value::String(row.path.clone())));
    let mut title = title_cell.text.clone();
    if title.is_empty() || title_cell.is_error() {
        // Fallback to the file name when the configured title property is empty.
        title = row.path.rsplit('/').next().unwrap_or(&row.path).to_string();
    }
    let mut all_fields = Vec::new();
    for id in order.iter().skip(1) {
        let cell = row
            .value(id)
            .map(ViewCell::from_cell)
            .unwrap_or_else(|| ViewCell::from_value(Value::Null));
        let title = result
            .columns
            .iter()
            .find(|c| c.id.as_str() == id.as_str())
            .map(|c| c.title.clone())
            .unwrap_or_else(|| id.clone());
        let field = ViewField {
            property: id.clone(),
            title,
            cell,
        };
        all_fields.push(field);
    }
    let fields = all_fields;
    (title_cell, title, fields, Vec::new())
}

fn cover_for(result: &BaseResult, view: &BaseView, row: &ResultRow) -> (Cover, Option<CssColor>) {
    let mut cover = Cover::None;
    let mut color = None;
    if let Some(prop) = &view.layout.image
        && let Some(cell) = row.value(prop)
        && !cell.is_error()
    {
        cover = Cover::from_value(&cell.value);
        if let Cover::Color(c) = &cover {
            color = Some(c.clone());
        }
    }
    let _ = result;
    (cover, color)
}

/// Build the table view model.
pub fn table_view(result: &BaseResult, doc: &BaseDoc, view: &BaseView) -> TableView {
    let columns: Vec<TableColumnModel> = result
        .columns
        .iter()
        .map(|c| TableColumnModel {
            id: c.id.clone(),
            key: c.key.clone(),
            title: c.title.clone(),
            root: c.root,
            read_only: c.read_only,
        })
        .collect();
    let rows: Vec<TableRowModel> = result
        .rows
        .iter()
        .map(|row| TableRowModel {
            path: row.path.clone(),
            cells: row.cells.iter().map(ViewCell::from_cell).collect(),
        })
        .collect();
    let groups: Vec<GroupModel> = result
        .groups
        .iter()
        .map(|g| GroupModel {
            key: g.key.clone(),
            label: g.label.clone(),
            rows: g.rows.clone(),
            explicit_empty: g.explicit_empty,
        })
        .collect();
    let mut summaries = BTreeMap::new();
    for s in &result.summaries {
        summaries.insert(
            crate::plan::value_key(&s.property),
            ViewCell::from_cell(&s.cell),
        );
    }
    let mut group_summaries = BTreeMap::new();
    for (gi, g) in result.groups.iter().enumerate() {
        let mut map = BTreeMap::new();
        for s in &g.summaries {
            map.insert(
                crate::plan::value_key(&s.property),
                ViewCell::from_cell(&s.cell),
            );
        }
        group_summaries.insert(gi, map);
    }
    let mut column_widths = BTreeMap::new();
    for (prop, width) in &view.layout.column_size {
        column_widths.insert(crate::plan::value_key(prop), *width);
    }
    let _ = doc;
    TableView {
        row_height: view.layout.row_height.unwrap_or(RowHeight::Short),
        columns,
        rows,
        groups,
        summaries,
        group_summaries,
        column_widths,
        notice: result.notice.clone(),
        total_matched: result.total_matched,
    }
}

/// Build the cards view model.
pub fn cards_view(result: &BaseResult, doc: &BaseDoc, view: &BaseView) -> CardsView {
    let _ = doc;
    let mut cards = Vec::new();
    for row in &result.rows {
        let (title_cell, title, fields, _) = title_and_fields(result, view, row);
        let (cover, color) = cover_for(result, view, row);
        cards.push(CardModel {
            path: row.path.clone(),
            title,
            title_cell,
            fields,
            cover,
            color,
        });
    }
    let groups: Vec<GroupModel> = result
        .groups
        .iter()
        .map(|g| GroupModel {
            key: g.key.clone(),
            label: g.label.clone(),
            rows: g.rows.clone(),
            explicit_empty: g.explicit_empty,
        })
        .collect();
    CardsView {
        card_size: clamp_card_size(view.layout.card_size),
        image_fit: view.layout.image_fit.unwrap_or(ImageFit::Cover),
        aspect_ratio: aspect(view.layout.image_aspect_ratio),
        cards,
        groups,
        notice: result.notice.clone(),
    }
}

/// Build the list view model.
pub fn list_view(result: &BaseResult, doc: &BaseDoc, view: &BaseView) -> ListView {
    let _ = doc;
    let separator = view
        .layout
        .separator
        .clone()
        .unwrap_or_else(|| ", ".to_string());
    let indent = view.layout.indent_properties.unwrap_or(false);
    let items: Vec<ListItemModel> = result
        .rows
        .iter()
        .map(|row| {
            let (title_cell, title, fields, _) = title_and_fields(result, view, row);
            let field_texts: Vec<String> = fields.iter().map(|f| f.cell.text.clone()).collect();
            let line = if indent || field_texts.is_empty() {
                title.clone()
            } else {
                format!("{title}{separator}{}", field_texts.join(&separator))
            };
            ListItemModel {
                path: row.path.clone(),
                title,
                title_cell,
                fields,
                line,
            }
        })
        .collect();
    let groups: Vec<GroupModel> = result
        .groups
        .iter()
        .map(|g| GroupModel {
            key: g.key.clone(),
            label: g.label.clone(),
            rows: g.rows.clone(),
            explicit_empty: g.explicit_empty,
        })
        .collect();
    ListView {
        markers: view.layout.markers.unwrap_or(ListMarkers::Bullets),
        indent_properties: indent,
        separator,
        items,
        groups,
        notice: result.notice.clone(),
    }
}

/// Build the kanban view model.
pub fn kanban_view(result: &BaseResult, doc: &BaseDoc, view: &BaseView) -> KanbanView {
    let _ = doc;
    let (move_kind, move_blocked) = match &view.group_by {
        Some(g) => kanban_move_for(&g.property),
        None => (
            KanbanMove::Disabled,
            Some("Choose a `groupBy` property to enable kanban columns".to_string()),
        ),
    };
    let movable = !matches!(move_kind, KanbanMove::Disabled);
    let can_create = movable;
    let make_card = |row: &ResultRow| -> CardModel {
        let (title_cell, title, fields, _) = title_and_fields(result, view, row);
        let (cover, color) = cover_for(result, view, row);
        CardModel {
            path: row.path.clone(),
            title,
            title_cell,
            fields,
            cover,
            color,
        }
    };
    let mut columns = Vec::new();
    if result.grouped {
        for g in &result.groups {
            let cards: Vec<CardModel> = g
                .rows
                .iter()
                .filter_map(|&ri| result.rows.get(ri))
                .map(&make_card)
                .collect();
            columns.push(KanbanColumnModel {
                key: g.key.clone(),
                label: g.label.clone(),
                cards,
                movable,
                can_create_note: can_create,
            });
        }
    } else if result.rows.is_empty() {
        // No grouping and no rows: leave the board empty.
    } else {
        columns.push(KanbanColumnModel {
            key: None,
            label: "All".to_string(),
            cards: result.rows.iter().map(make_card).collect(),
            movable: false,
            can_create_note: false,
        });
    }
    KanbanView {
        column_width: clamp_column_width(view.layout.column_width),
        image_fit: view.layout.image_fit.unwrap_or(ImageFit::Cover),
        aspect_ratio: aspect(view.layout.image_aspect_ratio),
        columns,
        group_by: view.group_by.as_ref().map(|g| g.property.clone()),
        move_kind,
        move_blocked,
        notice: result.notice.clone(),
    }
}

/// Build the appropriate pure surface for a result and its view.
pub fn build_surface(result: &BaseResult, doc: &BaseDoc, view: &BaseView) -> ViewSurface {
    if !result.supported || result.fatal {
        return ViewSurface::Unsupported {
            view_type: result.view_type.as_str().to_string(),
            reason: result
                .unsupported_reason
                .clone()
                .or_else(|| result.status_message())
                .unwrap_or_else(|| "This view could not be evaluated".to_string()),
            view_name: result.view_name.clone(),
        };
    }
    match &view.view_type {
        ViewType::Table => ViewSurface::Table(table_view(result, doc, view)),
        ViewType::Cards => ViewSurface::Cards(cards_view(result, doc, view)),
        ViewType::List => ViewSurface::List(list_view(result, doc, view)),
        ViewType::Kanban => ViewSurface::Kanban(kanban_view(result, doc, view)),
        ViewType::Map | ViewType::Unknown(_) => ViewSurface::Unsupported {
            view_type: view.view_type.as_str().to_string(),
            reason: result
                .unsupported_reason
                .clone()
                .unwrap_or_else(|| "Unsupported view type".to_string()),
            view_name: result.view_name.clone(),
        },
    }
}

/// Layout options for a view, for tests and settings UIs.
pub fn layout_of(view: &BaseView) -> &ViewLayout {
    &view.layout
}

/// Resolve a local image path to a source string if it is safely inside the vault (no traversal);
/// external URLs are returned as remote. Used by the UI before handing a cover to the thumbnail
/// cache.
pub fn safe_image_source(source: &str) -> Option<ImageSource> {
    let s = source.trim();
    if s.is_empty() {
        return None;
    }
    // Any URI scheme is rejected except http/https (remote) or a vault-relative path with no
    // scheme. Windows drive letters (`C:/...`) and `javascript:`, `data:`, `file:` all hit this.
    if let Some(colon) = s.find(':') {
        let scheme = &s[..colon];
        if !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            let lower = scheme.to_ascii_lowercase();
            if lower == "http" || lower == "https" {
                if s[lower.len()..].starts_with("://") {
                    return Some(ImageSource::Remote(s.to_string()));
                }
                return None;
            }
            return None;
        }
    }
    if s.starts_with('/')
        || s.starts_with('\\')
        || s.contains('\\')
        || s.contains('\0')
        || s.split('/').any(|component| component == "..")
    {
        return None;
    }
    Some(ImageSource::Local(s.to_string()))
}

/// Classification of an image source for rendering (local thumbnails only; remote is not fetched).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageSource {
    /// A vault-relative local path.
    Local(String),
    /// A remote URL (never fetched offline).
    Remote(String),
}
