//! `regolith-markdown-base`: Obsidian Bases (`.base`) support — pure parser, schema, expression
//! language, evaluator, date/duration/regex functions, summaries, view models, CSV/TSV and
//! minimal span edits.
//!
//! The crate is headless and pure: it does no filesystem access, no network access, no process or
//! clock reads (the clock, local offset, `this` path, random seed and cancellation flag are
//! injected through [`EvalContext`]), and it never writes a file. Reading a `<details>` note or
//! saving a base is the workspace/session layer's job. A `.base` file is never parsed and
//! serialized back as a whole (P2): [`edit`] turns semantic actions into byte-range [`Patch`]es
//! against the original source, preserving comments, quoting style, CRLF endings and unknown keys.
//!
//! Layout mirrors the ticket (§3.2): [`yaml`] (span-preserving YAML), [`schema`] (typed model and
//! diagnostics), [`expr`] (expression lexer/parser/AST), [`value`] (runtime values, dates,
//! durations, regex helpers), [`data`] (`BaseData`, `IndexBaseData`, `MemoryData`), [`eval`]
//! (evaluator/functions), [`formula`] (dependency graph/cycles), [`plan`] (pipeline and results),
//! [`view`] (table/cards/list/kanban pure models), [`csv`] and [`edit`].
//!
//! Licence: AGPL-3.0-or-later. Security: YAML and expressions from notes/vaults are untrusted;
//! limits in [`yaml`] and [`eval`] bound parsing, aliases, regex and evaluation work. HTML values
//! are passed through `blocks::sanitize_html` by the UI/print layer (this crate has no UI and does
//! not depend on `blocks`); remote URLs/images are never fetched.

#![forbid(unsafe_code)]

pub mod csv;
pub mod data;
pub mod edit;
pub mod eval;
pub mod expr;
pub mod formula;
pub mod plan;
pub mod schema;
pub mod value;
pub mod view;
pub mod yaml;

pub use csv::{CsvOptions, LineEnding, result_csv, result_tsv, to_csv, to_tsv};
pub use data::{
    BaseData, BaseSnapshot, FileCategory, FileRecord, IndexBaseData, LinkTarget, MemoryData,
};
pub use edit::{
    EditAction, EditError, EditResult, EditScalar, FilterTarget, Patch, SortInput, apply_edit,
    apply_edit_with_doc, apply_patch, apply_patches, new_base_template, plan_edit,
    plan_edit_with_doc,
};
pub use eval::{
    DEFAULT_MAX_RECURSION, DEFAULT_MAX_ROWS, DEFAULT_MAX_STEPS, DEFAULT_MAX_TIME_MS, EvalBudget,
    EvalClock, EvalContext, EvalError, EvalLimits, Evaluator, RowEvaluator, eval_expression,
    evaluate_formula_for_all, global_function_names, method_names, property_value_to_value,
    property_value_to_value_zoned, validate_expression,
};
pub use expr::{BinaryOp, Expr, ExprError, ExprKind, ObjectField, UnaryOp, parse_expr};
pub use formula::{CompiledDoc, CompiledFormula, CompiledSummary, compile_doc, is_builtin_summary};
pub use plan::{
    BaseResult, Cell, EvaluateOptions, GroupResult, ResultCacheKey, ResultColumn, ResultRow,
    SummaryResult, evaluate_for_embed, evaluate_prepared, evaluate_source, evaluate_summary_value,
};
pub use schema::{
    BaseDoc, BaseView, Diagnostic, Direction, FilterNode, FilterOp, FormulaDef, GroupOrderValue,
    GroupSpec, ImageFit, ListMarkers, PropertyConfig, PropertyRoot, RowHeight, Severity, SortSpec,
    SummaryDef, SummaryRef, ViewLayout, ViewType, canonical_property_id, parse_base_doc,
    parse_property_id,
};
pub use value::{
    DateValue, DurationValue, LinkValue, RegexValue, Value, compile_js_regex, display_text,
    escape_html, loose_eq, parse_date, parse_date_zoned, parse_duration, strict_eq, truthy,
};
pub use view::{
    CardModel, CardsView, CellKind, Cover, CssColor, GroupModel, ImageSource, KanbanColumnModel,
    KanbanMove, KanbanView, ListItemModel, ListView, TableColumnModel, TableRowModel, TableView,
    ViewCell, ViewField, ViewSurface, build_surface, cards_view, format_value, kanban_move_for,
    kanban_view, list_view, parse_css_color, safe_image_source, table_view, view_for_result,
};
pub use yaml::{
    LineCol, SourceMap, Span, YAML_MAX_ALIASES, YAML_MAX_BYTES, YAML_MAX_DEPTH,
    YAML_MAX_EXPANDED_NODES, YAML_MAX_LINE_BYTES, YAML_MAX_NODES, YamlEntry, YamlError, YamlKind,
    YamlNode, parse_yaml,
};

#[cfg(test)]
mod purity {
    /// `base` is a pure library: no filesystem, network, process or clock access. Source-scan guard
    /// mirroring the `blocks` purity test; a future dependency on those modules fails here first.
    #[test]
    fn base_crate_source_has_no_io_network_process_or_clock_calls() {
        let sources = [
            ("yaml.rs", include_str!("yaml.rs")),
            ("schema.rs", include_str!("schema.rs")),
            ("expr.rs", include_str!("expr.rs")),
            ("value.rs", include_str!("value.rs")),
            ("data.rs", include_str!("data.rs")),
            ("formula.rs", include_str!("formula.rs")),
            ("eval.rs", include_str!("eval.rs")),
            ("plan.rs", include_str!("plan.rs")),
            ("view.rs", include_str!("view.rs")),
            ("csv.rs", include_str!("csv.rs")),
            ("edit.rs", include_str!("edit.rs")),
        ];
        for (name, src) in sources {
            for bad in [
                "std::fs",
                "std::net",
                "std::process",
                "std::time",
                "std::env",
                "Command::new",
                "File::open",
                "TcpStream",
                "UdpSocket",
                "jiff::Zoned::now",
                "SystemTime::now",
            ] {
                assert!(
                    !src.contains(bad),
                    "{name} contains forbidden I/O/clock token {bad:?}: base must stay pure"
                );
            }
        }
    }
}
