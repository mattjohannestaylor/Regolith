//! Query blocks (6.18.7, REQ-QRY-1 to REQ-QRY-14): the language, its data and its evaluator.

mod data;
mod dates;
mod eval;
mod schema;
mod spec;
pub use spec::{parse_query_with_default, query_from_yaml_with_default};

pub use data::{
    HeadingItem, IndexData, LinkItem, MemoryData, NoteRow, QueryData, TagItem, TaskItem, is_open,
    tag_items,
};
pub use dates::{
    Anchor, Clock, DateExpr, OffsetUnit, Resolved, add_months, date_from_days, days_from_date,
    days_in_month, parse_date_expr, resolve, resolve_day,
};
pub use eval::{
    Budget, Cell, DEFAULT_TIME_BUDGET, MAX_SCAN, QueryResult, ResultGroup, ResultRow, RowTarget,
    day_of, evaluate,
};
pub use schema::{FieldDef, FieldType, RowKind, Value, priority_number};
pub use schema::{HEADING_FIELDS, LINK_FIELDS, NOTE_FIELDS, TAG_FIELDS, TASK_FIELDS};
pub use schema::{
    heading as heading_field, link as link_field, note as note_field, tag as tag_field,
    task as task_field,
};
pub use spec::{
    AggKind, Arg, Bucket, ChartDef, Column, ColumnKind, Cond, DEFAULT_LIMIT, FieldRef, GroupSpec,
    MAX_LIMIT, Op, Query, SortKey, Source, ViewKind, parse_query, query_from_yaml,
};
