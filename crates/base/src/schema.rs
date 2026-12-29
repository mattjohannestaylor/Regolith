//! Typed `.base` schema with source spans and diagnostics.
//!
//! [`parse_base_doc`] turns source text into a [`BaseDoc`]: filters, formulas, properties, summaries
//! and views plus the original YAML tree (for minimal edits). Unknown top-level keys, unknown
//! view fields and layout extras are retained and never rewritten. Semantic problems are reported
//! as [`Diagnostic`] values with 1-based line/column and byte spans; a syntactically invalid YAML
//! document sets [`BaseDoc::fatal`] and leaves the source editable.

use crate::yaml::{SourceMap, Span, YamlEntry, YamlKind, YamlNode, parse_yaml, scalar_style};

/// Severity of a schema or evaluation diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The document or view cannot be evaluated as written; source remains editable.
    Error,
    /// The document is usable but a field was ignored, defaulted or suspicious.
    Warning,
}

/// A problem with a source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Error or warning.
    pub severity: Severity,
    /// Source line, from 1.
    pub line: u32,
    /// Source column, from 1.
    pub col: u32,
    /// Byte span in the source.
    pub span: Span,
    /// Human-readable message.
    pub message: String,
}

impl Diagnostic {
    /// An error at `offset`.
    pub fn error(source: &str, span: Span, message: impl Into<String>) -> Diagnostic {
        let map = SourceMap::new(source);
        let lc = map.line_col(span.start);
        Diagnostic {
            severity: Severity::Error,
            line: lc.line,
            col: lc.col,
            span,
            message: message.into(),
        }
    }

    /// A warning at `offset`.
    pub fn warning(source: &str, span: Span, message: impl Into<String>) -> Diagnostic {
        let map = SourceMap::new(source);
        let lc = map.line_col(span.start);
        Diagnostic {
            severity: Severity::Warning,
            line: lc.line,
            col: lc.col,
            span,
            message: message.into(),
        }
    }

    /// Whether this is an error.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// One of the boolean filter groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    /// All conditions true (`and`).
    And,
    /// Any condition true (`or`).
    Or,
    /// None of the conditions true (`not`, i.e. `!(A || B)`).
    Not,
}

impl FilterOp {
    /// The YAML key.
    pub fn as_str(self) -> &'static str {
        match self {
            FilterOp::And => "and",
            FilterOp::Or => "or",
            FilterOp::Not => "not",
        }
    }
}

/// A parsed filter tree. String leaves keep the exact expression bytes.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterNode {
    /// One filter expression string.
    Expr {
        /// The expression text without YAML quotes.
        expr: String,
        /// Byte span of the string node in the source, quotes included.
        span: Span,
        /// The scalar's raw span (same as `span` for current files, kept for anchors).
        raw_span: Span,
    },
    /// A group of filters under `and`, `or` or `not`.
    Group {
        /// The group operator.
        op: FilterOp,
        /// The child filters in order.
        items: Vec<FilterNode>,
        /// Whole group span.
        span: Span,
    },
}

impl FilterNode {
    /// The node's source span.
    pub fn span(&self) -> Span {
        match self {
            FilterNode::Expr { span, .. } | FilterNode::Group { span, .. } => *span,
        }
    }

    /// Number of expression leaves.
    pub fn leaf_count(&self) -> usize {
        match self {
            FilterNode::Expr { .. } => 1,
            FilterNode::Group { items, .. } => items.iter().map(FilterNode::leaf_count).sum(),
        }
    }
}

/// A formula definition.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaDef {
    /// Formula name as written.
    pub name: String,
    /// Expression text.
    pub expr: String,
    /// Span of the expression scalar (quotes included).
    pub expr_span: Span,
    /// Span of the formula name key.
    pub key_span: Span,
    /// Span from the key through the value.
    pub entry_span: Span,
}

/// A custom summary definition.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryDef {
    /// Summary name as written.
    pub name: String,
    /// Expression text (receives `values`).
    pub expr: String,
    /// Span of the expression scalar.
    pub expr_span: Span,
    /// Span of the summary name key.
    pub key_span: Span,
    /// Span from the key through the value.
    pub entry_span: Span,
}

/// Per-property configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyConfig {
    /// Canonical property id (`note.x`, `file.x` or `formula.x`).
    pub id: String,
    /// The key as written in the file (which may be the bare form).
    pub raw_key: String,
    /// Display name, when non-empty.
    pub display_name: Option<String>,
    /// Span of the `displayName` scalar, when present.
    pub display_name_span: Option<Span>,
    /// Span of the property key.
    pub key_span: Span,
    /// Span of the property configuration mapping.
    pub value_span: Span,
    /// Span of the whole entry.
    pub entry_span: Span,
    /// Unknown per-property keys kept untouched.
    pub extra_keys: Vec<String>,
}

/// Sorting direction for `sort` and `groupBy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Ascending.
    Asc,
    /// Descending.
    Desc,
}

impl Direction {
    /// Parse the canonical uppercase spelling. Anything else is not a direction.
    pub fn parse(s: &str) -> Option<Direction> {
        match s {
            "ASC" => Some(Direction::Asc),
            "DESC" => Some(Direction::Desc),
            _ => None,
        }
    }

    /// Canonical spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        }
    }
}

/// One sort key.
#[derive(Clone, Debug, PartialEq)]
pub struct SortSpec {
    /// Property id as written.
    pub property: String,
    /// Direction.
    pub direction: Direction,
    /// Span of the entry.
    pub span: Span,
    /// Span of the property scalar if known.
    pub property_span: Option<Span>,
    /// Span of the direction scalar if known.
    pub direction_span: Option<Span>,
}

/// `groupBy` configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSpec {
    /// Property id as written.
    pub property: String,
    /// Group direction.
    pub direction: Direction,
    /// Span of the groupBy mapping.
    pub span: Span,
}

/// One value in `groupOrder`. Scalars only; non-scalar entries are diagnosed and skipped.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupOrderValue {
    /// The no-value group.
    Null,
    /// A boolean group.
    Bool(bool),
    /// A numeric group.
    Number(f64),
    /// A text group.
    String(String),
}

/// One `summaries` entry of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryRef {
    /// Property id whose values are summarized.
    pub property: String,
    /// Built-in summary name or a custom summary defined in top-level `summaries`.
    pub summary: String,
    /// Span of the summary binding entry.
    pub span: Span,
}

/// View layout kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewType {
    /// Table layout.
    Table,
    /// Cards grid.
    Cards,
    /// Bulleted/numbered list.
    List,
    /// Kanban board.
    Kanban,
    /// The community Maps layout (preserved, shown unsupported).
    Map,
    /// Any custom plugin layout, preserved and shown unsupported.
    Unknown(String),
}

impl ViewType {
    /// Parse a view `type` string.
    pub fn parse(s: &str) -> ViewType {
        match s.to_ascii_lowercase().as_str() {
            "table" => ViewType::Table,
            "cards" => ViewType::Cards,
            "list" => ViewType::List,
            "kanban" => ViewType::Kanban,
            "map" => ViewType::Map,
            _ => ViewType::Unknown(s.to_string()),
        }
    }

    /// The canonical type spelling, or the original for unknown types.
    pub fn as_str(&self) -> &str {
        match self {
            ViewType::Table => "table",
            ViewType::Cards => "cards",
            ViewType::List => "list",
            ViewType::Kanban => "kanban",
            ViewType::Map => "map",
            ViewType::Unknown(s) => s,
        }
    }

    /// Whether Regolith can render this layout.
    pub fn is_supported(&self) -> bool {
        matches!(
            self,
            ViewType::Table | ViewType::Cards | ViewType::List | ViewType::Kanban
        )
    }
}

/// Table row height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHeight {
    /// Compact rows (default when absent).
    Short,
    /// Medium rows.
    Medium,
    /// Tall rows.
    Tall,
    /// Extra tall rows.
    Extra,
}

impl RowHeight {
    /// Read a row-height spelling, including plausible aliases.
    pub fn parse(s: &str) -> Option<RowHeight> {
        match s.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
            "short" => Some(RowHeight::Short),
            "medium" => Some(RowHeight::Medium),
            "tall" => Some(RowHeight::Tall),
            "extra" | "extratall" => Some(RowHeight::Extra),
            _ => None,
        }
    }

    /// The spelling written by the editor.
    pub fn as_str(self) -> &'static str {
        match self {
            RowHeight::Short => "short",
            RowHeight::Medium => "medium",
            RowHeight::Tall => "tall",
            RowHeight::Extra => "extra",
        }
    }
}

/// Image fit in cards and kanban.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    /// Crop to fill (default).
    Cover,
    /// Fit inside.
    Contain,
}

impl ImageFit {
    /// Parse a fit value.
    pub fn parse(s: &str) -> Option<ImageFit> {
        match s.to_ascii_lowercase().as_str() {
            "cover" => Some(ImageFit::Cover),
            "contain" => Some(ImageFit::Contain),
            _ => None,
        }
    }

    /// Canonical spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            ImageFit::Cover => "cover",
            ImageFit::Contain => "contain",
        }
    }
}

/// List marker style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListMarkers {
    /// Bullets (`markers: bullets`; read aliases `bullet`).
    Bullets,
    /// Numbers (`markers: numbers`; read aliases `number`).
    Numbers,
    /// No marker (`markers: none`).
    None,
}

impl ListMarkers {
    /// Read both the documented and the plausible spellings; write canonical `bullets`/`numbers`.
    pub fn parse(s: &str) -> Option<ListMarkers> {
        match s.to_ascii_lowercase().as_str() {
            "bullets" | "bullet" | "unordered" => Some(ListMarkers::Bullets),
            "numbers" | "number" | "numbered" | "ordered" => Some(ListMarkers::Numbers),
            "none" | "plain" | "unmarked" => Some(ListMarkers::None),
            _ => None,
        }
    }

    /// Canonical spelling written by the editor.
    pub fn as_str(self) -> &'static str {
        match self {
            ListMarkers::Bullets => "bullets",
            ListMarkers::Numbers => "numbers",
            ListMarkers::None => "none",
        }
    }
}

/// Parsed layout options. Unknown keys remain in the raw view and are not touched by edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewLayout {
    /// Table row height.
    pub row_height: Option<RowHeight>,
    /// Table column widths (property id to pixels), in file order.
    pub column_size: Vec<(String, f64)>,
    /// Cards card size in pixels (default 200, clamped to 50..=800 by the view model).
    pub card_size: Option<f64>,
    /// Property id used for the cover image.
    pub image: Option<String>,
    /// Cover fit.
    pub image_fit: Option<ImageFit>,
    /// Cover aspect ratio (default 1.0).
    pub image_aspect_ratio: Option<f64>,
    /// Kanban column width in pixels (default 280, clamped to 200..=500 by the view model).
    pub column_width: Option<f64>,
    /// List marker style.
    pub markers: Option<ListMarkers>,
    /// List indented properties.
    pub indent_properties: Option<bool>,
    /// List property separator (default `, `).
    pub separator: Option<String>,
    /// Keys consumed as layout options.
    pub known_keys: Vec<String>,
}

/// One key in a view mapping with spans, for minimal layout edits.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewKeySpan {
    /// Key name.
    pub key: String,
    /// Span of the key token.
    pub key_span: Span,
    /// Span of the value.
    pub value_span: Span,
}

/// One view of a base document.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseView {
    /// Zero-based index in the file (or 0 for the synthesized default view).
    pub index: usize,
    /// Layout type.
    pub view_type: ViewType,
    /// The `type` string as written, if present.
    pub raw_type: Option<String>,
    /// Span of the `type` value.
    pub type_span: Option<Span>,
    /// View name (default `View`).
    pub name: String,
    /// Span of the `name` value, if present.
    pub name_span: Option<Span>,
    /// View-level filter tree.
    pub filters: Option<FilterNode>,
    /// Span of the `filters` key/value.
    pub filters_span: Option<Span>,
    /// Visible property order.
    pub order: Vec<String>,
    /// Span of each `order` item.
    pub order_spans: Vec<Span>,
    /// Span of the `order` value.
    pub order_span: Option<Span>,
    /// Sort keys in order, invalid entries removed with diagnostics.
    pub sort: Vec<SortSpec>,
    /// Span of the `sort` value.
    pub sort_span: Option<Span>,
    /// Grouping configuration.
    pub group_by: Option<GroupSpec>,
    /// Explicit group order/visibility; an empty list shows no groups.
    pub group_order: Option<Vec<GroupOrderValue>>,
    /// Span of the `groupOrder` value.
    pub group_order_span: Option<Span>,
    /// Result limit.
    pub limit: Option<usize>,
    /// Span of the `limit` value.
    pub limit_span: Option<Span>,
    /// Property summaries.
    pub summaries: Vec<SummaryRef>,
    /// Span of the `summaries` value.
    pub summaries_span: Option<Span>,
    /// Parsed layout options.
    pub layout: ViewLayout,
    /// Span of the view mapping in the source.
    pub entry_span: Span,
    /// All keys of the view mapping with their spans (including unknown keys).
    pub key_spans: Vec<ViewKeySpan>,
    /// The raw view node (for edits).
    pub raw: YamlNode,
}

impl BaseView {
    /// Whether this view has a key as written in the file.
    pub fn has_key(&self, key: &str) -> bool {
        self.key_spans.iter().any(|k| k.key == key)
    }

    /// Display name of `property` given document property configs.
    pub fn display_name(&self, doc: &BaseDoc, property: &str) -> String {
        doc.property_display_name(property)
    }
}

/// An unknown top-level key, kept untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct UnknownKey {
    /// Key name.
    pub key: String,
    /// Span of the key token.
    pub key_span: Span,
    /// Span of the value.
    pub value_span: Span,
}

/// The parsed `.base` document.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseDoc {
    /// Length of the source in bytes.
    pub source_len: usize,
    /// Content fingerprint of the source, used to refuse stale documents.
    pub source_hash: u64,
    /// Whether a UTF-8 BOM precedes the document.
    pub bom: bool,
    /// The parsed YAML tree, retained for span edits.
    pub raw_root: Option<YamlNode>,
    /// The parsed YAML root span, when present.
    pub root_span: Option<Span>,
    /// Global filter.
    pub filters: Option<FilterNode>,
    /// Formulas in file order.
    pub formulas: Vec<FormulaDef>,
    /// Top-level custom summaries in file order.
    pub summaries: Vec<SummaryDef>,
    /// Property configurations in file order.
    pub properties: Vec<PropertyConfig>,
    /// Views in file order; a document without views carries one synthesized table view.
    pub views: Vec<BaseView>,
    /// Unknown top-level keys.
    pub unknown_top: Vec<UnknownKey>,
    /// All diagnostics from parsing and validation.
    pub diagnostics: Vec<Diagnostic>,
    /// True when the YAML is syntactically invalid or the root is not a mapping; evaluation must
    /// not run and the source stays editable.
    pub fatal: bool,
    /// True when the default view was synthesized because no view was written.
    pub synthesized_views: bool,
}

impl BaseDoc {
    /// Whether any diagnostic is an error.
    pub fn has_errors(&self) -> bool {
        self.fatal || self.diagnostics.iter().any(Diagnostic::is_error)
    }

    /// Find a view by name, case-insensitively, choosing the first match.
    pub fn view_by_name(&self, name: &str) -> Option<&BaseView> {
        self.views
            .iter()
            .find(|v| v.name.eq_ignore_ascii_case(name))
    }

    /// Whether multiple views share `name` case-insensitively (embed chooses the first and logs).
    pub fn view_name_is_ambiguous(&self, name: &str) -> bool {
        self.views
            .iter()
            .filter(|v| v.name.eq_ignore_ascii_case(name))
            .count()
            > 1
    }

    /// The first view, or `None` for an unparsable document.
    pub fn default_view(&self) -> Option<&BaseView> {
        self.views.first()
    }

    /// Formula definition by name.
    pub fn formula(&self, name: &str) -> Option<&FormulaDef> {
        self.formulas.iter().find(|f| f.name == name)
    }

    /// Custom summary expression by name.
    pub fn summary(&self, name: &str) -> Option<&SummaryDef> {
        self.summaries.iter().find(|s| s.name == name)
    }

    /// Display name for a property id, falling back to a readable default.
    pub fn property_display_name(&self, property: &str) -> String {
        let canonical = canonical_property_id(property);
        if let Some(cfg) = self
            .properties
            .iter()
            .find(|p| p.id == canonical || p.raw_key == property)
            && let Some(name) = &cfg.display_name
            && !name.is_empty()
        {
            return name.clone();
        }
        match parse_property_id(property) {
            PropertyRef {
                root: PropertyRoot::File,
                key,
            } => key.to_string(),
            PropertyRef {
                root: PropertyRoot::Formula,
                key,
            } => key.to_string(),
            PropertyRef {
                root: PropertyRoot::Note,
                key,
            } => key.to_string(),
        }
    }

    /// Add a diagnostic from a span.
    pub fn push_error(&mut self, source: &str, span: Span, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(source, span, message));
    }

    /// Add a warning from a span.
    pub fn push_warning(&mut self, source: &str, span: Span, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::warning(source, span, message));
    }
}

/// The namespace of a property id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyRoot {
    /// `note.<key>` (frontmatter of a Markdown note).
    Note,
    /// `file.<name>`.
    File,
    /// `formula.<name>`.
    Formula,
}

/// A property reference split into its namespace and key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyRef<'a> {
    /// Namespace.
    pub root: PropertyRoot,
    /// The key inside the namespace (may contain dots).
    pub key: &'a str,
}

/// Canonical property id: bare note keys become `note.<key>`; a key with an unknown prefix is
/// treated as a note property name containing that dot (`note.plugin.x`).
pub fn canonical_property_id(id: &str) -> String {
    if id.starts_with("note.") || id.starts_with("file.") || id.starts_with("formula.") {
        id.to_string()
    } else if id == "this" {
        "note.this".to_string()
    } else {
        format!("note.{id}")
    }
}

/// Split a property id into root and key. Bare names are note properties; `this.*` aliases the
/// file object (`this.file.x` is a file property, `this.x` is a note property of the context file).
pub fn parse_property_id(id: &str) -> PropertyRef<'_> {
    if let Some(rest) = id.strip_prefix("note.") {
        PropertyRef {
            root: PropertyRoot::Note,
            key: rest,
        }
    } else if let Some(rest) = id.strip_prefix("file.") {
        PropertyRef {
            root: PropertyRoot::File,
            key: rest,
        }
    } else if let Some(rest) = id.strip_prefix("formula.") {
        PropertyRef {
            root: PropertyRoot::Formula,
            key: rest,
        }
    } else {
        PropertyRef {
            root: PropertyRoot::Note,
            key: id,
        }
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Parse a base source into a typed document. Never fails and never panics.
pub fn parse_base_doc(source: &str) -> BaseDoc {
    let bom = source.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]);
    let mut doc = BaseDoc {
        source_len: source.len(),
        source_hash: fnv1a(source.as_bytes()),
        bom,
        raw_root: None,
        root_span: None,
        filters: None,
        formulas: Vec::new(),
        summaries: Vec::new(),
        properties: Vec::new(),
        views: Vec::new(),
        unknown_top: Vec::new(),
        diagnostics: Vec::new(),
        fatal: false,
        synthesized_views: false,
    };
    let root = match parse_yaml(source) {
        Ok(root) => root,
        Err(err) => {
            doc.diagnostics.push(Diagnostic {
                severity: Severity::Error,
                line: err.line,
                col: err.col,
                span: err.span,
                message: err.message,
            });
            doc.fatal = true;
            return doc;
        }
    };
    doc.root_span = Some(root.span);
    let Some(entries) = root.as_map() else {
        if root.is_null() {
            // Empty file: a default table view exists in memory, never written to disk.
            doc.raw_root = Some(root);
            synth_default_view(&mut doc, source);
            return doc;
        }
        let span = root.span;
        doc.diagnostics.push(Diagnostic::error(
            source,
            span,
            format!(
                "the top level of a base must be a mapping, not {}",
                root.kind_name()
            ),
        ));
        doc.fatal = true;
        doc.raw_root = Some(root);
        return doc;
    };

    // Parse each top-level section from the entry list.
    let mut has_views_key = false;
    for entry in entries {
        match entry.key.as_str() {
            "filters" => {
                doc.filters = parse_filter(&entry.value, source, &mut doc.diagnostics, "filters");
            }
            "formulas" => parse_named_exprs(
                &entry.value,
                source,
                &mut doc.diagnostics,
                "formula",
                &mut doc.formulas,
                &mut doc.summaries,
                false,
            ),
            "summaries" => parse_named_exprs(
                &entry.value,
                source,
                &mut doc.diagnostics,
                "summary",
                &mut doc.formulas,
                &mut doc.summaries,
                true,
            ),
            "properties" => parse_properties(&entry.value, source, &mut doc),
            "views" => {
                has_views_key = true;
                parse_views(&entry.value, source, &mut doc);
            }
            _ => {
                doc.unknown_top.push(UnknownKey {
                    key: entry.key.clone(),
                    key_span: entry.key_span,
                    value_span: entry.value.raw_span,
                });
            }
        }
    }
    if !has_views_key || doc.views.is_empty() {
        if !has_views_key {
            synth_default_view(&mut doc, source);
        } else if doc.views.is_empty() {
            // An explicitly empty views list still needs an in-memory view to show.
            synth_default_view(&mut doc, source);
        }
    }
    doc.raw_root = Some(root);
    doc
}

fn synth_default_view(doc: &mut BaseDoc, source: &str) {
    let span = Span::new(source.len(), source.len());
    let lc = SourceMap::new(source).line_col(source.len());
    let raw = YamlNode {
        kind: YamlKind::Mapping(Vec::new()),
        span,
        raw_span: span,
        line: lc.line,
        col: lc.col,
    };
    doc.views.push(BaseView {
        index: 0,
        view_type: ViewType::Table,
        raw_type: None,
        type_span: None,
        name: "View".to_string(),
        name_span: None,
        filters: None,
        filters_span: None,
        order: vec!["file.name".to_string()],
        order_spans: Vec::new(),
        order_span: None,
        sort: Vec::new(),
        sort_span: None,
        group_by: None,
        group_order: None,
        group_order_span: None,
        limit: None,
        limit_span: None,
        summaries: Vec::new(),
        summaries_span: None,
        layout: ViewLayout::default(),
        entry_span: span,
        key_spans: Vec::new(),
        raw,
    });
    doc.synthesized_views = true;
}

fn suggest<'a>(word: &str, options: &'a [&'a str]) -> Option<&'a str> {
    let mut best: Option<(&str, usize)> = None;
    for opt in options {
        let d = edit_distance(word, opt);
        if d <= 2 && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((opt, d));
        }
    }
    best.map(|(w, _)| w)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > 3 {
        return 3;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn parse_filter(
    node: &YamlNode,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<FilterNode> {
    match &node.kind {
        YamlKind::String(s) => Some(FilterNode::Expr {
            expr: s.clone(),
            span: node.span,
            raw_span: node.raw_span,
        }),
        YamlKind::Mapping(entries) => {
            if entries.is_empty() {
                diagnostics.push(Diagnostic::error(
                    source,
                    node.span,
                    format!("{context}: a filter group must have one of `and`, `or` or `not`"),
                ));
                return None;
            }
            if entries.len() > 1 {
                diagnostics.push(Diagnostic::error(
                    source,
                    node.span,
                    format!(
                        "{context}: a filter group must have exactly one key (`and`, `or` or `not`), found {}",
                        entries.len()
                    ),
                ));
                return None;
            }
            let entry = &entries[0];
            let op = match entry.key.as_str() {
                "and" => FilterOp::And,
                "or" => FilterOp::Or,
                "not" => FilterOp::Not,
                other => {
                    let hint = suggest(other, &["and", "or", "not"])
                        .map(|w| format!("; did you mean `{w}`?"))
                        .unwrap_or_default();
                    diagnostics.push(Diagnostic::error(
                        source,
                        entry.key_span,
                        format!("{context}: unknown filter operator `{other}`{hint}"),
                    ));
                    return None;
                }
            };
            let Some(items) = entry.value.as_seq() else {
                diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    format!(
                        "{context}: `{}` must be a list of filters, not {}",
                        entry.key,
                        entry.value.kind_name()
                    ),
                ));
                return None;
            };
            let mut out = Vec::new();
            for item in items {
                match &item.kind {
                    YamlKind::String(s) => out.push(FilterNode::Expr {
                        expr: s.clone(),
                        span: item.span,
                        raw_span: item.raw_span,
                    }),
                    YamlKind::Mapping(_) => {
                        if let Some(child) =
                            parse_filter(item, source, diagnostics, context)
                        {
                            out.push(child);
                        }
                    }
                    _ => diagnostics.push(Diagnostic::error(
                        source,
                        item.span,
                        format!(
                            "{context}: a filter item must be an expression string or a filter mapping, not {}",
                            item.kind_name()
                        ),
                    )),
                }
            }
            Some(FilterNode::Group {
                op,
                items: out,
                span: node.span,
            })
        }
        _ => {
            diagnostics.push(Diagnostic::error(
                source,
                node.span,
                format!(
                    "{context}: a filter must be an expression string or an `and`/`or`/`not` mapping, not {}",
                    node.kind_name()
                ),
            ));
            None
        }
    }
}

fn parse_named_exprs(
    node: &YamlNode,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
    what: &str,
    formulas: &mut Vec<FormulaDef>,
    summaries: &mut Vec<SummaryDef>,
    is_summary: bool,
) {
    if node.is_null() {
        return;
    }
    let Some(entries) = node.as_map() else {
        diagnostics.push(Diagnostic::error(
            source,
            node.span,
            format!(
                "`{what}s` must be a mapping of names to strings, not {}",
                node.kind_name()
            ),
        ));
        return;
    };
    for entry in entries {
        if entry.key.is_empty() {
            diagnostics.push(Diagnostic::error(
                source,
                entry.key_span,
                format!("a {what} name cannot be empty"),
            ));
            continue;
        }
        let expr = match &entry.value.kind {
            YamlKind::String(s) => s.clone(),
            _ => {
                diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    format!(
                        "{what} `{}` must be a string expression, not {}",
                        entry.key,
                        entry.value.kind_name()
                    ),
                ));
                continue;
            }
        };
        let entry_span = Span::new(entry.key_span.start, entry.value.raw_span.end);
        if is_summary {
            if summaries.iter().any(|s| s.name == entry.key) {
                diagnostics.push(Diagnostic::warning(
                    source,
                    entry.key_span,
                    format!(
                        "duplicate summary `{}`; the first definition is used",
                        entry.key
                    ),
                ));
                continue;
            }
            summaries.push(SummaryDef {
                name: entry.key.clone(),
                expr,
                expr_span: entry.value.span,
                key_span: entry.key_span,
                entry_span,
            });
        } else {
            if formulas.iter().any(|f| f.name == entry.key) {
                diagnostics.push(Diagnostic::warning(
                    source,
                    entry.key_span,
                    format!(
                        "duplicate formula `{}`; the first definition is used",
                        entry.key
                    ),
                ));
                continue;
            }
            formulas.push(FormulaDef {
                name: entry.key.clone(),
                expr,
                expr_span: entry.value.span,
                key_span: entry.key_span,
                entry_span,
            });
        }
    }
}

fn parse_properties(node: &YamlNode, source: &str, doc: &mut BaseDoc) {
    if node.is_null() {
        return;
    }
    let Some(entries) = node.as_map() else {
        doc.push_error(
            source,
            node.span,
            format!("`properties` must be a mapping, not {}", node.kind_name()),
        );
        return;
    };
    for entry in entries {
        let cfg_entries: &[YamlEntry] = match &entry.value.kind {
            YamlKind::Mapping(m) => m.as_slice(),
            YamlKind::Null => &[],
            _ => {
                doc.push_error(
                    source,
                    entry.value.span,
                    format!(
                        "property `{}` must be a mapping, not {}",
                        entry.key,
                        entry.value.kind_name()
                    ),
                );
                continue;
            }
        };
        let canonical = canonical_property_id(&entry.key);
        if doc.properties.iter().any(|p| p.id == canonical) {
            doc.push_warning(
                source,
                entry.key_span,
                format!(
                    "property `{}` is configured more than once; the first configuration is used",
                    entry.key
                ),
            );
            continue;
        }
        let mut display_name = None;
        let mut display_name_span = None;
        let mut extra_keys = Vec::new();
        for cfg in cfg_entries {
            if cfg.key == "displayName" {
                match &cfg.value.kind {
                    YamlKind::String(s) => {
                        if !s.is_empty() {
                            display_name = Some(s.clone());
                        }
                        display_name_span = Some(cfg.value.span);
                    }
                    YamlKind::Null => {
                        display_name_span = Some(cfg.value.span);
                    }
                    _ => {
                        doc.push_error(
                            source,
                            cfg.value.span,
                            format!(
                                "`displayName` for `{}` must be a string, not {}",
                                entry.key,
                                cfg.value.kind_name()
                            ),
                        );
                    }
                }
            } else {
                extra_keys.push(cfg.key.clone());
            }
        }
        doc.properties.push(PropertyConfig {
            id: canonical,
            raw_key: entry.key.clone(),
            display_name,
            display_name_span,
            key_span: entry.key_span,
            value_span: entry.value.span,
            entry_span: Span::new(entry.key_span.start, entry.value.raw_span.end),
            extra_keys,
        });
    }
}

fn parse_views(node: &YamlNode, source: &str, doc: &mut BaseDoc) {
    let Some(items) = node.as_seq() else {
        if node.is_null() {
            return;
        }
        doc.push_error(
            source,
            node.span,
            format!("`views` must be a list, not {}", node.kind_name()),
        );
        return;
    };
    for (index, item) in items.iter().enumerate() {
        let Some(entries) = item.as_map() else {
            doc.push_error(
                source,
                item.span,
                format!(
                    "view {} must be a mapping, not {}",
                    index + 1,
                    item.kind_name()
                ),
            );
            continue;
        };
        let view = parse_view(index, item, entries, source, &mut doc.diagnostics);
        if doc
            .views
            .iter()
            .any(|v| v.name.eq_ignore_ascii_case(&view.name))
        {
            doc.diagnostics.push(Diagnostic::warning(
                source,
                view.name_span.unwrap_or(item.span),
                format!(
                    "view name `{}` appears more than once; embeds select the first",
                    view.name
                ),
            ));
        }
        doc.views.push(view);
    }
}

fn entry_str(entry: &YamlEntry) -> Option<String> {
    match &entry.value.kind {
        YamlKind::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn parse_view(
    index: usize,
    node: &YamlNode,
    entries: &[YamlEntry],
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> BaseView {
    let mut view = BaseView {
        index,
        view_type: ViewType::Table,
        raw_type: None,
        type_span: None,
        name: "View".to_string(),
        name_span: None,
        filters: None,
        filters_span: None,
        order: Vec::new(),
        order_spans: Vec::new(),
        order_span: None,
        sort: Vec::new(),
        sort_span: None,
        group_by: None,
        group_order: None,
        group_order_span: None,
        limit: None,
        limit_span: None,
        summaries: Vec::new(),
        summaries_span: None,
        layout: ViewLayout::default(),
        entry_span: node.span,
        key_spans: entries
            .iter()
            .map(|e| ViewKeySpan {
                key: e.key.clone(),
                key_span: e.key_span,
                value_span: e.value.span,
            })
            .collect(),
        raw: node.clone(),
    };
    let mut saw_type = false;
    // Resolve `type` before any layout key so YAML key order never changes meaning.
    if let Some(type_entry) = entries.iter().find(|e| e.key == "type") {
        saw_type = true;
        match entry_str(type_entry) {
            Some(t) => {
                view.raw_type = Some(t.clone());
                view.type_span = Some(type_entry.value.span);
                view.view_type = ViewType::parse(&t);
            }
            None => diagnostics.push(Diagnostic::error(
                source,
                type_entry.value.span,
                format!(
                    "view `type` must be a string, not {}",
                    type_entry.value.kind_name()
                ),
            )),
        }
    }
    for entry in entries {
        match entry.key.as_str() {
            "type" => {}
            "name" => match entry_str(entry) {
                Some(n) => {
                    if !n.is_empty() {
                        view.name = n;
                    }
                    view.name_span = Some(entry.value.span);
                }
                None => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    format!(
                        "view `name` must be a string, not {}",
                        entry.value.kind_name()
                    ),
                )),
            },
            "filters" => {
                view.filters_span = Some(entry.value.span);
                view.filters = parse_filter(
                    &entry.value,
                    source,
                    diagnostics,
                    &format!("view `{}` filters", view.name),
                );
            }
            "order" => {
                view.order_span = Some(entry.value.span);
                match &entry.value.kind {
                    YamlKind::Sequence(items) => {
                        for item in items {
                            match &item.kind {
                                YamlKind::String(s) => {
                                    view.order.push(s.clone());
                                    view.order_spans.push(item.span);
                                }
                                _ => diagnostics.push(Diagnostic::error(
                                    source,
                                    item.span,
                                    format!(
                                        "view `order` items must be property ids (strings), not {}",
                                        item.kind_name()
                                    ),
                                )),
                            }
                        }
                    }
                    YamlKind::Null => {}
                    _ => diagnostics.push(Diagnostic::error(
                        source,
                        entry.value.span,
                        format!(
                            "view `order` must be a list of property ids, not {}",
                            entry.value.kind_name()
                        ),
                    )),
                }
            }
            "sort" => {
                view.sort_span = Some(entry.value.span);
                parse_sort(&entry.value, source, diagnostics, &mut view.sort);
            }
            "groupBy" => match &entry.value.kind {
                YamlKind::Mapping(group_entries) => {
                    let prop = group_entries
                        .iter()
                        .find(|e| e.key == "property")
                        .and_then(entry_str);
                    let dir = group_entries
                        .iter()
                        .find(|e| e.key == "direction")
                        .and_then(entry_str);
                    match prop {
                        Some(property) => {
                            let direction = match dir {
                                Some(d) => Direction::parse(&d).unwrap_or_else(|| {
                                    diagnostics.push(Diagnostic::warning(
                                        source,
                                        entry.value.span,
                                        format!(
                                            "invalid groupBy direction `{d}`; expected ASC or DESC; using ASC"
                                        ),
                                    ));
                                    Direction::Asc
                                }),
                                None => Direction::Asc,
                            };
                            view.group_by = Some(GroupSpec {
                                property,
                                direction,
                                span: entry.value.span,
                            });
                        }
                        None => diagnostics.push(Diagnostic::error(
                            source,
                            entry.value.span,
                            "`groupBy` needs a `property` string",
                        )),
                    }
                }
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    format!(
                        "`groupBy` must be a mapping, not {}",
                        entry.value.kind_name()
                    ),
                )),
            },
            "groupOrder" => {
                view.group_order_span = Some(entry.value.span);
                match &entry.value.kind {
                    YamlKind::Sequence(items) => {
                        let mut values = Vec::new();
                        for item in items {
                            match &item.kind {
                                YamlKind::Null => values.push(GroupOrderValue::Null),
                                YamlKind::Bool(b) => values.push(GroupOrderValue::Bool(*b)),
                                YamlKind::Integer(i) => {
                                    values.push(GroupOrderValue::Number(*i as f64))
                                }
                                YamlKind::Float(f) => values.push(GroupOrderValue::Number(*f)),
                                YamlKind::String(s) => {
                                    values.push(GroupOrderValue::String(s.clone()))
                                }
                                _ => diagnostics.push(Diagnostic::error(
                                    source,
                                    item.span,
                                    format!(
                                        "`groupOrder` entries must be scalar group values, not {}",
                                        item.kind_name()
                                    ),
                                )),
                            }
                        }
                        view.group_order = Some(values);
                    }
                    YamlKind::Null => {}
                    _ => diagnostics.push(Diagnostic::error(
                        source,
                        entry.value.span,
                        format!(
                            "`groupOrder` must be a list, not {}",
                            entry.value.kind_name()
                        ),
                    )),
                }
            }
            "limit" => match &entry.value.kind {
                YamlKind::Integer(n) if *n >= 0 => match usize::try_from(*n) {
                    Ok(v) => {
                        view.limit = Some(v);
                        view.limit_span = Some(entry.value.span);
                    }
                    Err(_) => diagnostics.push(Diagnostic::error(
                        source,
                        entry.value.span,
                        "`limit` is too large",
                    )),
                },
                YamlKind::Integer(_) => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    "`limit` cannot be negative",
                )),
                YamlKind::Float(_) => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    "`limit` must be a whole number",
                )),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    format!("`limit` must be a number, not {}", entry.value.kind_name()),
                )),
            },
            "summaries" => {
                view.summaries_span = Some(entry.value.span);
                match &entry.value.kind {
                    YamlKind::Mapping(sum_entries) => {
                        for se in sum_entries {
                            match entry_str(se) {
                                Some(name) => view.summaries.push(SummaryRef {
                                    property: se.key.clone(),
                                    summary: name,
                                    span: Span::new(se.key_span.start, se.value.raw_span.end),
                                }),
                                None => diagnostics.push(Diagnostic::error(
                                    source,
                                    se.value.span,
                                    format!(
                                        "summary for `{}` must be a string name, not {}",
                                        se.key,
                                        se.value.kind_name()
                                    ),
                                )),
                            }
                        }
                    }
                    YamlKind::Null => {}
                    _ => diagnostics.push(Diagnostic::error(
                        source,
                        entry.value.span,
                        format!(
                            "view `summaries` must be a mapping, not {}",
                            entry.value.kind_name()
                        ),
                    )),
                }
            }
            key => {
                parse_layout_key(key, entry, &mut view, source, diagnostics);
            }
        }
    }
    if !saw_type {
        diagnostics.push(Diagnostic::warning(
            source,
            node.span,
            format!("view `{}` has no `type`; using `table`", view.name),
        ));
    }
    view
}

fn parse_layout_key(
    key: &str,
    entry: &YamlEntry,
    view: &mut BaseView,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let vt = view.view_type.clone();
    let mut consumed = false;
    match (vt, key) {
        (ViewType::Table, "rowHeight") => {
            consumed = true;
            match entry_str(entry).and_then(|s| RowHeight::parse(&s).map(|r| (s, r))) {
                Some((_, r)) => view.layout.row_height = Some(r),
                None => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "unknown `rowHeight`; expected short, medium, tall or extra",
                )),
            }
        }
        (ViewType::Table, "columnSize") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::Mapping(cols) => {
                    let mut out = Vec::new();
                    for col in cols {
                        match &col.value.kind {
                            YamlKind::Integer(n) if *n >= 0 => {
                                out.push((col.key.clone(), *n as f64))
                            }
                            YamlKind::Float(n) if *n >= 0.0 => out.push((col.key.clone(), *n)),
                            _ => diagnostics.push(Diagnostic::warning(
                                source,
                                col.value.span,
                                format!(
                                    "column width for `{}` must be a non-negative number",
                                    col.key
                                ),
                            )),
                        }
                    }
                    view.layout.column_size = out;
                }
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::error(
                    source,
                    entry.value.span,
                    "`columnSize` must be a mapping of property ids to widths",
                )),
            }
        }
        (ViewType::Cards, "cardSize") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::Integer(n) => view.layout.card_size = Some(*n as f64),
                YamlKind::Float(n) if n.is_finite() => view.layout.card_size = Some(*n),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`cardSize` must be a number",
                )),
            }
        }
        (ViewType::Cards | ViewType::Kanban, "image") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::String(s) => view.layout.image = Some(s.clone()),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`image` must be a property id string",
                )),
            }
        }
        (ViewType::Cards | ViewType::Kanban, "imageFit") => {
            consumed = true;
            match entry_str(entry) {
                Some(s) => match ImageFit::parse(&s) {
                    Some(f) => view.layout.image_fit = Some(f),
                    None => diagnostics.push(Diagnostic::warning(
                        source,
                        entry.value.span,
                        "unknown `imageFit`; expected cover or contain",
                    )),
                },
                None if entry.value.is_null() => {}
                None => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`imageFit` must be a string",
                )),
            }
        }
        (ViewType::Cards | ViewType::Kanban, "imageAspectRatio") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::Integer(n) if *n > 0 => view.layout.image_aspect_ratio = Some(*n as f64),
                YamlKind::Float(n) if *n > 0.0 => view.layout.image_aspect_ratio = Some(*n),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`imageAspectRatio` must be a positive number",
                )),
            }
        }
        (ViewType::Kanban, "columnWidth") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::Integer(n) if *n > 0 => view.layout.column_width = Some(*n as f64),
                YamlKind::Float(n) if *n > 0.0 => view.layout.column_width = Some(*n),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`columnWidth` must be a positive number",
                )),
            }
        }
        (ViewType::List, "markers") => {
            consumed = true;
            match entry_str(entry) {
                Some(s) => match ListMarkers::parse(&s) {
                    Some(m) => view.layout.markers = Some(m),
                    None => diagnostics.push(Diagnostic::warning(
                        source,
                        entry.value.span,
                        "unknown list `markers`; expected bullets, numbers or none",
                    )),
                },
                None if entry.value.is_null() => {}
                None => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "list `markers` must be a string",
                )),
            }
        }
        (ViewType::List, "indentProperties") => {
            consumed = true;
            match entry.value.as_bool() {
                Some(b) => view.layout.indent_properties = Some(b),
                None if entry.value.is_null() => {}
                None => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "`indentProperties` must be true or false",
                )),
            }
        }
        (ViewType::List, "separator") => {
            consumed = true;
            match &entry.value.kind {
                YamlKind::String(s) => view.layout.separator = Some(s.clone()),
                YamlKind::Null => {}
                _ => diagnostics.push(Diagnostic::warning(
                    source,
                    entry.value.span,
                    "list `separator` must be a string",
                )),
            }
        }
        _ => {}
    }
    if consumed {
        view.layout.known_keys.push(key.to_string());
    }
}

fn parse_sort(
    node: &YamlNode,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut Vec<SortSpec>,
) {
    match &node.kind {
        YamlKind::Sequence(items) => {
            for item in items {
                // Invalid entries are ignored with a diagnostic, matching Obsidian's tolerance of
                // stale sort entries.
                let Some(entries) = item.as_map() else {
                    diagnostics.push(Diagnostic::warning(
                        source,
                        item.span,
                        "ignoring sort entry that is not a mapping",
                    ));
                    continue;
                };
                let prop_entry = entries.iter().find(|e| e.key == "property");
                let dir_entry = entries.iter().find(|e| e.key == "direction");
                let property = prop_entry.and_then(entry_str);
                let direction = dir_entry.and_then(entry_str);
                let Some(property) = property else {
                    diagnostics.push(Diagnostic::warning(
                        source,
                        item.span,
                        "ignoring sort entry without a string `property`",
                    ));
                    continue;
                };
                let Some(direction) = direction.and_then(|d| {
                    let parsed = Direction::parse(&d);
                    if parsed.is_none() {
                        diagnostics.push(Diagnostic::warning(
                            source,
                            dir_entry.map_or(item.span, |e| e.value.span),
                            format!("ignoring sort entry with invalid direction `{d}`; expected ASC or DESC"),
                        ));
                    }
                    parsed
                }) else {
                    if dir_entry.and_then(entry_str).is_none() {
                        diagnostics.push(Diagnostic::warning(
                            source,
                            item.span,
                            "ignoring sort entry without a direction",
                        ));
                    }
                    continue;
                };
                out.push(SortSpec {
                    property,
                    direction,
                    span: Span::new(item.span.start, item.span.end),
                    property_span: prop_entry.map(|e| e.value.span),
                    direction_span: dir_entry.map(|e| e.value.span),
                });
            }
        }
        YamlKind::Null => {}
        _ => diagnostics.push(Diagnostic::error(
            source,
            node.span,
            format!("`sort` must be a list, not {}", node.kind_name()),
        )),
    }
}

/// Serialize a scalar for the emitter (used by tests and the edit module).
pub fn yaml_scalar_for(value: &str, source: &str, span: Span) -> String {
    crate::yaml::emit_scalar(value, scalar_style(source, span))
}
