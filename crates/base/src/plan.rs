//! Evaluation orchestration: filters, properties, formulas, sort, group, limit, summaries.
//!
//! [`evaluate_source`] is the one-call entry point; [`evaluate_prepared`] is the reusable form
//! when an editor caches the parsed document and compiled formulas. Both produce a deterministic
//! [`BaseResult`] with rows, columns, groups, summaries, counts, diagnostics and a cache key.
//!
//! Pipeline (ticket §5.3): parse/validate → compile global and view filters/formulas → snapshot
//! data → evaluate filters (short-circuiting, budgeted) → compute needed properties per row →
//! sort → group (`groupOrder` visibility/order and empty groups) → limit (total displayed rows
//! across groups) → summaries over visible rows (overall and per group) → view model.

use std::collections::{BTreeMap, BTreeSet};

use crate::data::{BaseData, BaseSnapshot};
use crate::eval::{EvalContext, EvalError, Evaluator, RowEvaluator};
use crate::formula::{CompiledDoc, compile_doc};
use crate::schema::Diagnostic;
use crate::schema::{
    BaseDoc, BaseView, Direction, FilterNode, FilterOp, GroupOrderValue, PropertyRoot, Severity,
    ViewType, canonical_property_id, parse_base_doc, parse_property_id,
};
use crate::value::{
    LinkValue, Value, compare_values, display_text, is_empty, js_number_to_string, loose_eq,
    parse_date, strict_eq, truthy,
};
use crate::yaml::Span;

/// Options selecting what to evaluate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvaluateOptions {
    /// View name to select (case-insensitive; first match). `None` selects the first view.
    pub view: Option<String>,
    /// Optional search text over displayed cell values (diacritic- and case-insensitive).
    pub search: Option<String>,
}

/// The cache-key inputs of a [`BaseResult`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultCacheKey {
    /// Source hash of the `.base` document.
    pub source_hash: u64,
    /// Data/index version the snapshot came from.
    pub index_version: u64,
    /// Selected view index.
    pub view_index: usize,
    /// Selected view name.
    pub view_name: String,
    /// `this` file path.
    pub this_path: Option<String>,
    /// Clock instant used by `now()`/`today()`.
    pub now_ms: i64,
    /// UTC offset used for dates.
    pub offset_secs: i32,
    /// Random seed for `random()`.
    pub random_seed: u64,
}

/// A cell value or a cell-level error (formula/expression error). Errors never blank other rows.
#[derive(Clone, Debug)]
pub struct Cell {
    /// Evaluated value (often `Null` when there is an error).
    pub value: Value,
    /// Error text, when evaluation failed.
    pub error: Option<String>,
}

impl Cell {
    /// A successful cell.
    pub fn ok(value: Value) -> Cell {
        Cell { value, error: None }
    }

    /// A failed cell.
    pub fn error(message: impl Into<String>) -> Cell {
        Cell {
            value: Value::Null,
            error: Some(message.into()),
        }
    }

    /// Whether this cell is an error.
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }

    /// Cell text for display/CSV/search; errors are shown as `Error: ...`.
    pub fn display(&self) -> String {
        match &self.error {
            Some(e) => format!("Error: {e}"),
            None => display_text(&self.value),
        }
    }
}

impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        self.error == other.error && self.value == other.value
    }
}

/// One evaluated column of a view.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultColumn {
    /// Property id as written (`order` entry).
    pub id: String,
    /// Canonical key used for lookups in [`ResultRow::values`].
    pub key: String,
    /// Display title (from `properties.<id>.displayName` or a default).
    pub title: String,
    /// Property namespace.
    pub root: PropertyRoot,
    /// Whether the cell is read-only (formula and file properties are not editable in place).
    pub read_only: bool,
}

/// One visible row of a result.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultRow {
    /// Vault path of the row file.
    pub path: String,
    /// Cells matching [`BaseResult::columns`], in column order.
    pub cells: Vec<Cell>,
    /// Every evaluated property needed by columns, sort, grouping and summaries.
    pub values: BTreeMap<String, Cell>,
}

impl ResultRow {
    /// Cell for a property id (bare ids resolve as note properties).
    pub fn value(&self, property: &str) -> Option<&Cell> {
        self.values.get(&value_key(property))
    }
}

/// One group of a grouped result. `rows` indexes [`BaseResult::rows`].
#[derive(Clone, Debug, PartialEq)]
pub struct GroupResult {
    /// Typed group key, or `None` for the no-value (`None`) group.
    pub key: Option<Value>,
    /// Header label: `None` for the no-value group, otherwise the display text.
    pub label: String,
    /// Indices into [`BaseResult::rows`], in display order.
    pub rows: Vec<usize>,
    /// Summaries over this group's visible rows.
    pub summaries: Vec<SummaryResult>,
    /// Whether this group exists only because `groupOrder` listed it and has no rows.
    pub explicit_empty: bool,
}

/// One computed summary value.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryResult {
    /// Property id as written in the view's `summaries` map.
    pub property: String,
    /// Summary name (built-in or custom).
    pub summary: String,
    /// Value or error.
    pub cell: Cell,
}

/// The result of evaluating one view.
#[derive(Clone, Debug)]
pub struct BaseResult {
    /// Zero-based index of the selected view (or 0 when synthesized).
    pub view_index: usize,
    /// Selected view name.
    pub view_name: String,
    /// Selected layout type.
    pub view_type: ViewType,
    /// Whether the layout is supported (`Map`/unknown custom types are not).
    pub supported: bool,
    /// Explanation when the layout is unsupported.
    pub unsupported_reason: Option<String>,
    /// True when the document could not be parsed or evaluated at all.
    pub fatal: bool,
    /// Columns in `order` order (empty when unsupported/fatal).
    pub columns: Vec<ResultColumn>,
    /// Visible rows after filters, grouping visibility, sorting and limit.
    pub rows: Vec<ResultRow>,
    /// Groups when `groupBy` is set; empty for ungrouped views.
    pub groups: Vec<GroupResult>,
    /// Whether the view is grouped.
    pub grouped: bool,
    /// Overall summaries over visible rows.
    pub summaries: Vec<SummaryResult>,
    /// Number of rows matching filters before grouping visibility, search or limit (the rows
    /// scanned before a row-cap truncation when `partial` is set by the cap).
    pub total_matched: usize,
    /// Number of rows shown (`rows.len()`).
    pub visible_count: usize,
    /// The view's limit, if any.
    pub limit: Option<usize>,
    /// Limit/search/group visibility notice for the UI ("Showing N of M matches").
    pub notice: Option<String>,
    /// Document, formula and evaluation diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// True when a budget, cancellation or row cap produced partial results.
    pub partial: bool,
    /// Cache-key inputs.
    pub cache_key: ResultCacheKey,
}

impl BaseResult {
    /// Whether any diagnostic is an error.
    pub fn has_errors(&self) -> bool {
        self.fatal
            || self
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
    }

    /// Display the first fatal/unsupported message, if any.
    pub fn status_message(&self) -> Option<String> {
        if let Some(reason) = &self.unsupported_reason {
            return Some(reason.clone());
        }
        self.diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .map(|d| d.message.clone())
    }
}

fn source_hash(source: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in source.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Property key for the per-row values map: canonical for note/file/formula ids, unchanged for
/// `this.*`.
pub fn value_key(property: &str) -> String {
    let t = property.trim();
    if t == "this" || t.starts_with("this.") {
        t.to_string()
    } else {
        canonical_property_id(t)
    }
}

fn diacritic_fold(s: &str) -> String {
    let lowered = s.to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    for c in lowered.chars() {
        let code = c as u32;
        if (0x0300..=0x036F).contains(&code)
            || (0x0483..=0x0489).contains(&code)
            || (0x0591..=0x05C7).contains(&code)
            || (0x0610..=0x061A).contains(&code)
            || (0x064B..=0x065F).contains(&code)
            || code == 0x0670
            || (0x06D6..=0x06ED).contains(&code)
            || (0x1AB0..=0x1AFF).contains(&code)
            || (0x1DC0..=0x1DFF).contains(&code)
            || (0x20D0..=0x20FF).contains(&code)
            || (0xFE20..=0xFE2F).contains(&code)
        {
            continue;
        }
        // Multi-character folds first.
        match c {
            'ß' => {
                out.push_str("ss");
                continue;
            }
            'æ' | 'ǣ' | 'ǽ' => {
                out.push_str("ae");
                continue;
            }
            'œ' => {
                out.push_str("oe");
                continue;
            }
            'þ' => {
                out.push_str("th");
                continue;
            }
            'ð' => {
                out.push('d');
                continue;
            }
            _ => {}
        }
        let mapped = match c {
            // Latin-1 supplement.
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ǟ' | 'ǡ' | 'ǻ' | 'ȁ'
            | 'ȃ' | 'ȧ' | 'ạ' | 'ả' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ'
            | 'ḁ' => 'a',
            'ḃ' | 'ḅ' | 'ḇ' | 'ƀ' | 'ɓ' => 'b',
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' | 'ƈ' | 'ȼ' => 'c',
            'ď' | 'đ' | 'ɗ' | 'ḍ' | 'ḋ' | 'ḏ' | 'ḑ' | 'ḓ' | 'ȡ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' | 'ẹ' | 'ẻ' | 'ẽ'
            | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ḗ' | 'ḕ' | 'ȩ' => 'e',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'ǧ' | 'ǥ' | 'ḡ' => 'g',
            'ĥ' | 'ħ' | 'ḣ' | 'ḥ' | 'ḧ' | 'ḩ' | 'ḫ' | 'ẖ' => 'h',
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' | 'ȉ' | 'ȋ' | 'ị' | 'ỉ'
            | 'ḭ' | 'ḯ' => 'i',
            'ĵ' | 'ǰ' => 'j',
            'ķ' | 'ǩ' | 'ḱ' | 'ḳ' | 'ḵ' => 'k',
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' | 'ḷ' | 'ḹ' | 'ḻ' | 'ḽ' => 'l',
            'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' | 'ŋ' | 'ǹ' | 'ṅ' | 'ṇ' | 'ṉ' | 'ṋ' => 'n',
            'ḟ' => 'f',
            'ḿ' | 'ṁ' | 'ṃ' => 'm',
            'ṕ' | 'ṗ' => 'p',
            'ṽ' | 'ṿ' => 'v',
            'ẋ' | 'ẍ' => 'x',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ǒ' | 'ǫ' | 'ǭ' | 'ǿ'
            | 'ȍ' | 'ȏ' | 'ȫ' | 'ȭ' | 'ȯ' | 'ȱ' | 'ọ' | 'ỏ' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ớ'
            | 'ờ' | 'ở' | 'ỡ' | 'ợ' => 'o',
            'ŕ' | 'ŗ' | 'ř' | 'ȑ' | 'ȓ' | 'ṛ' | 'ṙ' | 'ṣ' | 'ṥ' | 'ṧ' | 'ṩ' => 'r',
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ſ' => 's',
            'ţ' | 'ť' | 'ŧ' | 'ț' | 'ṫ' | 'ṭ' | 'ṯ' | 'ṱ' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ǔ' | 'ǖ' | 'ǘ'
            | 'ǚ' | 'ǜ' | 'ȕ' | 'ȗ' | 'ụ' | 'ủ' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => {
                'u'
            }
            'ŵ' | 'ẁ' | 'ẃ' | 'ẅ' | 'ẇ' | 'ẉ' | 'ẘ' => 'w',
            'ý' | 'ÿ' | 'ŷ' | 'ȳ' | 'ỳ' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
            'ź' | 'ż' | 'ž' | 'ƶ' | 'ẑ' | 'ẓ' | 'ẕ' => 'z',
            // Greek accented vowels (monotonic and polytonic).
            'ἀ' | 'ἁ' | 'ἂ' | 'ἃ' | 'ἄ' | 'ἅ' | 'ἆ' | 'ἇ' | 'ὰ' | 'ά' | 'ᾶ' | 'ᾳ' | 'ᾴ' | 'ᾷ' => {
                'α'
            }
            'ἐ' | 'ἑ' | 'ἒ' | 'ἓ' | 'ἔ' | 'ἕ' | 'ὲ' | 'έ' => 'ε',
            'ἠ' | 'ἡ' | 'ἢ' | 'ἣ' | 'ἤ' | 'ἥ' | 'ἦ' | 'ἧ' | 'ὴ' | 'ή' | 'ῆ' | 'ῃ' | 'ῄ' | 'ῇ' => {
                'η'
            }
            'ἰ' | 'ἱ' | 'ἲ' | 'ἳ' | 'ἴ' | 'ἵ' | 'ἶ' | 'ἷ' | 'ὶ' | 'ί' | 'ῖ' | 'ϊ' | 'ΐ' => {
                'ι'
            }
            'ὀ' | 'ὁ' | 'ὂ' | 'ὃ' | 'ὄ' | 'ὅ' | 'ὸ' | 'ό' => 'ο',
            'ὐ' | 'ὑ' | 'ὒ' | 'ὓ' | 'ὔ' | 'ὕ' | 'ὖ' | 'ὗ' | 'ὺ' | 'ύ' | 'ῦ' | 'ϋ' | 'ΰ' => {
                'υ'
            }
            'ὠ' | 'ὡ' | 'ὢ' | 'ὣ' | 'ὤ' | 'ὥ' | 'ὦ' | 'ὧ' | 'ὼ' | 'ώ' | 'ῶ' | 'ῳ' | 'ῴ' | 'ῷ' => {
                'ω'
            }
            'ς' => 'σ',
            // Cyrillic accented vowels.
            'й' | 'ӣ' | 'ӥ' => 'и',
            'ё' | 'ӗ' | 'ӛ' => 'е',
            'ӑ' | 'ӓ' => 'а',
            'ӝ' => 'ж',
            'ӟ' | 'ӡ' => 'з',
            'ӧ' | 'ӫ' => 'о',
            'ӯ' | 'ӱ' | 'ӳ' => 'у',
            'ӵ' => 'ч',
            'ӹ' => 'ы',
            'ѓ' => 'г',
            'ќ' => 'к',
            other => other,
        };
        out.push(mapped);
    }
    out
}

/// Parse, compile and evaluate `source` over `data` in one call.
pub fn evaluate_source(
    source: &str,
    data: &dyn BaseData,
    options: &EvaluateOptions,
    context: &EvalContext,
) -> BaseResult {
    let doc = parse_base_doc(source);
    let compiled = compile_doc(&doc, source);
    let snapshot = data.snapshot();
    evaluate_prepared(source, &doc, &compiled, &snapshot, options, context)
}

#[derive(Clone, Debug)]
enum CompiledFilter {
    Expr(crate::expr::Expr),
    Group(FilterOp, Vec<CompiledFilter>),
    False,
}

fn compile_filter(
    node: &FilterNode,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> CompiledFilter {
    match node {
        FilterNode::Expr { expr, span, .. } => match crate::expr::parse_expr(expr) {
            Ok(ast) => CompiledFilter::Expr(ast),
            Err(err) => {
                diagnostics.push(Diagnostic {
                    severity: Severity::Error,
                    line: crate::yaml::line_col(source, span.start).0,
                    col: crate::yaml::line_col(source, span.start).1,
                    span: *span,
                    message: format!(
                        "filter expression error at expression line {}, column {}: {}",
                        err.line, err.col, err.message
                    ),
                });
                CompiledFilter::False
            }
        },
        FilterNode::Group { op, items, .. } => CompiledFilter::Group(
            *op,
            items
                .iter()
                .map(|item| compile_filter(item, source, diagnostics))
                .collect(),
        ),
    }
}

fn eval_cfilter(row: &mut RowEvaluator<'_>, filter: &CompiledFilter) -> Result<bool, EvalError> {
    match filter {
        CompiledFilter::Expr(expr) => {
            let v = row.eval_expr(expr)?;
            Ok(truthy(&v))
        }
        CompiledFilter::False => Ok(false),
        CompiledFilter::Group(op, items) => match op {
            FilterOp::And => {
                for i in items {
                    if !eval_cfilter(row, i)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            FilterOp::Or => {
                for i in items {
                    if eval_cfilter(row, i)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            FilterOp::Not => {
                // `not: [A, B]` means "none of the following are true": !(A || B).
                for i in items {
                    if eval_cfilter(row, i)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
        },
    }
}

struct Candidate {
    path: String,
    values: BTreeMap<String, Cell>,
    sort_keys: Vec<Value>,
    group_key: Option<Value>,
    group_label: String,
}

fn requested_property_ids(view: &BaseView) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let order: Vec<String> = if view.order.is_empty() {
        vec!["file.name".to_string()]
    } else {
        view.order.clone()
    };
    for id in order {
        let key = value_key(&id);
        if seen.insert(key.clone()) {
            out.push(id);
        }
    }
    for sort in &view.sort {
        let key = value_key(&sort.property);
        if seen.insert(key) {
            out.push(sort.property.clone());
        }
    }
    if let Some(g) = &view.group_by {
        let key = value_key(&g.property);
        if seen.insert(key) {
            out.push(g.property.clone());
        }
    }
    for s in &view.summaries {
        let key = value_key(&s.property);
        if seen.insert(key) {
            out.push(s.property.clone());
        }
    }
    if let Some(image_property) = &view.layout.image {
        let key = value_key(image_property);
        if seen.insert(key) {
            out.push(image_property.clone());
        }
    }
    out
}

fn columns_for(doc: &BaseDoc, view: &BaseView) -> Vec<ResultColumn> {
    let order: Vec<String> = if view.order.is_empty() {
        vec!["file.name".to_string()]
    } else {
        view.order.clone()
    };
    order
        .into_iter()
        .map(|id| {
            let pref = parse_property_id(&id);
            let read_only = match pref.root {
                PropertyRoot::Formula => true,
                PropertyRoot::File => true,
                PropertyRoot::Note => id.starts_with("this."),
            };
            ResultColumn {
                title: doc.property_display_name(&id),
                key: value_key(&id),
                root: pref.root,
                read_only,
                id,
            }
        })
        .collect()
}

fn normalize_group_value(value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Number(n) if n.is_nan() => Some(Value::String("NaN".to_string())),
        Value::Number(n) if *n == 0.0 => Some(Value::Number(0.0)),
        Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Date(_) => {
            Some(value.clone())
        }
        Value::Url(s) | Value::File(s) | Value::Image(s) | Value::Icon(s) | Value::Html(s) => {
            Some(Value::String(s.clone()))
        }
        Value::Duration(d) => Some(Value::String(d.display())),
        other => Some(Value::String(display_text(other))),
    }
}

fn group_label(key: Option<&Value>) -> String {
    match key {
        None => "None".to_string(),
        Some(v) => display_text(v),
    }
}

fn same_group_key(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => strict_eq(x, y),
        _ => false,
    }
}

fn order_value_key(entry: &GroupOrderValue) -> Option<Value> {
    match entry {
        GroupOrderValue::Null => None,
        GroupOrderValue::Bool(b) => Some(Value::Bool(*b)),
        GroupOrderValue::Number(n) => Some(Value::Number(*n)),
        GroupOrderValue::String(s) => Some(Value::String(s.clone())),
    }
}

fn order_entry_matches(entry: &GroupOrderValue, key: Option<&Value>, label: &str) -> bool {
    match entry {
        GroupOrderValue::Null => key.is_none(),
        GroupOrderValue::Bool(b) => matches!(key, Some(Value::Bool(x)) if x == b),
        GroupOrderValue::Number(n) => match key {
            Some(Value::Number(x)) => x == n,
            _ => label == js_number_to_string(*n),
        },
        GroupOrderValue::String(s) => match key {
            Some(Value::String(x)) => x == s || label == s,
            _ => label == s,
        },
    }
}

fn compare_sort_keys(a: &Value, b: &Value, direction: Direction) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a_null = matches!(a, Value::Null);
    let b_null = matches!(b, Value::Null);
    match (a_null, b_null) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let ord = compare_values(a, b).unwrap_or_else(|| display_text(a).cmp(&display_text(b)));
            match direction {
                Direction::Asc => ord,
                Direction::Desc => ord.reverse(),
            }
        }
    }
}

fn compare_group_keys(
    a: &Option<Value>,
    b: &Option<Value>,
    direction: Direction,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let ord = compare_values(x, y).unwrap_or_else(|| display_text(x).cmp(&display_text(y)));
            match direction {
                Direction::Asc => ord,
                Direction::Desc => ord.reverse(),
            }
        }
    }
}

/// Evaluate a prepared document over a snapshot.
pub fn evaluate_prepared(
    source: &str,
    doc: &BaseDoc,
    compiled: &CompiledDoc,
    snapshot: &BaseSnapshot,
    options: &EvaluateOptions,
    context: &EvalContext,
) -> BaseResult {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    diagnostics.extend(doc.diagnostics.iter().cloned());
    diagnostics.extend(compiled.diagnostics.iter().cloned());
    let max_diags = context.limits.max_diagnostics.max(1);
    let source_diag_count = diagnostics.len();

    // Select the view.
    let mut selection_notice = None;
    let selected: Option<&BaseView> = match &options.view {
        None => doc.views.first(),
        Some(name) => match doc.view_by_name(name) {
            Some(v) => {
                if doc.view_name_is_ambiguous(name) {
                    selection_notice = Some(format!(
                        "Multiple views are named `{}`; showing the first",
                        v.name
                    ));
                }
                Some(v)
            }
            None => {
                selection_notice = Some(format!(
                    "View `{name}` was not found; showing the default view"
                ));
                doc.views.first()
            }
        },
    };
    let Some(view) = selected else {
        let hash = source_hash(source);
        return BaseResult {
            view_index: 0,
            view_name: "View".to_string(),
            view_type: ViewType::Table,
            supported: false,
            unsupported_reason: Some(if doc.fatal {
                "The base source could not be parsed".to_string()
            } else {
                "The base has no views".to_string()
            }),
            fatal: doc.fatal,
            columns: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            grouped: false,
            summaries: Vec::new(),
            total_matched: 0,
            visible_count: 0,
            limit: None,
            notice: selection_notice,
            diagnostics,
            partial: false,
            cache_key: ResultCacheKey {
                source_hash: hash,
                index_version: snapshot.version,
                view_index: 0,
                view_name: "View".to_string(),
                this_path: context.this_path.clone(),
                now_ms: context.now_ms,
                offset_secs: context.offset_secs,
                random_seed: context.random_seed,
            },
        };
    };

    let cache_key = ResultCacheKey {
        source_hash: source_hash(source),
        index_version: snapshot.version,
        view_index: view.index,
        view_name: view.name.clone(),
        this_path: context.this_path.clone(),
        now_ms: context.now_ms,
        offset_secs: context.offset_secs,
        random_seed: context.random_seed,
    };

    if doc.fatal {
        return BaseResult {
            view_index: view.index,
            view_name: view.name.clone(),
            view_type: view.view_type.clone(),
            supported: false,
            unsupported_reason: Some(
                "The base source has YAML errors and cannot be evaluated".to_string(),
            ),
            fatal: true,
            columns: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            grouped: false,
            summaries: Vec::new(),
            total_matched: 0,
            visible_count: 0,
            limit: view.limit,
            notice: selection_notice,
            diagnostics,
            partial: false,
            cache_key,
        };
    }

    if !view.view_type.is_supported() {
        let reason = match &view.view_type {
            ViewType::Map => {
                "The `map` view requires the Maps community plugin and is not available offline"
                    .to_string()
            }
            ViewType::Unknown(t) => {
                format!("Unsupported view type `{t}` (custom plugin layouts are not available)")
            }
            _ => "Unsupported view type".to_string(),
        };
        return BaseResult {
            view_index: view.index,
            view_name: view.name.clone(),
            view_type: view.view_type.clone(),
            supported: false,
            unsupported_reason: Some(reason),
            fatal: false,
            columns: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            grouped: false,
            summaries: Vec::new(),
            total_matched: 0,
            visible_count: 0,
            limit: view.limit,
            notice: selection_notice,
            diagnostics,
            partial: false,
            cache_key,
        };
    }

    let mut seen_eval_diags: BTreeSet<String> = BTreeSet::new();

    // Compile filters once.
    let global_filter = doc
        .filters
        .as_ref()
        .map(|node| compile_filter(node, source, &mut diagnostics));
    let view_filter = view
        .filters
        .as_ref()
        .map(|node| compile_filter(node, source, &mut diagnostics));

    // Evaluate rows.
    let columns = columns_for(doc, view);
    let requested = requested_property_ids(view);
    let evaluator = Evaluator::new(doc, compiled, snapshot, context);
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut partial = false;
    let mut stop_reason: Option<String> = None;
    let row_span = view.entry_span;
    let mut scanned_rows = 0usize;

    for file in &snapshot.files {
        if scanned_rows >= context.limits.max_rows {
            partial = true;
            stop_reason = Some(format!(
                "row limit of {} reached; showing partial results",
                context.limits.max_rows
            ));
            break;
        }
        scanned_rows += 1;
        let mut row = evaluator.row(&file.path);
        // Filters.
        let mut pass = true;
        if let Some(filter) = &global_filter {
            match eval_cfilter(&mut row, filter) {
                Ok(true) => {}
                Ok(false) => pass = false,
                Err(e) if e.stops() => {
                    partial = true;
                    stop_reason = Some(format!("evaluation stopped: {}", e.short(0)));
                    break;
                }
                Err(e) => {
                    push_eval_diag(
                        &mut diagnostics,
                        &mut seen_eval_diags,
                        max_diags,
                        source,
                        source_diag_count,
                        Severity::Error,
                        row_span,
                        format!("global filter error at `{}`: {}", file.path, e.short(0)),
                    );
                    pass = false;
                }
            }
        }
        if pass && let Some(filter) = &view_filter {
            match eval_cfilter(&mut row, filter) {
                Ok(true) => {}
                Ok(false) => pass = false,
                Err(e) if e.stops() => {
                    partial = true;
                    stop_reason = Some(format!("evaluation stopped: {}", e.short(0)));
                    break;
                }
                Err(e) => {
                    push_eval_diag(
                        &mut diagnostics,
                        &mut seen_eval_diags,
                        max_diags,
                        source,
                        source_diag_count,
                        Severity::Error,
                        row_span,
                        format!(
                            "view `{}` filter error at `{}`: {}",
                            view.name,
                            file.path,
                            e.short(0)
                        ),
                    );
                    pass = false;
                }
            }
        }
        if !pass {
            continue;
        }
        // Properties.
        let mut values: BTreeMap<String, Cell> = BTreeMap::new();
        let mut stopped = false;
        for id in &requested {
            let key = value_key(id);
            match row.eval_property_id(id) {
                Ok(v) => {
                    values.insert(key, Cell::ok(v));
                }
                Err(e) if e.stops() => {
                    partial = true;
                    stop_reason = Some(format!("evaluation stopped: {}", e.short(0)));
                    stopped = true;
                    break;
                }
                Err(e) => {
                    let msg = e.short(0);
                    push_eval_diag(
                        &mut diagnostics,
                        &mut seen_eval_diags,
                        max_diags,
                        source,
                        source_diag_count,
                        Severity::Error,
                        row_span,
                        format!("property `{id}` at `{}`: {msg}", file.path),
                    );
                    values.insert(key, Cell::error(msg));
                }
            }
        }
        if stopped {
            break;
        }
        let sort_keys: Vec<Value> = view
            .sort
            .iter()
            .map(|s| {
                values
                    .get(&value_key(&s.property))
                    .map(|c| {
                        if c.is_error() {
                            Value::Null
                        } else {
                            c.value.clone()
                        }
                    })
                    .unwrap_or(Value::Null)
            })
            .collect();
        let (group_key, group_label) = match &view.group_by {
            Some(g) => match values.get(&value_key(&g.property)) {
                Some(c) if !c.is_error() => {
                    let key = normalize_group_value(&c.value);
                    let label = group_label(key.as_ref());
                    (key, label)
                }
                _ => (None, "None".to_string()),
            },
            None => (None, String::new()),
        };
        candidates.push(Candidate {
            path: file.path.clone(),
            values,
            sort_keys,
            group_key,
            group_label,
        });
    }

    // Sort (stable deterministic path tie-break).
    if !view.sort.is_empty() {
        let specs: Vec<(usize, Direction)> = view
            .sort
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.direction))
            .collect();
        candidates.sort_by(|a, b| {
            for (i, direction) in &specs {
                let ka = a.sort_keys.get(*i).unwrap_or(&Value::Null);
                let kb = b.sort_keys.get(*i).unwrap_or(&Value::Null);
                let ord = compare_sort_keys(ka, kb, *direction);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            a.path.cmp(&b.path)
        });
    }

    let total_matched = candidates.len();

    // Group and determine visible candidate order.
    struct GroupBuild {
        key: Option<Value>,
        label: String,
        indices: Vec<usize>,
        explicit_empty: bool,
    }
    let mut group_builds: Vec<GroupBuild> = Vec::new();
    let mut order_indices: Vec<usize> = Vec::new();
    if let Some(g) = &view.group_by {
        if let Some(group_order) = &view.group_order {
            let mut assigned = vec![false; candidates.len()];
            for entry in group_order {
                let key = order_value_key(entry);
                // Skip duplicate explicit entries that would create the same group twice.
                if group_builds
                    .iter()
                    .any(|gb| same_group_key(gb.key.as_ref(), key.as_ref()))
                {
                    continue;
                }
                let mut indices = Vec::new();
                for (ci, cand) in candidates.iter().enumerate() {
                    if !assigned[ci]
                        && order_entry_matches(entry, cand.group_key.as_ref(), &cand.group_label)
                    {
                        assigned[ci] = true;
                        indices.push(ci);
                    }
                }
                let label = group_label(key.as_ref());
                let explicit_empty = indices.is_empty();
                for ci in &indices {
                    order_indices.push(*ci);
                }
                group_builds.push(GroupBuild {
                    key,
                    label,
                    indices,
                    explicit_empty,
                });
            }
            // Candidate indices not matched by the entries are hidden by group visibility.
        } else {
            for (ci, cand) in candidates.iter().enumerate() {
                if let Some(existing) = group_builds
                    .iter_mut()
                    .find(|gb| same_group_key(gb.key.as_ref(), cand.group_key.as_ref()))
                {
                    existing.indices.push(ci);
                } else {
                    group_builds.push(GroupBuild {
                        key: cand.group_key.clone(),
                        label: cand.group_label.clone(),
                        indices: vec![ci],
                        explicit_empty: false,
                    });
                }
            }
            let direction = g.direction;
            group_builds.sort_by(|a, b| {
                compare_group_keys(&a.key, &b.key, direction).then_with(|| a.label.cmp(&b.label))
            });
            for gb in &group_builds {
                order_indices.extend(gb.indices.iter().copied());
            }
        }
    } else {
        order_indices.extend(0..candidates.len());
    }

    // Search filters matched rows before limit is applied, over displayed cell text.
    let search_folded = options.search.as_ref().map(|s| diacritic_fold(s.trim()));
    let search_active = search_folded.as_deref().is_some_and(|s| !s.is_empty());
    let searched_indices: Vec<usize> = if let Some(needle) = &search_folded {
        if needle.is_empty() {
            order_indices
        } else {
            order_indices
                .into_iter()
                .filter(|&ci| {
                    let cand = &candidates[ci];
                    columns.iter().any(|col| {
                        cand.values
                            .get(&col.key)
                            .map(|c| diacritic_fold(&c.display()).contains(needle))
                            .unwrap_or(false)
                    })
                })
                .collect()
        }
    } else {
        order_indices
    };
    let pre_limit_visible = searched_indices.len();
    let limit = view.limit;
    let visible_indices: Vec<usize> = match limit {
        Some(n) => searched_indices.into_iter().take(n).collect(),
        None => searched_indices,
    };

    // Build rows and map old candidate index -> new row index.
    let mut old_to_new: BTreeMap<usize, usize> = BTreeMap::new();
    let mut rows: Vec<ResultRow> = Vec::with_capacity(visible_indices.len());
    for &ci in &visible_indices {
        let cand = &candidates[ci];
        let cells: Vec<Cell> = columns
            .iter()
            .map(|col| {
                cand.values
                    .get(&col.key)
                    .cloned()
                    .unwrap_or(Cell::ok(Value::Null))
            })
            .collect();
        let new_idx = rows.len();
        old_to_new.insert(ci, new_idx);
        rows.push(ResultRow {
            path: cand.path.clone(),
            cells,
            values: cand.values.clone(),
        });
    }

    // Build groups over final rows.
    let mut groups: Vec<GroupResult> = Vec::new();
    if view.group_by.is_some() {
        for gb in group_builds {
            let group_rows: Vec<usize> = gb
                .indices
                .iter()
                .filter_map(|ci| old_to_new.get(ci).copied())
                .collect();
            if group_rows.is_empty() && !gb.explicit_empty {
                continue;
            }
            groups.push(GroupResult {
                key: gb.key,
                label: gb.label,
                rows: group_rows,
                summaries: Vec::new(),
                explicit_empty: gb.explicit_empty,
            });
        }
    }

    // Summaries (overall and per group) over visible rows.
    let all_rows: Vec<usize> = (0..rows.len()).collect();
    let (summaries, overall_stopped, overall_reason) = compute_summaries(
        &view.summaries,
        &all_rows,
        &rows,
        compiled,
        &evaluator,
        context,
        source,
        &mut diagnostics,
        &mut seen_eval_diags,
        max_diags,
    );
    if overall_stopped {
        partial = true;
        if stop_reason.is_none() {
            stop_reason = overall_reason;
        }
    }
    if view.group_by.is_some() && !overall_stopped {
        for group in &mut groups {
            let group_indices = group.rows.clone();
            let (group_summaries, stopped, reason) = compute_summaries(
                &view.summaries,
                &group_indices,
                &rows,
                compiled,
                &evaluator,
                context,
                source,
                &mut diagnostics,
                &mut seen_eval_diags,
                max_diags,
            );
            group.summaries = group_summaries;
            if stopped {
                partial = true;
                if stop_reason.is_none() {
                    stop_reason = reason;
                }
                break;
            }
        }
    }

    let mut notice = selection_notice;
    let shown = rows.len();
    if pre_limit_visible > shown || search_active || limit == Some(0) {
        let base = if limit == Some(0) && pre_limit_visible == 0 {
            "Showing 0 of 0 matches (limit 0)".to_string()
        } else {
            format!("Showing {shown} of {pre_limit_visible} matches")
        };
        notice = Some(match &notice {
            Some(existing) => format!("{existing} · {base}"),
            None => base,
        });
    }
    if let Some(reason) = &stop_reason {
        notice = Some(match &notice {
            Some(existing) => format!("{existing} · {reason}"),
            None => reason.clone(),
        });
    }
    let visible_count = rows.len();
    BaseResult {
        view_index: view.index,
        view_name: view.name.clone(),
        view_type: view.view_type.clone(),
        supported: true,
        unsupported_reason: None,
        fatal: false,
        columns,
        rows,
        groups,
        grouped: view.group_by.is_some(),
        summaries,
        total_matched,
        visible_count,
        limit,
        notice,
        diagnostics,
        partial,
        cache_key,
    }
}

#[allow(clippy::too_many_arguments)]
fn push_eval_diag(
    diagnostics: &mut Vec<Diagnostic>,
    seen: &mut BTreeSet<String>,
    max_diags: usize,
    source: &str,
    source_diag_count: usize,
    severity: Severity,
    span: Span,
    message: String,
) {
    if diagnostics.len() >= max_diags {
        return;
    }
    if diagnostics.len() >= source_diag_count && !seen.insert(message.clone()) {
        return;
    }
    let lc = crate::yaml::line_col(source, span.start);
    diagnostics.push(Diagnostic {
        severity,
        line: lc.0,
        col: lc.1,
        span,
        message,
    });
}

#[allow(clippy::too_many_arguments)]
fn compute_summaries(
    summary_refs: &[crate::schema::SummaryRef],
    row_indices: &[usize],
    rows: &[ResultRow],
    compiled: &CompiledDoc,
    evaluator: &Evaluator<'_>,
    context: &EvalContext,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
    seen: &mut BTreeSet<String>,
    max_diags: usize,
) -> (Vec<SummaryResult>, bool, Option<String>) {
    let mut out = Vec::new();
    let mut stopped = false;
    let mut stop_reason = None;
    for sref in summary_refs {
        if stopped {
            break;
        }
        let key = value_key(&sref.property);
        let values: Vec<Value> = row_indices
            .iter()
            .map(|&ri| {
                rows.get(ri)
                    .and_then(|r| r.values.get(&key))
                    .map(|c| {
                        if c.is_error() {
                            Value::Null
                        } else {
                            c.value.clone()
                        }
                    })
                    .unwrap_or(Value::Null)
            })
            .collect();
        let cell =
            match evaluate_summary_value(&sref.summary, &values, compiled, evaluator, context) {
                Ok(v) => Cell::ok(v),
                Err(e) => {
                    let msg = e.short(0);
                    if e.stops() {
                        stopped = true;
                        stop_reason = Some(format!(
                            "evaluation stopped while computing summary `{}`: {msg}",
                            sref.summary
                        ));
                    }
                    if diagnostics.len() < max_diags && seen.insert(msg.clone()) {
                        let lc = crate::yaml::line_col(source, 0);
                        diagnostics.push(Diagnostic {
                            severity: Severity::Error,
                            line: lc.0,
                            col: lc.1,
                            span: Span::new(0, 0),
                            message: format!("summary `{}`: {msg}", sref.summary),
                        });
                    }
                    Cell::error(msg)
                }
            };
        out.push(SummaryResult {
            property: sref.property.clone(),
            summary: sref.summary.clone(),
            cell,
        });
    }
    (out, stopped, stop_reason)
}

/// Evaluate one summary name over values. Custom summaries in `compiled.summaries` override
/// built-ins with the same name, compared case-insensitively (a warning is emitted during
/// compilation).
pub fn evaluate_summary_value(
    name: &str,
    values: &[Value],
    compiled: &CompiledDoc,
    evaluator: &Evaluator<'_>,
    context: &EvalContext,
) -> Result<Value, EvalError> {
    // Custom summaries override built-ins case-insensitively.
    if let Some((key, _)) = compiled
        .summaries
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
    {
        let mut row = evaluator.summary_evaluator(context.this_path.as_deref());
        return row.eval_custom_summary(key, values.to_vec());
    }
    let lower = name.to_ascii_lowercase();
    let numbers: Vec<f64> = values
        .iter()
        .filter_map(|v| match v {
            Value::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        })
        .collect();
    let dates: Vec<i64> = values
        .iter()
        .filter_map(|v| match v {
            Value::Date(d) => Some(d.epoch_ms),
            _ => None,
        })
        .collect();
    match lower.as_str() {
        "average" | "avg" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::Number(
                    numbers.iter().sum::<f64>() / numbers.len() as f64,
                ))
            }
        }
        "sum" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::Number(numbers.iter().sum()))
            }
        }
        "min" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::Number(
                    numbers.iter().copied().fold(f64::INFINITY, f64::min),
                ))
            }
        }
        "max" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::Number(
                    numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ))
            }
        }
        "range" => {
            if !numbers.is_empty() {
                let min = numbers.iter().copied().fold(f64::INFINITY, f64::min);
                let max = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                return Ok(Value::Number(max - min));
            }
            if !dates.is_empty() {
                let min = *dates.iter().min().unwrap_or(&0);
                let max = *dates.iter().max().unwrap_or(&0);
                return Ok(Value::Duration(crate::value::DurationValue {
                    months: 0,
                    millis: max.saturating_sub(min),
                }));
            }
            Ok(Value::Null)
        }
        "median" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                let mut nums = numbers;
                nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let mid = nums.len() / 2;
                let v = if nums.len() % 2 == 1 {
                    nums[mid]
                } else {
                    (nums[mid - 1] + nums[mid]) / 2.0
                };
                Ok(Value::Number(v))
            }
        }
        "stddev" => {
            if numbers.is_empty() {
                Ok(Value::Null)
            } else {
                let mean = numbers.iter().sum::<f64>() / numbers.len() as f64;
                let var = numbers.iter().map(|n| (n - mean) * (n - mean)).sum::<f64>()
                    / numbers.len() as f64;
                Ok(Value::Number(var.sqrt()))
            }
        }
        "earliest" => {
            if dates.is_empty() {
                Ok(Value::Null)
            } else {
                let min = dates.iter().copied().min().unwrap_or(0);
                let date = values
                    .iter()
                    .find_map(|v| match v {
                        Value::Date(d) if d.epoch_ms == min => Some(*d),
                        _ => None,
                    })
                    .unwrap_or(crate::value::DateValue {
                        epoch_ms: min,
                        offset_secs: context.offset_secs,
                        date_only: false,
                        explicit_offset: false,
                    });
                Ok(Value::Date(date))
            }
        }
        "latest" => {
            if dates.is_empty() {
                Ok(Value::Null)
            } else {
                let max = dates.iter().copied().max().unwrap_or(0);
                let date = values
                    .iter()
                    .find_map(|v| match v {
                        Value::Date(d) if d.epoch_ms == max => Some(*d),
                        _ => None,
                    })
                    .unwrap_or(crate::value::DateValue {
                        epoch_ms: max,
                        offset_secs: context.offset_secs,
                        date_only: false,
                        explicit_offset: false,
                    });
                Ok(Value::Date(date))
            }
        }
        "checked" => Ok(Value::Number(
            values
                .iter()
                .filter(|v| matches!(v, Value::Bool(true)))
                .count() as f64,
        )),
        "unchecked" => Ok(Value::Number(
            values
                .iter()
                .filter(|v| matches!(v, Value::Bool(false)))
                .count() as f64,
        )),
        "empty" => Ok(Value::Number(
            values.iter().filter(|v| is_empty(v)).count() as f64
        )),
        "filled" => Ok(Value::Number(
            values.iter().filter(|v| !is_empty(v)).count() as f64,
        )),
        "unique" => {
            let mut seen: Vec<&Value> = Vec::new();
            for v in values {
                if !seen.contains(&v) {
                    seen.push(v);
                }
            }
            Ok(Value::Number(seen.len() as f64))
        }
        other => Err(EvalError::Message(format!(
            "unknown summary `{other}` (built-ins: Average, Min, Max, Sum, Range, Median, Stddev, Earliest, Latest, Checked, Unchecked, Empty, Filled, Unique)"
        ))),
    }
}

/// Evaluate a view by name for an embed: returns the first matching view's result and a notice
/// when multiple views share the name. `None` fragment selects the first view.
pub fn evaluate_for_embed(
    source: &str,
    data: &dyn BaseData,
    fragment: Option<&str>,
    context: &EvalContext,
) -> BaseResult {
    evaluate_source(
        source,
        data,
        &EvaluateOptions {
            view: fragment.map(str::to_string),
            search: None,
        },
        context,
    )
}

/// Resolve a `file.linksTo`-style comparison helper used by tests and UI: whether the link target
/// matches a file path by loose link/file equality.
pub fn link_matches_path(link: &LinkValue, path: &str) -> bool {
    loose_eq(&Value::Link(link.clone()), &Value::File(path.to_string()))
}

/// Parse a date with the context offset, used by the view model for date cells.
pub fn parse_date_with_offset(s: &str, offset_secs: i32) -> Option<crate::value::DateValue> {
    parse_date(s, offset_secs).ok()
}
