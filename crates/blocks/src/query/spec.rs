//! The query language of `rg-query` (6.18.7, REQ-QRY-1 to REQ-QRY-3, REQ-QRY-5, REQ-QRY-6,
//! REQ-QRY-11): parsing the strict YAML subset into a typed [`Query`] and checking every field and
//! value against the source. A query is data (D66): no variables, functions or loops.
//!
//! Decisions recorded in `docs/changelogs/0.2.4_changelog.md` (D73): on a list field a bare value, `is` and `contains`
//! test membership and a nested tag counts under its parent; a bare list is `in`; `not:` with a
//! list means not all of them; aggregates are written `count`, `sum(field)`, `min(field)`,
//! `max(field)`, `avg(field)`; `priority` is a number, 5 for highest to 1 for lowest, and names
//! are accepted where a number is expected.

use regolith_markdown_index::{TextPattern, fold_text};
use regolith_markdown_syntax::{Yaml, YamlEntry, YamlValue, parse_yaml};

use super::dates::{DateExpr, parse_date_expr};
use super::schema::{FieldType, RowKind, priority_number};
use crate::chart::{Axis, ChartType, Legend, axis_from};
use crate::common::{BlockError, LIMIT_SMALL_BYTES, closest, number, scalar_text, unknown_key};

/// Most rows a query may ask for (REQ-QRY-7).
pub const MAX_LIMIT: usize = 5_000;
/// Rows shown when `limit` is not given (REQ-QRY-7).
pub const DEFAULT_LIMIT: usize = 200;

const QUERY_KEYS: [&str; 11] = [
    "from", "where", "sort", "group", "limit", "columns", "view", "chart", "title", "alt", "empty",
];
const SOURCES: [&str; 5] = ["notes", "tasks", "links", "tags", "headings"];
const OPS: [&str; 17] = [
    "is",
    "not",
    "in",
    "not_in",
    "contains",
    "starts_with",
    "ends_with",
    "matches",
    "lt",
    "lte",
    "gt",
    "gte",
    "between",
    "before",
    "after",
    "exists",
    "empty",
];

/// Where the rows come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A table of the index.
    Rows(RowKind),
    /// The tasks selected by a saved task view (REQ-QRY-11); the name of the view.
    View(String),
}

impl Source {
    /// The kind of rows.
    pub fn kind(&self) -> RowKind {
        match self {
            Source::Rows(k) => *k,
            Source::View(_) => RowKind::Tasks,
        }
    }
}

/// A field of the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldRef {
    /// A field of the source's table: index into [`RowKind::fields`].
    Std(usize),
    /// A frontmatter property of a note: `props.<key>`.
    Prop(String),
}

impl FieldRef {
    /// Its type.
    pub fn ty(&self, kind: RowKind) -> FieldType {
        match self {
            FieldRef::Std(i) => kind.fields()[*i].ty,
            FieldRef::Prop(_) => FieldType::Any,
        }
    }

    /// The name used in a query.
    pub fn name(&self, kind: RowKind) -> String {
        match self {
            FieldRef::Std(i) => kind.fields()[*i].name.to_string(),
            FieldRef::Prop(k) => format!("props.{k}"),
        }
    }
}

/// A comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Equals (a bare value).
    Is,
    /// Does not equal.
    Not,
    /// Equals one of a list.
    In,
    /// Equals none of a list.
    NotIn,
    /// Substring of text, or member of a list.
    Contains,
    /// Text starts with.
    StartsWith,
    /// Text ends with.
    EndsWith,
    /// Regular expression.
    Matches,
    /// Less than.
    Lt,
    /// Less than or equal.
    Lte,
    /// Greater than.
    Gt,
    /// Greater than or equal.
    Gte,
    /// Between two values, inclusive.
    Between,
    /// Earlier than a date.
    Before,
    /// Later than a date.
    After,
    /// Has a value.
    Exists,
    /// Is empty or missing.
    Empty,
}

fn op_from(word: &str) -> Option<Op> {
    Some(match word {
        "is" => Op::Is,
        "not" => Op::Not,
        "in" => Op::In,
        "not_in" => Op::NotIn,
        "contains" => Op::Contains,
        "starts_with" => Op::StartsWith,
        "ends_with" => Op::EndsWith,
        "matches" => Op::Matches,
        "lt" => Op::Lt,
        "lte" => Op::Lte,
        "gt" => Op::Gt,
        "gte" => Op::Gte,
        "between" => Op::Between,
        "before" => Op::Before,
        "after" => Op::After,
        "exists" => Op::Exists,
        "empty" => Op::Empty,
        _ => return None,
    })
}

fn op_word(op: Op) -> &'static str {
    OPS[match op {
        Op::Is => 0,
        Op::Not => 1,
        Op::In => 2,
        Op::NotIn => 3,
        Op::Contains => 4,
        Op::StartsWith => 5,
        Op::EndsWith => 6,
        Op::Matches => 7,
        Op::Lt => 8,
        Op::Lte => 9,
        Op::Gt => 10,
        Op::Gte => 11,
        Op::Between => 12,
        Op::Before => 13,
        Op::After => 14,
        Op::Exists => 15,
        Op::Empty => 16,
    }]
}

fn op_allowed(ty: FieldType, op: Op) -> bool {
    use Op::*;
    match ty {
        FieldType::Text => matches!(
            op,
            Is | Not
                | In
                | NotIn
                | Contains
                | StartsWith
                | EndsWith
                | Matches
                | Lt
                | Lte
                | Gt
                | Gte
                | Between
                | Exists
                | Empty
        ),
        FieldType::Num => matches!(
            op,
            Is | Not | In | NotIn | Lt | Lte | Gt | Gte | Between | Exists | Empty
        ),
        FieldType::Bool => matches!(op, Is | Not | Exists),
        FieldType::Date | FieldType::DateTime => matches!(
            op,
            Is | Not | In | NotIn | Lt | Lte | Gt | Gte | Between | Before | After | Exists | Empty
        ),
        FieldType::List => matches!(op, Is | Not | In | NotIn | Contains | Exists | Empty),
        FieldType::Any => true,
    }
}

/// The value a condition compares with. Text is already folded (REQ-QRY-3).
#[derive(Clone, Debug)]
pub enum Arg {
    /// Folded text.
    Text(String),
    /// A number.
    Num(f64),
    /// A boolean.
    Bool(bool),
    /// A date expression.
    Date(DateExpr),
    /// Folded texts (`in`, `not_in`, `between`).
    Texts(Vec<String>),
    /// Numbers.
    Nums(Vec<f64>),
    /// Date expressions.
    Dates(Vec<DateExpr>),
    /// A compiled regular expression.
    Pattern(TextPattern),
    /// `exists` and `empty`: true or false.
    Flag(bool),
}

/// A condition of `where`.
#[derive(Clone, Debug)]
pub enum Cond {
    /// One comparison of one field.
    Test {
        /// The field.
        field: FieldRef,
        /// The comparison.
        op: Op,
        /// The value.
        arg: Arg,
    },
    /// All hold.
    And(Vec<Cond>),
    /// At least one holds.
    Or(Vec<Cond>),
    /// Does not hold.
    Not(Box<Cond>),
}

/// One key of `sort`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortKey {
    /// The field.
    pub field: FieldRef,
    /// `-field`.
    pub descending: bool,
}

/// How a date is bucketed by `group`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bucket {
    /// `:day`
    Day,
    /// `:week`
    Week,
    /// `:month`
    Month,
    /// `:year`
    Year,
}

/// `group`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSpec {
    /// The field.
    pub field: FieldRef,
    /// The bucket of a date field.
    pub bucket: Option<Bucket>,
}

/// The aggregates (REQ-QRY-5): these five and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AggKind {
    /// Number of rows.
    Count,
    /// Sum of a numeric field.
    Sum,
    /// Smallest value.
    Min,
    /// Largest value.
    Max,
    /// Mean.
    Avg,
}

/// What a column shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    /// A field.
    Field(FieldRef),
    /// An aggregate; the field is absent for `count`.
    Agg(AggKind, Option<FieldRef>),
}

/// One entry of `columns`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// What it shows.
    pub kind: ColumnKind,
    /// Its heading, if the query gave one.
    pub label: Option<String>,
}

/// The views of REQ-QRY-6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    /// One line per row.
    List,
    /// Rows and columns.
    Table,
    /// One number.
    Count,
    /// A chart of aggregates per group.
    Chart,
    /// Task rows with checkboxes.
    Tasks,
}

/// `chart:` of a chart view.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartDef {
    /// bar, line, area or pie.
    pub chart_type: ChartType,
    /// Horizontal axis options; the groups are the categories.
    pub x: Axis,
    /// Vertical axis options; the first aggregate is the series.
    pub y: Axis,
    /// Chart title.
    pub title: Option<String>,
    /// Legend placement.
    pub legend: Legend,
    /// Height in pixels.
    pub height: u32,
}

/// A parsed, checked query.
#[derive(Clone, Debug)]
pub struct Query {
    /// `from`.
    pub source: Source,
    /// `where`: all must hold. An empty filter — an omitted `where`, or an explicit
    /// top-level `where: {}` — matches every row (vacuous truth in evaluation); the two
    /// spellings are equivalent by design, since the omitted form is the documented
    /// list-all default. The result is bounded by `limit` and by the scan budget (a
    /// truncated scan reports `partial`), never by the emptiness itself. Empty conditions
    /// *inside* combinators (`not: {}`, an empty `or`/`and` item) are a parse error
    /// instead: there the author wrote a clause to restrict, and vacuous truth would
    /// silently invert it.
    pub filter: Vec<Cond>,
    /// `sort`.
    pub sort: Vec<SortKey>,
    /// `group`.
    pub group: Option<GroupSpec>,
    /// `limit`.
    pub limit: usize,
    /// `columns`; empty means the defaults of the source.
    pub columns: Vec<Column>,
    /// `view`.
    pub view: ViewKind,
    /// `chart`.
    pub chart: Option<ChartDef>,
    /// `title`.
    pub title: Option<String>,
    /// `alt`.
    pub alt: Option<String>,
    /// `empty`.
    pub empty: Option<String>,
}

/// Parse and check the source of an `rg-query` block.
pub fn parse_query(source: &str) -> Result<Query, BlockError> {
    parse_query_with_default(source, DEFAULT_LIMIT)
}

/// As [`parse_query`], with `default_limit` rows shown when the block gives no `limit` (REQ-QRY-7).
pub fn parse_query_with_default(source: &str, default_limit: usize) -> Result<Query, BlockError> {
    if source.len() > LIMIT_SMALL_BYTES {
        return Err(BlockError::whole("the block is larger than 16 KB"));
    }
    let y = parse_yaml(source)?;
    query_from_yaml_with_default(&y, default_limit)
}

/// Check a parsed mapping as a query.
pub fn query_from_yaml(root: &Yaml) -> Result<Query, BlockError> {
    query_from_yaml_with_default(root, DEFAULT_LIMIT)
}

/// As [`query_from_yaml`], with `default_limit` rows shown when no `limit` is given. The window passes the
/// `blocks.query.limit_default` setting here (REQ-QRY-7).
pub fn query_from_yaml_with_default(
    root: &Yaml,
    default_limit: usize,
) -> Result<Query, BlockError> {
    let YamlValue::Map(entries) = &root.value else {
        return Err(if root.is_null() {
            BlockError::new(
                1,
                1,
                "a query needs at least `from:`, such as `from: notes`",
            )
        } else {
            BlockError::at(root, "a query is a mapping of keys, such as `from: notes`")
        });
    };
    // `from` first: every other key is checked against its fields.
    let from = entries.iter().find(|e| e.key == "from");
    let Some(from) = from else {
        if let Some(first) = entries.first()
            && !QUERY_KEYS.contains(&first.key.as_str())
        {
            return Err(unknown_key(first, &QUERY_KEYS));
        }
        return Err(BlockError::at(
            root,
            "`from` is required: notes, tasks, links, tags, headings or view:<name>",
        ));
    };
    let source = parse_source(&from.value)?;
    let kind = source.kind();
    let mut q = Query {
        source,
        filter: Vec::new(),
        sort: Vec::new(),
        group: None,
        limit: default_limit,
        columns: Vec::new(),
        view: ViewKind::List,
        chart: None,
        title: None,
        alt: None,
        empty: None,
    };
    let mut view_at: Option<&Yaml> = None;
    let mut group_at: Option<&Yaml> = None;
    let mut chart_at: Option<&YamlEntry> = None;
    let mut columns_at: Option<&Yaml> = None;
    for e in entries {
        let v = &e.value;
        match e.key.as_str() {
            "from" => {}
            "where" => q.filter = parse_where(v, kind)?,
            "sort" => q.sort = parse_sort(v, kind)?,
            "group" => {
                q.group = Some(parse_group(v, kind)?);
                group_at = Some(v);
            }
            "limit" => {
                let n = number(v, "limit")?;
                if n.fract() != 0.0 || n < 1.0 || n > MAX_LIMIT as f64 {
                    return Err(BlockError::at(
                        v,
                        "limit must be a whole number from 1 to 5000",
                    ));
                }
                q.limit = n as usize;
            }
            "columns" => {
                q.columns = parse_columns(v, kind)?;
                columns_at = Some(v);
            }
            "view" => {
                q.view = match v.as_str() {
                    Some("list") => ViewKind::List,
                    Some("table") => ViewKind::Table,
                    Some("count") => ViewKind::Count,
                    Some("chart") => ViewKind::Chart,
                    Some("tasks") => ViewKind::Tasks,
                    _ => {
                        return Err(BlockError::at(
                            v,
                            "view must be list, table, count, chart or tasks",
                        ));
                    }
                };
                view_at = Some(v);
            }
            "chart" => chart_at = Some(e),
            "title" => q.title = Some(text(v, "title")?),
            "alt" => q.alt = Some(text(v, "alt")?),
            "empty" => q.empty = Some(text(v, "empty")?),
            _ => return Err(unknown_key(e, &QUERY_KEYS)),
        }
    }
    // Cross-key rules.
    let vat = view_at.unwrap_or(root);
    if q.view == ViewKind::Tasks && kind != RowKind::Tasks {
        return Err(BlockError::at(
            vat,
            "view: tasks needs `from: tasks` or `from: view:<name>`",
        ));
    }
    let has_agg = q
        .columns
        .iter()
        .any(|c| matches!(c.kind, ColumnKind::Agg(..)));
    let has_field = q
        .columns
        .iter()
        .any(|c| matches!(c.kind, ColumnKind::Field(_)));
    match q.view {
        ViewKind::List | ViewKind::Tasks => {
            if has_agg {
                return Err(BlockError::at(
                    columns_at.unwrap_or(root),
                    "aggregates need view: table or chart with group, or view: count",
                ));
            }
            if q.view == ViewKind::Tasks && q.group.is_some() {
                // grouped task lists are allowed: the rows keep their checkboxes
            }
        }
        ViewKind::Table => {
            if q.group.is_some() {
                if has_field {
                    return Err(BlockError::at(
                        columns_at.unwrap_or(root),
                        "with group, a table shows the group and aggregates such as count or sum(size), not fields",
                    ));
                }
            } else if has_agg {
                return Err(BlockError::at(
                    columns_at.unwrap_or(root),
                    "aggregates in a table need `group`",
                ));
            }
        }
        ViewKind::Count => {
            if q.group.is_some() {
                return Err(BlockError::at(
                    group_at.unwrap_or(root),
                    "view: count shows one number; remove `group` or use view: table",
                ));
            }
            if has_field || q.columns.len() > 1 {
                return Err(BlockError::at(
                    columns_at.unwrap_or(root),
                    "view: count takes at most one aggregate, such as `count` or `sum(size)`",
                ));
            }
        }
        ViewKind::Chart => {
            if q.group.is_none() {
                return Err(BlockError::at(
                    vat,
                    "view: chart needs `group`, such as group: due:week",
                ));
            }
            if has_field {
                return Err(BlockError::at(
                    columns_at.unwrap_or(root),
                    "a chart plots an aggregate such as `count` or `sum(size)`, not a field",
                ));
            }
            if q.columns.len() > 1 {
                return Err(BlockError::at(
                    columns_at.unwrap_or(root),
                    "a chart plots one aggregate",
                ));
            }
        }
    }
    match (q.view, chart_at) {
        (ViewKind::Chart, Some(e)) => q.chart = Some(parse_chart_def(&e.value)?),
        (ViewKind::Chart, None) => {
            return Err(BlockError::at(
                vat,
                "view: chart needs `chart:` with a type, such as chart: { type: bar }",
            ));
        }
        (_, Some(e)) => return Err(BlockError::at_key(e, "`chart` only applies to view: chart")),
        (_, None) => {}
    }
    Ok(q)
}

fn text(v: &Yaml, what: &str) -> Result<String, BlockError> {
    scalar_text(v).ok_or_else(|| BlockError::at(v, format!("{what} must be text")))
}

fn parse_source(v: &Yaml) -> Result<Source, BlockError> {
    let Some(word) = v.as_str() else {
        return Err(BlockError::at(
            v,
            "from must be notes, tasks, links, tags, headings or view:<name>",
        ));
    };
    if let Some(name) = word.strip_prefix("view:") {
        let name = name.trim();
        if name.is_empty() || name.len() > 100 || name.chars().any(|c| c.is_control()) {
            return Err(BlockError::at(
                v,
                "view: needs the name of a saved task view, such as view:today",
            ));
        }
        return Ok(Source::View(name.to_string()));
    }
    let kind = match word.trim() {
        "notes" => RowKind::Notes,
        "tasks" => RowKind::Tasks,
        "links" => RowKind::Links,
        "tags" => RowKind::Tags,
        "headings" => RowKind::Headings,
        other => {
            let hint = match closest(other, &SOURCES) {
                Some(k) => format!("; did you mean `{k}`?"),
                None => String::new(),
            };
            return Err(BlockError::at(
                v,
                format!(
                    "unknown source `{other}`{hint} The sources are notes, tasks, links, tags, headings and view:<name>."
                ),
            ));
        }
    };
    Ok(Source::Rows(kind))
}

/// Resolve a field name against the source; the error names the closest field.
fn field_ref(name: &str, kind: RowKind, line: u32, col: u32) -> Result<FieldRef, BlockError> {
    if let Some(key) = name.strip_prefix("props.") {
        if kind != RowKind::Notes {
            return Err(BlockError::new(
                line,
                col,
                format!(
                    "only notes have properties; `{name}` does not apply to {}",
                    kind.word()
                ),
            ));
        }
        if key.is_empty() || key.len() > 64 || key.chars().any(|c| c.is_control()) {
            return Err(BlockError::new(
                line,
                col,
                "props.<key> needs the name of a frontmatter property",
            ));
        }
        return Ok(FieldRef::Prop(key.to_string()));
    }
    match kind.lookup(name) {
        Some(i) => Ok(FieldRef::Std(i)),
        None => {
            let names: Vec<&str> = kind.fields().iter().map(|f| f.name).collect();
            let msg = match closest(name, &names) {
                Some(k) => format!("{} has no field `{name}`; did you mean `{k}`?", kind.word()),
                None => format!(
                    "{} has no field `{name}`; the fields are {}",
                    kind.word(),
                    names.join(", ")
                ),
            };
            Err(BlockError::new(line, col, msg))
        }
    }
}

fn parse_where(v: &Yaml, kind: RowKind) -> Result<Vec<Cond>, BlockError> {
    let Some(entries) = v.as_map() else {
        return Err(BlockError::at(
            v,
            "where is a mapping of field to condition, such as `status: open`",
        ));
    };
    let mut out = Vec::new();
    for e in entries {
        out.push(match e.key.as_str() {
            "and" => Cond::And(where_list(&e.value, kind)?),
            "or" => Cond::Or(where_list(&e.value, kind)?),
            "not" => match &e.value.value {
                YamlValue::Map(_) => {
                    let conds = parse_where(&e.value, kind)?;
                    if conds.is_empty() {
                        return Err(BlockError::at(
                            &e.value,
                            "`not:` needs a condition, such as `not: { tags: draft }`",
                        ));
                    }
                    Cond::Not(Box::new(Cond::And(conds)))
                }
                YamlValue::Seq(_) => Cond::Not(Box::new(Cond::And(where_list(&e.value, kind)?))),
                _ => {
                    return Err(BlockError::at(
                        &e.value,
                        "not: takes a condition or a list of conditions",
                    ));
                }
            },
            name => {
                let field = field_ref(name, kind, e.line, e.col)?;
                let (op, arg) = parse_condition(&field, kind, &e.value)?;
                Cond::Test { field, op, arg }
            }
        });
    }
    Ok(out)
}

fn where_list(v: &Yaml, kind: RowKind) -> Result<Vec<Cond>, BlockError> {
    let Some(items) = v.as_seq() else {
        return Err(BlockError::at(
            v,
            "and, or and not take a list of conditions, each a mapping like `status: open`",
        ));
    };
    if items.is_empty() {
        return Err(BlockError::at(v, "this list of conditions is empty"));
    }
    let mut out = Vec::new();
    for it in items {
        let conds = parse_where(it, kind)?;
        if conds.is_empty() {
            return Err(BlockError::at(
                it,
                "a condition is empty; name a field, such as `status: open`",
            ));
        }
        out.push(Cond::And(conds));
    }
    Ok(out)
}

fn parse_condition(field: &FieldRef, kind: RowKind, v: &Yaml) -> Result<(Op, Arg), BlockError> {
    let ty = field.ty(kind);
    match &v.value {
        YamlValue::Map(entries) => {
            if entries.len() != 1 {
                return Err(BlockError::at(
                    v,
                    "a condition has one operator; combine several with `and:` or `or:`",
                ));
            }
            let e = &entries[0];
            let Some(op) = op_from(&e.key) else {
                let msg = match closest(&e.key, &OPS) {
                    Some(k) => format!("unknown operator `{}`; did you mean `{k}`?", e.key),
                    None => format!(
                        "unknown operator `{}`; the operators are {}",
                        e.key,
                        OPS.join(", ")
                    ),
                };
                return Err(BlockError::at_key(e, msg));
            };
            if !op_allowed(ty, op) {
                return Err(BlockError::at_key(
                    e,
                    format!(
                        "`{}` does not apply to {} fields (`{}`)",
                        op_word(op),
                        ty.word(),
                        field.name(kind)
                    ),
                ));
            }
            Ok((op, build_arg(field, kind, op, &e.value)?))
        }
        YamlValue::Seq(_) => {
            if !op_allowed(ty, Op::In) {
                return Err(BlockError::at(
                    v,
                    format!(
                        "a list does not apply to {} fields (`{}`)",
                        ty.word(),
                        field.name(kind)
                    ),
                ));
            }
            Ok((Op::In, build_arg(field, kind, Op::In, v)?))
        }
        YamlValue::Null => Err(BlockError::at(
            v,
            format!(
                "`{}` needs a value; to test for a missing value use `{{ exists: false }}`",
                field.name(kind)
            ),
        )),
        _ => {
            if !op_allowed(ty, Op::Is) {
                return Err(BlockError::at(
                    v,
                    format!(
                        "`{}` cannot be compared with a plain value",
                        field.name(kind)
                    ),
                ));
            }
            Ok((Op::Is, build_arg(field, kind, Op::Is, v)?))
        }
    }
}

enum One {
    T(String),
    N(f64),
    B(bool),
    D(DateExpr),
}

fn one(field: &FieldRef, kind: RowKind, y: &Yaml) -> Result<One, BlockError> {
    let ty = field.ty(kind);
    let wrong = |what: &str| {
        BlockError::at(
            y,
            format!("`{}` takes {what}, not {}", field.name(kind), y.kind_name()),
        )
    };
    match ty {
        FieldType::Text | FieldType::List => match scalar_text(y) {
            Some(t) => Ok(One::T(fold_text(&t))),
            None => Err(wrong("text")),
        },
        FieldType::Num => match &y.value {
            YamlValue::Int(i) => Ok(One::N(*i as f64)),
            YamlValue::Float(f) => Ok(One::N(*f)),
            YamlValue::Str(s) => match (field.name(kind).as_str(), priority_number(s)) {
                ("priority", Some(n)) => Ok(One::N(n)),
                ("priority", None) => Err(BlockError::at(
                    y,
                    format!(
                        "`{s}` is not a priority; use highest, high, medium, low, lowest or a number from 1 to 5"
                    ),
                )),
                _ => Err(wrong("a number")),
            },
            _ => Err(wrong("a number")),
        },
        FieldType::Bool => match &y.value {
            YamlValue::Bool(b) => Ok(One::B(*b)),
            YamlValue::Str(s) if s == "true" || s == "false" => Ok(One::B(s == "true")),
            _ => Err(wrong("true or false")),
        },
        FieldType::Date | FieldType::DateTime => match &y.value {
            YamlValue::Str(s) => parse_date_expr(s)
                .map(One::D)
                .map_err(|m| BlockError::at(y, m)),
            _ => Err(wrong("a date such as 2026-10-29 or today+7d")),
        },
        FieldType::Any => match &y.value {
            YamlValue::Int(i) => Ok(One::N(*i as f64)),
            YamlValue::Float(f) => Ok(One::N(*f)),
            YamlValue::Bool(b) => Ok(One::B(*b)),
            YamlValue::Str(s) => Ok(One::T(fold_text(s))),
            _ => Err(wrong("a single value")),
        },
    }
}

fn many(field: &FieldRef, kind: RowKind, items: &[Yaml], at: &Yaml) -> Result<Arg, BlockError> {
    let mut ones = Vec::new();
    for it in items {
        ones.push(one(field, kind, it)?);
    }
    let first_kind = |o: &One| match o {
        One::T(_) => 0,
        One::N(_) => 1,
        One::B(_) => 2,
        One::D(_) => 3,
    };
    let Some(first) = ones.first() else {
        return Err(BlockError::at(at, "this list is empty"));
    };
    let k = first_kind(first);
    if ones.iter().any(|o| first_kind(o) != k) {
        return Err(BlockError::at(
            at,
            "the values of this list must all be of one kind",
        ));
    }
    Ok(match k {
        0 => Arg::Texts(
            ones.into_iter()
                .filter_map(|o| if let One::T(t) = o { Some(t) } else { None })
                .collect(),
        ),
        1 => Arg::Nums(
            ones.into_iter()
                .filter_map(|o| if let One::N(n) = o { Some(n) } else { None })
                .collect(),
        ),
        3 => Arg::Dates(
            ones.into_iter()
                .filter_map(|o| if let One::D(d) = o { Some(d) } else { None })
                .collect(),
        ),
        _ => {
            return Err(BlockError::at(
                at,
                "a list of true and false values makes no condition",
            ));
        }
    })
}

fn build_arg(field: &FieldRef, kind: RowKind, op: Op, v: &Yaml) -> Result<Arg, BlockError> {
    match op {
        Op::Exists | Op::Empty => match &v.value {
            YamlValue::Bool(b) => Ok(Arg::Flag(*b)),
            YamlValue::Null => Ok(Arg::Flag(true)),
            _ => Err(BlockError::at(
                v,
                format!("{} takes true or false", op_word(op)),
            )),
        },
        Op::Between => match v.as_seq() {
            Some(items) if items.len() == 2 => many(field, kind, items, v),
            _ => Err(BlockError::at(
                v,
                "between takes a list of two values, such as [2026-01-01, 2026-12-31]",
            )),
        },
        Op::In | Op::NotIn => match v.as_seq() {
            Some(items) => {
                if items.len() > 100 {
                    return Err(BlockError::at(
                        v,
                        "a list of more than 100 values is too long",
                    ));
                }
                many(field, kind, items, v)
            }
            None => many(field, kind, std::slice::from_ref(v), v),
        },
        Op::Matches => match scalar_text(v) {
            Some(p) => TextPattern::compile(&p)
                .map(Arg::Pattern)
                .map_err(|m| BlockError::at(v, format!("bad pattern: {m}"))),
            None => Err(BlockError::at(
                v,
                "matches takes a regular expression as text",
            )),
        },
        _ => {
            if v.as_seq().is_some() || v.as_map().is_some() {
                return Err(BlockError::at(
                    v,
                    format!("{} takes one value, not a {}", op_word(op), v.kind_name()),
                ));
            }
            Ok(match one(field, kind, v)? {
                One::T(t) => Arg::Text(t),
                One::N(n) => Arg::Num(n),
                One::B(b) => Arg::Bool(b),
                One::D(d) => Arg::Date(d),
            })
        }
    }
}

fn parse_sort(v: &Yaml, kind: RowKind) -> Result<Vec<SortKey>, BlockError> {
    let items: Vec<&Yaml> = match &v.value {
        YamlValue::Seq(items) => items.iter().collect(),
        _ => vec![v],
    };
    if items.len() > 8 {
        return Err(BlockError::at(v, "sort takes at most 8 fields"));
    }
    let mut out = Vec::new();
    for it in items {
        let Some(word) = it.as_str() else {
            return Err(BlockError::at(
                it,
                "sort is a list of field names; put - before a name to sort downwards",
            ));
        };
        let (descending, name) = match word.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, word),
        };
        out.push(SortKey {
            field: field_ref(name, kind, it.line, it.col)?,
            descending,
        });
    }
    Ok(out)
}

fn parse_group(v: &Yaml, kind: RowKind) -> Result<GroupSpec, BlockError> {
    let Some(word) = v.as_str() else {
        return Err(BlockError::at(
            v,
            "group takes one field, or a date field with a bucket, as in due:week",
        ));
    };
    let (name, bucket_word) = match word.rsplit_once(':') {
        Some((n, b)) => (n, Some(b)),
        None => (word, None),
    };
    let field = field_ref(name, kind, v.line, v.col)?;
    let ty = field.ty(kind);
    if ty == FieldType::List {
        return Err(BlockError::at(
            v,
            format!("cannot group by a list (`{name}`); use the `tags` source to count tags"),
        ));
    }
    let bucket = match bucket_word {
        None => None,
        Some(b) => {
            if !matches!(ty, FieldType::Date | FieldType::DateTime) {
                return Err(BlockError::at(
                    v,
                    format!(
                        "a bucket (`:{b}`) only applies to date fields, and `{name}` is {}",
                        ty.word()
                    ),
                ));
            }
            Some(match b {
                "day" => Bucket::Day,
                "week" => Bucket::Week,
                "month" => Bucket::Month,
                "year" => Bucket::Year,
                _ => {
                    return Err(BlockError::at(
                        v,
                        "a date bucket is day, week, month or year",
                    ));
                }
            })
        }
    };
    Ok(GroupSpec { field, bucket })
}

fn parse_agg(word: &str, kind: RowKind, y: &Yaml) -> Result<Option<ColumnKind>, BlockError> {
    let w = word.trim();
    // `count` is the aggregate, except in `tags`, whose own field is called `count`; there the
    // aggregate is written `count()`.
    if (w == "count" && kind.lookup("count").is_none()) || w == "count()" {
        return Ok(Some(ColumnKind::Agg(AggKind::Count, None)));
    }
    let Some((name, rest)) = w.split_once('(') else {
        return Ok(None);
    };
    let Some(arg) = rest.strip_suffix(')') else {
        return Ok(None);
    };
    let agg = match name.trim() {
        "sum" => AggKind::Sum,
        "min" => AggKind::Min,
        "max" => AggKind::Max,
        "avg" => AggKind::Avg,
        "count" if arg.trim().is_empty() => return Ok(Some(ColumnKind::Agg(AggKind::Count, None))),
        "count" => return Err(BlockError::at(y, "count takes no field; write `count`")),
        other => {
            let msg = match closest(other, &["count", "sum", "min", "max", "avg"]) {
                Some(k) => format!("unknown aggregate `{other}`; did you mean `{k}`?"),
                None => format!(
                    "unknown aggregate `{other}`; the aggregates are count, sum, min, max and avg"
                ),
            };
            return Err(BlockError::at(y, msg));
        }
    };
    let field = field_ref(arg.trim(), kind, y.line, y.col)?;
    if field.ty(kind) != FieldType::Num {
        return Err(BlockError::at(
            y,
            format!(
                "{}() needs a number field, and `{}` is {}",
                name.trim(),
                field.name(kind),
                field.ty(kind).word()
            ),
        ));
    }
    Ok(Some(ColumnKind::Agg(agg, Some(field))))
}

fn parse_columns(v: &Yaml, kind: RowKind) -> Result<Vec<Column>, BlockError> {
    let Some(items) = v.as_seq() else {
        return Err(BlockError::at(
            v,
            "columns is a list of fields or aggregates, such as [name, modified]",
        ));
    };
    if items.len() > 12 {
        return Err(BlockError::at(v, "columns takes at most 12 entries"));
    }
    let mut out = Vec::new();
    for it in items {
        let (word, label) = match &it.value {
            YamlValue::Str(s) => (s.clone(), None),
            YamlValue::Map(entries) => {
                let mut field = None;
                let mut label = None;
                for e in entries {
                    match e.key.as_str() {
                        "field" => field = Some(text(&e.value, "field")?),
                        "label" => label = Some(text(&e.value, "label")?),
                        _ => return Err(unknown_key(e, &["field", "label"])),
                    }
                }
                match field {
                    Some(f) => (f, label),
                    None => {
                        return Err(BlockError::at(
                            it,
                            "a column mapping needs `field:`, as in { field: due, label: Due }",
                        ));
                    }
                }
            }
            _ => {
                return Err(BlockError::at(
                    it,
                    "a column is a field name, an aggregate, or { field: ..., label: ... }",
                ));
            }
        };
        let kind_of = match parse_agg(&word, kind, it)? {
            Some(k) => k,
            None => ColumnKind::Field(field_ref(word.trim(), kind, it.line, it.col)?),
        };
        out.push(Column {
            kind: kind_of,
            label,
        });
    }
    Ok(out)
}

fn parse_chart_def(v: &Yaml) -> Result<ChartDef, BlockError> {
    let Some(entries) = v.as_map() else {
        return Err(BlockError::at(
            v,
            "chart is a mapping such as { type: bar }",
        ));
    };
    let mut def = ChartDef {
        chart_type: ChartType::Bar,
        x: Axis::default(),
        y: Axis::default(),
        title: None,
        legend: Legend::Auto,
        height: 240,
    };
    let mut have_type = false;
    for e in entries {
        let w = &e.value;
        match e.key.as_str() {
            "type" => {
                def.chart_type = match w.as_str() {
                    Some("bar") => ChartType::Bar,
                    Some("line") => ChartType::Line,
                    Some("area") => ChartType::Area,
                    Some("pie") => ChartType::Pie,
                    _ => return Err(BlockError::at(w, "a query chart is bar, line, area or pie")),
                };
                have_type = true;
            }
            "x" => def.x = axis_from(w)?,
            "y" => def.y = axis_from(w)?,
            "title" => def.title = Some(text(w, "title")?),
            "legend" => {
                def.legend = match w.as_str() {
                    Some("auto") => Legend::Auto,
                    Some("top") => Legend::Top,
                    Some("bottom") => Legend::Bottom,
                    Some("none") => Legend::None,
                    _ => {
                        return Err(BlockError::at(
                            w,
                            "legend must be auto, top, bottom or none",
                        ));
                    }
                }
            }
            "height" => {
                let h = number(w, "height")?;
                if h.fract() != 0.0 || !(120.0..=800.0).contains(&h) {
                    return Err(BlockError::at(
                        w,
                        "height must be a whole number from 120 to 800",
                    ));
                }
                def.height = h as u32;
            }
            _ => {
                return Err(unknown_key(
                    e,
                    &["type", "x", "y", "title", "legend", "height"],
                ));
            }
        }
    }
    if !have_type {
        return Err(BlockError::at(
            v,
            "chart needs `type`: bar, line, area or pie",
        ));
    }
    Ok(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "from: tasks\nwhere:\n  status: open\n  due: { before: today+7d }\n  tags: { contains: work }\nsort: [due, -priority]\ngroup: due:week\nlimit: 100\nview: tasks\n";

    fn q(src: &str) -> Query {
        parse_query(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
    }

    fn err(src: &str) -> BlockError {
        match parse_query(src) {
            Ok(_) => panic!("{src:?} should fail"),
            Err(e) => e,
        }
    }

    #[test]
    fn the_example_of_the_specification_parses() {
        let x = q(EXAMPLE);
        assert_eq!(x.source, Source::Rows(RowKind::Tasks));
        assert_eq!(x.filter.len(), 3);
        assert_eq!(x.sort.len(), 2);
        assert!(x.sort[1].descending);
        assert_eq!(
            x.group,
            Some(GroupSpec {
                field: FieldRef::Std(super::super::schema::task::DUE),
                bucket: Some(Bucket::Week)
            })
        );
        assert_eq!(x.limit, 100);
        assert_eq!(x.view, ViewKind::Tasks);
    }

    #[test]
    fn defaults_are_a_list_of_two_hundred() {
        let x = q("from: notes");
        assert_eq!(x.limit, DEFAULT_LIMIT);
        assert_eq!(x.view, ViewKind::List);
        assert!(
            x.filter.is_empty() && x.sort.is_empty() && x.group.is_none() && x.columns.is_empty()
        );
        assert_eq!(q("from: notes\nlimit: 5000").limit, 5000);
    }

    #[test]
    fn from_is_required_and_an_unknown_key_names_the_closest_known_key() {
        let e = err("where:\n  status: open\n");
        assert!(e.message.contains("`from` is required"), "{e}");
        let e = err("frm: notes\n");
        assert!(e.message.contains("did you mean `from`"), "{e}");
        assert_eq!((e.line, e.col), (1, 1));
        let e = err("from: notes\nwher:\n  name: x\n");
        assert_eq!((e.line, e.col), (2, 1));
        assert!(e.message.contains("did you mean `where`"), "{e}");
        let e = err("from: notes\nsrt: [name]\n");
        assert!(e.message.contains("`sort`"), "{e}");
        assert!(err("").message.contains("from:"));
        assert!(err("- a\n").message.contains("mapping"));
    }

    #[test]
    fn sources_are_checked_and_view_names_are_read() {
        let e = err("from: task\n");
        assert_eq!((e.line, e.col), (1, 7));
        assert!(e.message.contains("did you mean `tasks`"), "{e}");
        assert_eq!(q("from: view:Today\n").source, Source::View("Today".into()));
        assert_eq!(
            q("from: view:Next 7 days\n").source,
            Source::View("Next 7 days".into())
        );
        assert!(
            err("from: \"view:\"\n")
                .message
                .contains("name of a saved task view")
        );
        for s in ["notes", "tasks", "links", "tags", "headings"] {
            q(&format!("from: {s}"));
        }
    }

    #[test]
    fn a_field_that_does_not_exist_for_the_source_is_an_error_at_the_key() {
        let e = err("from: notes\nwhere:\n  due: today\n");
        assert_eq!((e.line, e.col), (3, 3));
        assert!(e.message.contains("notes has no field `due`"), "{e}");
        let e = err("from: tasks\nwhere:\n  dueDate: today\n");
        assert!(e.message.contains("did you mean `due`"), "{e}");
        let e = err("from: tasks\nsort: [-prio]\n");
        assert_eq!((e.line, e.col), (2, 8));
        assert!(e.message.contains("did you mean `priority`"), "{e}");
        let e = err("from: tasks\nwhere:\n  props.x: 1\n");
        assert!(e.message.contains("only notes have properties"), "{e}");
        q("from: notes\nwhere:\n  props.status: draft\n");
    }

    #[test]
    fn a_value_of_the_wrong_type_is_an_error_at_the_value() {
        let e = err("from: notes\nwhere:\n  size: big\n");
        assert_eq!((e.line, e.col), (3, 9));
        assert!(e.message.contains("takes a number"), "{e}");
        let e = err("from: tasks\nwhere:\n  due: soon\n");
        assert_eq!((e.line, e.col), (3, 8));
        assert!(e.message.contains("is not a date"), "{e}");
        let e = err("from: tasks\nwhere:\n  done: maybe\n");
        assert!(e.message.contains("true or false"), "{e}");
        let e = err("from: tasks\nwhere:\n  priority: urgent\n");
        assert!(e.message.contains("not a priority"), "{e}");
        let e = err("from: notes\nwhere:\n  orphan: { starts_with: x }\n");
        assert!(
            e.message.contains("does not apply to true or false fields"),
            "{e}"
        );
        let e = err("from: notes\nwhere:\n  size: { contains: 3 }\n");
        assert_eq!((e.line, e.col), (3, 11));
        assert!(
            e.message
                .contains("`contains` does not apply to number fields"),
            "{e}"
        );
        let e = err("from: notes\nwhere:\n  name: { containz: a }\n");
        assert!(e.message.contains("did you mean `contains`"), "{e}");
        assert!(
            err("from: notes\nwhere:\n  name: { is: a, not: b }\n")
                .message
                .contains("one operator")
        );
        assert!(
            err("from: notes\nwhere:\n  name:\n")
                .message
                .contains("needs a value")
        );
    }

    #[test]
    fn every_operator_parses_for_a_field_that_allows_it() {
        let ok = [
            "name: x",
            "name: { is: x }",
            "name: { not: x }",
            "name: { in: [a, b] }",
            "name: { not_in: [a, b] }",
            "name: { contains: x }",
            "name: { starts_with: x }",
            "name: { ends_with: x }",
            "name: { matches: '^a.*z$' }",
            "name: { lt: m }",
            "name: { lte: m }",
            "name: { gt: m }",
            "name: { gte: m }",
            "name: { between: [a, f] }",
            "name: { exists: true }",
            "name: { empty: false }",
            "size: { between: [1, 9] }",
            "size: 5",
            "size: { gte: 5 }",
            "modified: { before: today }",
            "modified: { after: 2026-01-01 }",
            "modified: { between: [start_of_month, end_of_month] }",
            "orphan: true",
            "orphan: { not: true }",
            "tags: work",
            "tags: { contains: work }",
            "tags: { in: [a, b] }",
            "tags: [a, b]",
            "tags: { empty: true }",
            "props.status: { in: [draft, final] }",
            "props.rating: { gte: 3 }",
        ];
        for w in ok {
            q(&format!("from: notes\nwhere:\n  {w}\n"));
        }
        for w in [
            "priority: high",
            "priority: { gte: medium }",
            "due: { before: today+7d }",
            "due: { exists: false }",
            "done: true",
            "status: [open, done]",
            "tags: { contains: work/sub }",
            "recurrence: { exists: true }",
            "line: { lt: 10 }",
        ] {
            q(&format!("from: tasks\nwhere:\n  {w}\n"));
        }
    }

    #[test]
    fn matches_compiles_the_pattern_and_reports_a_bad_one_at_the_value() {
        let e = err("from: notes\nwhere:\n  name: { matches: '(unclosed' }\n");
        assert_eq!((e.line, e.col), (3, 20));
        assert!(e.message.starts_with("bad pattern"), "{e}");
        assert!(
            err(&format!(
                "from: notes\nwhere:\n  name: {{ matches: '{}' }}\n",
                "a".repeat(300)
            ))
            .message
            .contains("longer than 200")
        );
    }

    #[test]
    fn combinators_nest_and_must_hold_lists_of_conditions() {
        let x = q(
            "from: notes\nwhere:\n  and:\n    - name: a\n    - or:\n        - orphan: true\n        - size: { gt: 5 }\n  not:\n    tags: draft\n",
        );
        assert_eq!(x.filter.len(), 2);
        assert!(matches!(&x.filter[0], Cond::And(v) if v.len() == 2));
        assert!(matches!(&x.filter[1], Cond::Not(_)));
        q("from: notes\nwhere:\n  not:\n    - name: a\n    - size: 1\n");
        assert!(
            err("from: notes\nwhere:\n  and: name\n")
                .message
                .contains("list of conditions")
        );
        assert!(
            err("from: notes\nwhere:\n  or: []\n")
                .message
                .contains("empty")
        );
        assert!(
            err("from: notes\nwhere:\n  or:\n    - {}\n    - name: a\n")
                .message
                .contains("a condition is empty"),
            "an empty condition must not turn `or:` into match-everything"
        );
        assert!(
            err("from: notes\nwhere:\n  not: {}\n")
                .message
                .contains("`not:` needs a condition")
        );
        assert!(
            err("from: notes\nwhere:\n  not: true\n")
                .message
                .contains("not:")
        );
        assert!(
            err("from: notes\nwhere: name\n")
                .message
                .contains("mapping")
        );
    }

    #[test]
    fn between_and_in_check_their_lists() {
        assert!(
            err("from: notes\nwhere:\n  size: { between: [1] }\n")
                .message
                .contains("two values")
        );
        assert!(
            err("from: notes\nwhere:\n  size: { between: 1 }\n")
                .message
                .contains("two values")
        );
        assert!(
            err("from: notes\nwhere:\n  size: { in: [] }\n")
                .message
                .contains("empty")
        );
        assert!(
            err("from: notes\nwhere:\n  size: { lt: [1, 2] }\n")
                .message
                .contains("one value")
        );
        assert!(
            err("from: notes\nwhere:\n  name: { exists: maybe }\n")
                .message
                .contains("true or false")
        );
        q("from: notes\nwhere:\n  name: { in: x }\n");
    }

    #[test]
    fn sort_group_and_limit_are_checked() {
        let x = q("from: notes\nsort: [-modified, name]\ngroup: modified:month\n");
        assert_eq!(x.sort.len(), 2);
        assert_eq!(x.group.as_ref().and_then(|g| g.bucket), Some(Bucket::Month));
        q("from: notes\nsort: name\n");
        q("from: tasks\ngroup: status\n");
        assert!(
            err("from: notes\ngroup: tags\n")
                .message
                .contains("cannot group by a list")
        );
        assert!(
            err("from: notes\ngroup: name:week\n")
                .message
                .contains("only applies to date fields")
        );
        assert!(
            err("from: tasks\ngroup: due:decade\n")
                .message
                .contains("day, week, month or year")
        );
        assert!(err("from: notes\nlimit: 0\n").message.contains("1 to 5000"));
        assert!(
            err("from: notes\nlimit: 5001\n")
                .message
                .contains("1 to 5000")
        );
        assert!(
            err("from: notes\nlimit: 2.5\n")
                .message
                .contains("1 to 5000")
        );
        assert!(err("from: notes\nlimit: many\n").message.contains("number"));
        assert!(
            err("from: notes\nsort: [a, b, c, d, e, f, g, h, i]\n")
                .message
                .contains("at most 8")
        );
        let nine = format!("from: notes\nsort: [{}]\n", ["name"; 9].join(", "));
        assert!(err(&nine).message.contains("at most 8"));
    }

    #[test]
    fn columns_take_fields_aggregates_and_labels() {
        let x =
            q("from: notes\nview: table\ncolumns: [name, { field: modified, label: Changed }]\n");
        assert_eq!(x.columns.len(), 2);
        assert_eq!(x.columns[1].label.as_deref(), Some("Changed"));
        let x = q(
            "from: notes\nview: table\ngroup: folder\ncolumns: [count, sum(size), { field: avg(words), label: Words }, min(size), max(size)]\n",
        );
        assert_eq!(x.columns.len(), 5);
        assert!(matches!(
            &x.columns[1].kind,
            ColumnKind::Agg(AggKind::Sum, Some(_))
        ));
        assert!(
            err("from: notes\nview: table\ngroup: folder\ncolumns: [median(size)]\n")
                .message
                .contains("unknown aggregate")
        );
        assert!(
            err("from: notes\nview: table\ngroup: folder\ncolumns: [sum(name)]\n")
                .message
                .contains("needs a number field")
        );
        assert!(
            err("from: notes\nview: table\ngroup: folder\ncolumns: [count(size)]\n")
                .message
                .contains("count takes no field")
        );
        assert!(
            err("from: notes\nview: table\ncolumns: [nmae]\n")
                .message
                .contains("did you mean `name`")
        );
        assert!(
            err("from: notes\nview: table\ncolumns: [{ label: X }]\n")
                .message
                .contains("needs `field:`")
        );
        assert!(
            err("from: notes\nview: table\ncolumns: name\n")
                .message
                .contains("list")
        );
    }

    #[test]
    fn views_and_their_rules() {
        for v in ["list", "table", "count", "chart", "tasks"] {
            assert!(
                parse_query(&format!("from: tasks\nview: {v}\n")).is_ok() || v == "chart",
                "{v}"
            );
        }
        assert!(
            err("from: notes\nview: tasks\n")
                .message
                .contains("from: tasks")
        );
        assert!(
            err("from: notes\nview: cloud\n")
                .message
                .contains("list, table, count, chart or tasks")
        );
        assert!(
            err("from: notes\ncolumns: [count]\n")
                .message
                .contains("aggregates need")
        );
        assert!(
            err("from: notes\nview: table\ncolumns: [count]\n")
                .message
                .contains("need `group`")
        );
        assert!(
            err("from: notes\nview: table\ngroup: folder\ncolumns: [name]\n")
                .message
                .contains("not fields")
        );
        q("from: notes\nview: count\ncolumns: [sum(size)]\n");
        q("from: notes\nview: count\n");
        assert!(
            err("from: notes\nview: count\ngroup: folder\n")
                .message
                .contains("one number")
        );
        assert!(
            err("from: notes\nview: count\ncolumns: [name]\n")
                .message
                .contains("at most one aggregate")
        );
        q("from: view:Today\nview: tasks\n");
    }

    #[test]
    fn chart_views_need_a_group_a_type_and_one_aggregate() {
        let x = q(
            "from: tasks\nview: chart\ngroup: due:week\ncolumns: [count]\nchart: { type: bar, x: { label: Week }, y: { label: Tasks, min: 0 }, title: Open }\n",
        );
        let c = x.chart.expect("chart");
        assert_eq!(c.chart_type, ChartType::Bar);
        assert_eq!(c.x.label.as_deref(), Some("Week"));
        assert_eq!(c.y.min, Some(0.0));
        q("from: notes\nview: chart\ngroup: folder\nchart: { type: pie }\n");
        assert!(
            err("from: notes\nview: chart\nchart: { type: bar }\n")
                .message
                .contains("needs `group`")
        );
        assert!(
            err("from: notes\nview: chart\ngroup: folder\n")
                .message
                .contains("needs `chart:`")
        );
        assert!(
            err("from: notes\nview: chart\ngroup: folder\nchart: { title: T }\n")
                .message
                .contains("needs `type`")
        );
        assert!(
            err("from: notes\nview: chart\ngroup: folder\nchart: { type: scatter }\n")
                .message
                .contains("bar, line, area or pie")
        );
        assert!(
            err("from: notes\nview: chart\ngroup: folder\ncolumns: [name]\nchart: { type: bar }\n")
                .message
                .contains("not a field")
        );
        assert!(err("from: notes\nview: chart\ngroup: folder\ncolumns: [count, sum(size)]\nchart: { type: bar }\n").message.contains("one aggregate"));
        let e = err("from: notes\nchart: { type: bar }\n");
        assert!(e.message.contains("only applies to view: chart"), "{e}");
        assert_eq!((e.line, e.col), (2, 1));
    }

    #[test]
    fn title_alt_and_empty_are_text() {
        let x = q("from: notes\ntitle: Recent\nalt: Recent notes\nempty: Nothing yet\n");
        assert_eq!(
            (x.title.as_deref(), x.alt.as_deref(), x.empty.as_deref()),
            (Some("Recent"), Some("Recent notes"), Some("Nothing yet"))
        );
        assert!(
            err("from: notes\ntitle: [a]\n")
                .message
                .contains("title must be text")
        );
    }

    #[test]
    fn yaml_errors_keep_their_line_and_column() {
        let e = err("from: notes\nfrom: tasks\n");
        assert_eq!((e.line, e.col), (2, 1));
        assert!(e.message.contains("duplicate key"));
        assert!(err("from: &x notes\n").message.contains("anchors"));
        assert!(
            err(&format!("from: notes\ntitle: {}\n", "x".repeat(17_000)))
                .message
                .contains("16 KB")
        );
    }

    #[test]
    fn hostile_input_never_panics() {
        let pieces = [
            "from: ",
            "notes",
            "tasks",
            "\n",
            "where:",
            "  ",
            "name: ",
            "{ ",
            " }",
            "[",
            "]",
            ",",
            "is: ",
            "in: ",
            "between: ",
            "matches: ",
            "'",
            "(",
            "today+",
            "7d",
            "sort: ",
            "-",
            "group: ",
            "due:week",
            "limit: ",
            "99999",
            "columns: ",
            "count",
            "sum(",
            ")",
            "view: ",
            "chart: ",
            "type: bar",
            "and:",
            "or:",
            "not:",
            "- ",
            "props.x",
            "é",
        ];
        let mut state: u64 = 0xBEEF_0123_4567_89AB;
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..(state % 40 + 1) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push_str(pieces[(state % pieces.len() as u64) as usize]);
            }
            let _ = parse_query(&s);
        }
    }
}
