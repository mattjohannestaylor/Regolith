//! Expression evaluator, property resolution and the full Bases function/method table.
//!
//! The evaluator is pure: it reads a [`BaseSnapshot`], the compiled document and an injected
//! [`EvalContext`] (clock, UTC offset, `this` path, random seed, limits and an optional
//! cancellation flag). It does no I/O, no network access and no clock reads for values; only a
//! monotonic deadline enforces the time budget. Every evaluation is bounded by step, time and
//! recursion budgets and is cancellable; errors are values
//! ([`EvalError`]) that callers turn into cell diagnostics rather than panics.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use regolith_markdown_syntax::PropertyValue;

use crate::data::{BaseSnapshot, FileCategory, FileRecord};
use crate::expr::{BinaryOp, Expr, ExprKind, ObjectField, UnaryOp, formula_references, parse_expr};
use crate::formula::CompiledDoc;
use crate::schema::{BaseDoc, PropertyRoot, parse_property_id};
use crate::value::{
    DateValue, DurationValue, LinkValue, RegexValue, Value, compare_values, compile_js_regex,
    display_text, escape_html, is_type, js_number_to_string, js_replacement_to_rust, loose_eq,
    offset_secs_at, parse_date_zoned, parse_duration, parse_number_string, strict_eq, to_js_string,
    to_number, truthy, utf16_len, utf16_slice, utf16_unit_at,
};
use crate::yaml::{YamlKind, YamlNode, parse_yaml};

/// Default step budget per entire evaluation.
pub const DEFAULT_MAX_STEPS: u64 = 2_000_000;
/// Default row cap (a larger vault is truncated with a diagnostic).
pub const DEFAULT_MAX_ROWS: usize = 200_000;
/// Default expression recursion depth.
pub const DEFAULT_MAX_RECURSION: u32 = 64;
/// Default cap on diagnostics collected per evaluation.
pub const DEFAULT_MAX_DIAGNOSTICS: usize = 200;
/// Default soft time budget per evaluation, in milliseconds.
pub const DEFAULT_MAX_TIME_MS: u64 = 2_000;
/// Longest string `repeat()` may produce, in bytes, to bound memory.
pub const MAX_STRING_BYTES: usize = 1_000_000;

/// Limits applied to one evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalLimits {
    /// Maximum evaluator steps (expression nodes, builtin calls, callback iterations, rows).
    pub max_steps: u64,
    /// Maximum rows evaluated (the rest are skipped with a partial-result diagnostic).
    pub max_rows: usize,
    /// Maximum expression/formula/callback recursion depth.
    pub max_recursion: u32,
    /// Maximum diagnostics retained.
    pub max_diagnostics: usize,
    /// Soft elapsed-time budget in milliseconds (0 stops at the first tick).
    pub max_time_ms: u64,
}

impl Default for EvalLimits {
    fn default() -> Self {
        EvalLimits {
            max_steps: DEFAULT_MAX_STEPS,
            max_rows: DEFAULT_MAX_ROWS,
            max_recursion: DEFAULT_MAX_RECURSION,
            max_diagnostics: DEFAULT_MAX_DIAGNOSTICS,
            max_time_ms: DEFAULT_MAX_TIME_MS,
        }
    }
}

/// Injected evaluation context: clock, local offset, `this` file, random seed, limits and cancel.
#[derive(Clone, Debug)]
pub struct EvalContext {
    /// Current instant in milliseconds since the Unix epoch (`now()`).
    pub now_ms: i64,
    /// Local UTC offset used for civil date fields, `today()`, and date parsing without a zone.
    pub offset_secs: i32,
    /// Optional injected time zone for DST-correct local civil dates and calendar arithmetic.
    /// When `None`, `offset_secs` is a fixed offset (used by deterministic tests and callers that
    /// only know a numeric offset).
    pub timezone: Option<jiff::tz::TimeZone>,
    /// The file `this` refers to: the base file in a Base tab, the containing note in an embed or
    /// inline base block.
    pub this_path: Option<String>,
    /// Seed for `random()`; reseeded per view load, deterministic for tests.
    pub random_seed: u64,
    /// Limits.
    pub limits: EvalLimits,
    /// Optional cancellation flag polled on every step.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Optional injected monotonic clock for the soft time budget (the crate reads no clock).
    pub clock: Option<EvalClock>,
}

impl Default for EvalContext {
    fn default() -> Self {
        EvalContext {
            now_ms: 0,
            offset_secs: 0,
            timezone: None,
            this_path: None,
            random_seed: 0x5eed_1234_abcd_ef01,
            limits: EvalLimits::default(),
            cancel: None,
            clock: None,
        }
    }
}

impl EvalContext {
    /// Build a context with a fixed clock and seed (the usual test constructor).
    pub fn fixed(now_ms: i64, offset_secs: i32) -> EvalContext {
        EvalContext {
            now_ms,
            offset_secs,
            ..EvalContext::default()
        }
    }

    /// Build a context with an injected time zone and the local offset at `now_ms`.
    pub fn zoned(now_ms: i64, zone: jiff::tz::TimeZone) -> EvalContext {
        let offset_secs = crate::value::offset_secs_at(&zone, now_ms);
        EvalContext {
            now_ms,
            offset_secs,
            timezone: Some(zone),
            ..EvalContext::default()
        }
    }
}

/// Shared step budget and cancellation for one evaluation.
#[derive(Debug)]
pub struct EvalBudget {
    steps: Cell<u64>,
    max_steps: u64,
    cancel: Option<Arc<AtomicBool>>,
    clock: Option<EvalClock>,
    max_time_ms: u64,
}

impl EvalBudget {
    /// New budget with the default time limit (no clock unless one is supplied by the caller).
    pub fn new(max_steps: u64, cancel: Option<Arc<AtomicBool>>) -> EvalBudget {
        EvalBudget::with_time_limit(max_steps, cancel, DEFAULT_MAX_TIME_MS, None)
    }

    /// New budget with an explicit soft time limit in milliseconds and an optional injected
    /// monotonic clock returning elapsed milliseconds. A limit of 0 stops at the first tick.
    pub fn with_time_limit(
        max_steps: u64,
        cancel: Option<Arc<AtomicBool>>,
        max_time_ms: u64,
        clock: Option<EvalClock>,
    ) -> EvalBudget {
        EvalBudget {
            steps: Cell::new(0),
            max_steps,
            cancel,
            clock,
            max_time_ms,
        }
    }

    /// Charge one step (or `n`).
    pub fn tick(&self, n: u64) -> Result<(), EvalError> {
        if let Some(flag) = &self.cancel
            && flag.load(Ordering::Relaxed)
        {
            return Err(EvalError::Cancelled);
        }
        if self.max_time_ms == 0
            || self
                .clock
                .as_ref()
                .is_some_and(|clock| clock.elapsed_ms() >= self.max_time_ms)
        {
            return Err(EvalError::TimeBudgetExceeded);
        }
        let next = self.steps.get().saturating_add(n);
        if next > self.max_steps {
            return Err(EvalError::BudgetExceeded);
        }
        self.steps.set(next);
        Ok(())
    }

    /// Steps used so far.
    pub fn steps(&self) -> u64 {
        self.steps.get()
    }
}

/// An injected monotonic elapsed-millisecond clock for the soft time budget.
#[derive(Clone)]
pub struct EvalClock {
    elapsed_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl EvalClock {
    /// Wrap a closure returning elapsed milliseconds since the start of the evaluation.
    pub fn new(f: impl Fn() -> u64 + Send + Sync + 'static) -> EvalClock {
        EvalClock {
            elapsed_ms: Arc::new(f),
        }
    }

    /// Elapsed milliseconds.
    pub fn elapsed_ms(&self) -> u64 {
        (self.elapsed_ms)()
    }
}

impl std::fmt::Debug for EvalClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvalClock").finish_non_exhaustive()
    }
}

/// An evaluation error. Normal expression/type/function errors become cell diagnostics; `Budget`
/// and `Cancelled` stop the whole evaluation with a partial result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvalError {
    /// A message for a cell, filter or formula.
    Message(String),
    /// A call to a name that is not a built-in function.
    UnknownFunction {
        /// The called name.
        name: String,
        /// A nearby built-in, when one is close enough.
        suggestion: Option<String>,
    },
    /// A method/type error.
    Type(String),
    /// The step budget ran out.
    BudgetExceeded,
    /// The soft elapsed-time budget ran out.
    TimeBudgetExceeded,
    /// The injected cancellation flag was set.
    Cancelled,
}

impl EvalError {
    /// A short category word for diagnostics.
    pub fn short(&self, budget: u16) -> String {
        let _ = budget;
        match self {
            EvalError::Message(m) | EvalError::Type(m) => m.clone(),
            EvalError::UnknownFunction { name, suggestion } => match suggestion {
                Some(s) => format!("unknown function `{name}`; did you mean `{s}`?"),
                None => format!("unknown function `{name}`"),
            },
            EvalError::BudgetExceeded => "evaluation exceeded its step budget".to_string(),
            EvalError::TimeBudgetExceeded => "evaluation exceeded its time budget".to_string(),
            EvalError::Cancelled => "evaluation was cancelled".to_string(),
        }
    }

    /// Whether this error must stop the whole evaluation rather than only one cell.
    pub fn stops(&self) -> bool {
        matches!(
            self,
            EvalError::BudgetExceeded | EvalError::TimeBudgetExceeded | EvalError::Cancelled
        )
    }
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.short(0))
    }
}

impl std::error::Error for EvalError {}

impl From<String> for EvalError {
    fn from(message: String) -> EvalError {
        EvalError::Message(message)
    }
}

const GLOBAL_FUNCTIONS: &[&str] = &[
    "date",
    "duration",
    "now",
    "today",
    "random",
    "if",
    "min",
    "max",
    "number",
    "link",
    "list",
    "file",
    "image",
    "icon",
    "html",
    "escapeHTML",
];

fn nearest(name: &str, options: &[&str]) -> Option<String> {
    let mut best: Option<(usize, &str)> = None;
    for opt in options {
        let d = edit_distance(name, opt);
        if d <= 2 && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, *opt));
        }
    }
    best.map(|(_, s)| s.to_string())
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

/// Shared evaluator state for a document and snapshot; creates per-row evaluators that share the
/// same budget.
pub struct Evaluator<'a> {
    /// Document.
    pub doc: &'a BaseDoc,
    /// Compiled formulas/summaries.
    pub compiled: &'a CompiledDoc,
    /// Data snapshot.
    pub snapshot: &'a BaseSnapshot,
    /// Injected context.
    pub context: &'a EvalContext,
    /// Shared budget.
    pub budget: Rc<EvalBudget>,
}

impl<'a> Evaluator<'a> {
    /// Create an evaluator with a fresh budget.
    pub fn new(
        doc: &'a BaseDoc,
        compiled: &'a CompiledDoc,
        snapshot: &'a BaseSnapshot,
        context: &'a EvalContext,
    ) -> Evaluator<'a> {
        Evaluator {
            doc,
            compiled,
            snapshot,
            context,
            budget: Rc::new(EvalBudget::with_time_limit(
                context.limits.max_steps,
                context.cancel.clone(),
                context.limits.max_time_ms,
                context.clock.clone(),
            )),
        }
    }

    /// A row evaluator for `path`, with its own formula cache and deterministic random stream.
    pub fn row(&self, path: &str) -> RowEvaluator<'a> {
        let seed = self.context.random_seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ hash_str(path);
        RowEvaluator {
            compiled: self.compiled,
            snapshot: self.snapshot,
            context: self.context,
            budget: Rc::clone(&self.budget),
            row_path: path.to_string(),
            formula_cache: HashMap::new(),
            formula_stack: Vec::new(),
            locals: Vec::new(),
            rng_state: seed.max(1),
            recursion: 0,
        }
    }

    /// A row evaluator with no row file (used for a custom summary expression over `values`).
    pub fn summary_evaluator(&self, this_path: Option<&str>) -> RowEvaluator<'a> {
        let path = this_path.unwrap_or("").to_string();
        let seed = self.context.random_seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        RowEvaluator {
            compiled: self.compiled,
            snapshot: self.snapshot,
            context: self.context,
            budget: Rc::clone(&self.budget),
            row_path: path,
            formula_cache: HashMap::new(),
            formula_stack: Vec::new(),
            locals: Vec::new(),
            rng_state: seed.max(1),
            recursion: 0,
        }
    }
}

fn hash_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Evaluate one expression against `row_path` (or no row) with a fresh budget. Convenience for
/// tests and one-off expressions; a view evaluation reuses one evaluator and per-row caches.
pub fn eval_expression(
    source: &str,
    doc: &BaseDoc,
    compiled: &CompiledDoc,
    snapshot: &BaseSnapshot,
    context: &EvalContext,
    row_path: Option<&str>,
) -> Result<Value, EvalError> {
    let expr = parse_expr(source).map_err(|e| EvalError::Message(e.to_string()))?;
    let evaluator = Evaluator::new(doc, compiled, snapshot, context);
    let mut row = match row_path {
        Some(p) => evaluator.row(p),
        None => evaluator.summary_evaluator(context.this_path.as_deref()),
    };
    row.eval_expr(&expr)
}

/// A per-row (or per-summary) expression evaluator with cached formulas and lexical callback
/// scopes (`value`, `index`, `acc`, `values`).
pub struct RowEvaluator<'a> {
    compiled: &'a CompiledDoc,
    snapshot: &'a BaseSnapshot,
    context: &'a EvalContext,
    budget: Rc<EvalBudget>,
    row_path: String,
    formula_cache: HashMap<String, Result<Value, EvalError>>,
    formula_stack: Vec<String>,
    locals: Vec<Vec<(String, Value)>>,
    rng_state: u64,
    recursion: u32,
}

impl<'a> RowEvaluator<'a> {
    /// Push a local variable scope (shadowing outer locals and note properties).
    pub fn push_locals(&mut self, locals: Vec<(String, Value)>) {
        self.locals.push(locals);
    }

    /// Pop the most recent local scope.
    pub fn pop_locals(&mut self) {
        self.locals.pop();
    }

    /// Set a local in a new/single scope for summary evaluation (`values`).
    pub fn set_local(&mut self, name: &str, value: Value) {
        if self.locals.is_empty() {
            self.locals.push(Vec::new());
        }
        if let Some(scope) = self.locals.last_mut() {
            if let Some(slot) = scope.iter_mut().find(|(k, _)| k.as_str() == name) {
                slot.1 = value;
            } else {
                scope.push((name.to_string(), value));
            }
        }
    }

    fn tick(&self) -> Result<(), EvalError> {
        self.budget.tick(1)
    }

    fn check_regex_input(&self, text: &str) -> Result<(), EvalError> {
        if text.chars().count() > crate::value::MAX_REGEX_INPUT_CHARS {
            return Err(EvalError::Message(format!(
                "regex input is longer than {} characters",
                crate::value::MAX_REGEX_INPUT_CHARS
            )));
        }
        Ok(())
    }

    fn next_random(&mut self) -> f64 {
        // splitmix64
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The row path.
    pub fn row_path(&self) -> &str {
        &self.row_path
    }

    /// Evaluate a filter tree, short-circuiting `and`/`or`/`not`. An expression error propagates.
    pub fn eval_filter(&mut self, node: &crate::schema::FilterNode) -> Result<bool, EvalError> {
        self.tick()?;
        match node {
            crate::schema::FilterNode::Expr { expr, .. } => {
                let parsed = parse_expr(expr).map_err(|e| EvalError::Message(e.to_string()))?;
                let value = self.eval_expr(&parsed)?;
                Ok(truthy(&value))
            }
            crate::schema::FilterNode::Group { op, items, .. } => match op {
                crate::schema::FilterOp::And => {
                    for item in items {
                        if !self.eval_filter(item)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                crate::schema::FilterOp::Or => {
                    for item in items {
                        if self.eval_filter(item)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                crate::schema::FilterOp::Not => {
                    // `not: [A, B]` is "none of the following are true": !(A || B).
                    for item in items {
                        if self.eval_filter(item)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
            },
        }
    }

    /// Evaluate a property id (`note.x`, bare `x`, `file.name`, `formula.x`, `this...`) for this
    /// row. Missing note properties are `Null`.
    pub fn eval_property_id(&mut self, id: &str) -> Result<Value, EvalError> {
        self.tick()?;
        let id = id.trim();
        if id == "this" {
            return Ok(self.this_value());
        }
        if let Some(rest) = id.strip_prefix("this.") {
            let this_path = match &self.context.this_path {
                Some(p) => p.clone(),
                None => return Ok(Value::Null),
            };
            if let Some(field) = rest.strip_prefix("file.") {
                return self.eval_file_member(&this_path, field);
            }
            if rest == "file" {
                return Ok(Value::File(this_path));
            }
            return self.note_property_on(&this_path, rest);
        }
        let pref = parse_property_id(id);
        match pref.root {
            PropertyRoot::Note => self.note_property_on(&self.row_path, pref.key),
            PropertyRoot::File => self.eval_file_member(&self.row_path, pref.key),
            PropertyRoot::Formula => self.eval_formula(pref.key),
        }
    }

    /// Evaluate a property id on the context file (`this`).
    pub fn eval_this_property_id(&mut self, id: &str) -> Result<Value, EvalError> {
        let Some(this_path) = self.context.this_path.clone() else {
            return Ok(Value::Null);
        };
        self.tick()?;
        let pref = parse_property_id(id);
        match pref.root {
            PropertyRoot::Note => self.note_property_on(&this_path, pref.key),
            PropertyRoot::File => self.eval_file_member(&this_path, pref.key),
            PropertyRoot::Formula => self.eval_formula(pref.key),
        }
    }

    /// Evaluate a formula by name (cached per row, cycle-checked).
    pub fn eval_formula(&mut self, name: &str) -> Result<Value, EvalError> {
        if let Some(cycle) = self.compiled.cycle_for(name) {
            return Err(EvalError::Message(format!(
                "circular formula reference: {}",
                cycle.join(" -> ")
            )));
        }
        if let Some(cached) = self.formula_cache.get(name) {
            return cached.clone();
        }
        let Some(cf) = self.compiled.formulas.get(name) else {
            return Err(EvalError::Message(format!(
                "formula `{name}` is not defined"
            )));
        };
        if let Some(error) = &cf.error {
            let err = EvalError::Message(format!("formula `{name}`: {error}"));
            self.formula_cache
                .insert(name.to_string(), Err(err.clone()));
            return Err(err);
        }
        if self.formula_stack.iter().any(|n| n == name) {
            let mut path = self.formula_stack.clone();
            path.push(name.to_string());
            return Err(EvalError::Message(format!(
                "circular formula reference: {}",
                path.join(" -> ")
            )));
        }
        let expr = cf.expr.clone();
        self.formula_stack.push(name.to_string());
        let result = match expr {
            Some(expr) => self.eval_expr(&expr),
            None => Err(EvalError::Message(format!(
                "formula `{name}` has no expression"
            ))),
        };
        self.formula_stack.pop();
        if let Err(err) = &result
            && err.stops()
        {
            return result;
        }
        let mapped = result.map_err(|e| match e {
            EvalError::Message(m) => EvalError::Message(format!("formula `{name}`: {m}")),
            other => other,
        });
        self.formula_cache.insert(name.to_string(), mapped.clone());
        mapped
    }

    /// Evaluate a custom summary expression over `values` (in the summary evaluator scope).
    pub fn eval_custom_summary(
        &mut self,
        name: &str,
        values: Vec<Value>,
    ) -> Result<Value, EvalError> {
        let Some(cs) = self.compiled.summaries.get(name) else {
            return Err(EvalError::Message(format!(
                "summary `{name}` is not defined"
            )));
        };
        if let Some(error) = &cs.error {
            return Err(EvalError::Message(format!("summary `{name}`: {error}")));
        }
        let expr = cs
            .expr
            .clone()
            .ok_or_else(|| EvalError::Message(format!("summary `{name}` has no expression")))?;
        self.locals
            .push(vec![("values".to_string(), Value::List(values))]);
        let result = self.eval_expr(&expr);
        self.locals.pop();
        result
    }

    /// Evaluate a parsed expression in this row context.
    pub fn eval_expr(&mut self, expr: &Expr) -> Result<Value, EvalError> {
        self.tick()?;
        if self.recursion >= self.context.limits.max_recursion {
            return Err(EvalError::BudgetExceeded);
        }
        self.recursion += 1;
        let result = self.eval_kind(expr);
        self.recursion -= 1;
        result
    }

    fn eval_kind(&mut self, expr: &Expr) -> Result<Value, EvalError> {
        match &expr.kind {
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Number(n) => Ok(Value::Number(*n)),
            ExprKind::String(s) => Ok(Value::String(s.clone())),
            ExprKind::Regex { pattern, flags } => {
                // Validate the regex at evaluation so invalid patterns produce a cell error.
                compile_js_regex(pattern, flags)?;
                Ok(Value::Regex(RegexValue {
                    pattern: pattern.clone(),
                    flags: flags.clone(),
                }))
            }
            ExprKind::This => Ok(self.this_value()),
            ExprKind::Ident(name) => self.eval_ident(name),
            ExprKind::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.eval_expr(item)?);
                }
                Ok(Value::List(out))
            }
            ExprKind::Object(fields) => {
                let mut out: Vec<(String, Value)> = Vec::with_capacity(fields.len());
                for field in fields {
                    let value = self.eval_expr(&field.value)?;
                    if let Some(slot) = out
                        .iter_mut()
                        .find(|(k, _)| k.as_str() == field.key.as_str())
                    {
                        slot.1 = value;
                    } else {
                        out.push((field.key.clone(), value));
                    }
                }
                Ok(Value::Object(out))
            }
            ExprKind::Unary { op, expr: inner } => {
                let value = self.eval_expr(inner)?;
                self.eval_unary(*op, value)
            }
            ExprKind::Binary { op, left, right } => self.eval_binary(*op, left, right),
            ExprKind::Member {
                object,
                property,
                property_span,
            } => self.eval_member(object, property, *property_span),
            ExprKind::Index { object, index } => self.eval_index(object, index),
            ExprKind::Call { callee, args } => self.eval_call(callee, args),
        }
    }

    fn this_value(&self) -> Value {
        match &self.context.this_path {
            Some(p) => Value::File(p.clone()),
            None => Value::Null,
        }
    }

    fn eval_ident(&mut self, name: &str) -> Result<Value, EvalError> {
        // Locals (callbacks/summaries) shadow note properties and namespaces.
        for scope in self.locals.iter().rev() {
            if let Some((_, v)) = scope.iter().rev().find(|(k, _)| k.as_str() == name) {
                return Ok(v.clone());
            }
        }
        match name {
            "file" => Ok(if self.row_path.is_empty() {
                Value::Null
            } else {
                Value::File(self.row_path.clone())
            }),
            "note" => Ok(self.note_object(&self.row_path)),
            "formula" => Ok(Value::Null),
            "this" => Ok(self.this_value()),
            _ => self.note_property_on(&self.row_path, name),
        }
    }

    fn scope_value(&self, path: &str) -> Option<&'a FileRecord> {
        self.snapshot.get_folded(path)
    }

    fn note_property_on(&self, path: &str, key: &str) -> Result<Value, EvalError> {
        let Some(rec) = self.scope_value(path) else {
            return Ok(Value::Null);
        };
        let Some(pv) = rec.property(key) else {
            return Ok(Value::Null);
        };
        Ok(property_value_to_value_zoned(
            pv,
            self.context.offset_secs,
            self.context.timezone.as_ref(),
        ))
    }

    fn note_object(&self, path: &str) -> Value {
        let Some(rec) = self.scope_value(path) else {
            return Value::Object(Vec::new());
        };
        let mut fields = Vec::with_capacity(rec.properties.len());
        for (k, v) in &rec.properties {
            fields.push((
                k.clone(),
                property_value_to_value_zoned(
                    v,
                    self.context.offset_secs,
                    self.context.timezone.as_ref(),
                ),
            ));
        }
        Value::Object(fields)
    }

    fn eval_member(
        &mut self,
        object: &Expr,
        property: &str,
        property_span: crate::yaml::Span,
    ) -> Result<Value, EvalError> {
        let _ = property_span;
        // Special namespaces avoid eagerly materializing every property or every formula.
        if let ExprKind::Ident(name) = &object.kind {
            match name.as_str() {
                "formula" => return self.eval_formula(property),
                "note" => return self.note_property_on(&self.row_path, property),
                "this" => {
                    let this_path = match &self.context.this_path {
                        Some(p) => p.clone(),
                        None => return Ok(Value::Null),
                    };
                    if property == "file" {
                        return Ok(Value::File(this_path));
                    }
                    // `this.x`: first file properties, then the this file's note properties.
                    if is_file_field(property) {
                        return self.eval_file_member(&this_path, property);
                    }
                    return self.note_property_on(&this_path, property);
                }
                _ => {}
            }
        }
        let obj = self.eval_expr(object)?;
        self.member_on_value(obj, property)
    }

    fn member_on_value(&mut self, obj: Value, property: &str) -> Result<Value, EvalError> {
        match obj {
            Value::Null => Ok(Value::Null),
            Value::Object(fields) => match property {
                "keys" => Ok(Value::List(
                    fields
                        .iter()
                        .map(|(k, _)| Value::String(k.clone()))
                        .collect(),
                )),
                "values" => Ok(Value::List(fields.into_iter().map(|(_, v)| v).collect())),
                _ => Ok(fields
                    .into_iter()
                    .find(|(k, _)| k.as_str() == property)
                    .map(|(_, v)| v)
                    .unwrap_or(Value::Null)),
            },
            Value::List(items) => match property {
                "length" => Ok(Value::Number(items.len() as f64)),
                _ => Ok(Value::Null),
            },
            Value::String(s) => match property {
                "length" => Ok(Value::Number(utf16_len(&s) as f64)),
                _ => Ok(Value::Null),
            },
            Value::Url(s) => match property {
                "length" => Ok(Value::Number(utf16_len(&s) as f64)),
                _ => Ok(Value::Null),
            },
            Value::Date(d) => match property {
                "year" => Ok(Value::Number(d.year() as f64)),
                "month" => Ok(Value::Number(d.month() as f64)),
                "day" => Ok(Value::Number(d.day() as f64)),
                "hour" => Ok(Value::Number(d.hour() as f64)),
                "minute" => Ok(Value::Number(d.minute() as f64)),
                "second" => Ok(Value::Number(d.second() as f64)),
                "millisecond" => Ok(Value::Number(d.millisecond() as f64)),
                _ => Ok(Value::Null),
            },
            Value::Duration(d) => match property {
                "days" => Ok(Value::Number(d.total_days())),
                "hours" => Ok(Value::Number(d.total_hours())),
                "minutes" => Ok(Value::Number(d.total_minutes())),
                "seconds" => Ok(Value::Number(d.total_seconds())),
                "milliseconds" => Ok(Value::Number(d.total_milliseconds())),
                _ => Ok(Value::Null),
            },
            Value::File(path) => {
                if property == "file" {
                    return Ok(Value::File(path));
                }
                self.eval_file_member(&path, property)
            }
            Value::Link(link) => match property {
                "file" => Ok(match self.resolve_link(&link) {
                    Some(p) => Value::File(p),
                    None => Value::Null,
                }),
                _ => Ok(Value::Null),
            },
            _ => Ok(Value::Null),
        }
    }

    fn eval_index(&mut self, object: &Expr, index: &Expr) -> Result<Value, EvalError> {
        if let ExprKind::Ident(name) = &object.kind {
            match name.as_str() {
                "formula" => {
                    let key = self.eval_expr(index)?;
                    let name = to_js_string(&key);
                    return self.eval_formula(&name);
                }
                "note" => {
                    let key = self.eval_expr(index)?;
                    return self.note_property_on(&self.row_path, &to_js_string(&key));
                }
                "file" => {
                    let key = self.eval_expr(index)?;
                    return self.eval_file_member(&self.row_path, &to_js_string(&key));
                }
                "this" => {
                    let key = self.eval_expr(index)?;
                    let this_path = match &self.context.this_path {
                        Some(p) => p.clone(),
                        None => return Ok(Value::Null),
                    };
                    let key = to_js_string(&key);
                    if key == "file" {
                        return Ok(Value::File(this_path));
                    }
                    if is_file_field(&key) {
                        return self.eval_file_member(&this_path, &key);
                    }
                    return self.note_property_on(&this_path, &key);
                }
                _ => {}
            }
        }
        let obj = self.eval_expr(object)?;
        let key = self.eval_expr(index)?;
        match obj {
            Value::Null => Ok(Value::Null),
            Value::List(items) => {
                let idx = match key {
                    Value::Number(n) => n,
                    Value::String(s) => parse_number_string(&s).unwrap_or(f64::NAN),
                    _ => f64::NAN,
                };
                if idx.is_finite() && idx >= 0.0 && idx.fract() == 0.0 {
                    let i = idx as usize;
                    Ok(items.get(i).cloned().unwrap_or(Value::Null))
                } else {
                    Ok(Value::Null)
                }
            }
            Value::String(s) => {
                let idx = match key {
                    Value::Number(n) => n,
                    Value::String(s) => parse_number_string(&s).unwrap_or(f64::NAN),
                    _ => f64::NAN,
                };
                if idx.is_finite() && idx >= 0.0 && idx.fract() == 0.0 {
                    Ok(utf16_unit_at(&s, idx as i64))
                } else {
                    Ok(Value::Null)
                }
            }
            Value::Object(fields) => {
                let key = to_js_string(&key);
                Ok(fields
                    .into_iter()
                    .find(|(k, _)| k == &key)
                    .map(|(_, v)| v)
                    .unwrap_or(Value::Null))
            }
            other => Ok(other),
        }
    }

    fn local_offset(&self, epoch_ms: i64) -> i32 {
        self.context
            .timezone
            .as_ref()
            .map_or(self.context.offset_secs, |zone| {
                offset_secs_at(zone, epoch_ms)
            })
    }

    fn eval_file_member(&self, path: &str, property: &str) -> Result<Value, EvalError> {
        if path.is_empty() {
            return Ok(Value::Null);
        }
        let rec = self.scope_value(path);
        let file_name = path.rsplit('/').next().unwrap_or(path).to_string();
        let stem = match file_name.rfind('.') {
            Some(i) if i > 0 => file_name[..i].to_string(),
            _ => file_name.clone(),
        };
        let ext = match file_name.rfind('.') {
            Some(i) if i > 0 => file_name[i + 1..].to_ascii_lowercase(),
            _ => String::new(),
        };
        let folder = path.rfind('/').map_or("", |i| &path[..i]).to_string();
        match property {
            "name" => Ok(Value::String(file_name)),
            "basename" => Ok(Value::String(stem)),
            "path" => Ok(Value::String(path.to_string())),
            "folder" => Ok(Value::String(folder)),
            "ext" => Ok(Value::String(ext)),
            "size" => Ok(Value::Number(rec.map_or(0, |r| r.size) as f64)),
            "ctime" => {
                let ns = rec.map_or(0, |r| r.ctime_ns());
                let epoch_ms = ns.div_euclid(1_000_000) as i64;
                Ok(Value::Date(DateValue {
                    epoch_ms,
                    offset_secs: self.local_offset(epoch_ms),
                    date_only: false,
                    explicit_offset: false,
                }))
            }
            "mtime" => {
                let ns = rec.map_or(0, |r| r.mtime_ns);
                let epoch_ms = ns.div_euclid(1_000_000) as i64;
                Ok(Value::Date(DateValue {
                    epoch_ms,
                    offset_secs: self.local_offset(epoch_ms),
                    date_only: false,
                    explicit_offset: false,
                }))
            }
            "tags" => {
                let tags = rec.map(|r| r.tags.clone()).unwrap_or_default();
                Ok(Value::List(
                    tags.into_iter()
                        .map(|t| Value::String(format!("#{}", t.trim_start_matches('#'))))
                        .collect(),
                ))
            }
            "links" => {
                let links = rec.map(|r| r.links.clone()).unwrap_or_default();
                Ok(Value::List(
                    links
                        .into_iter()
                        .map(|l| {
                            Value::Link(LinkValue {
                                target: l.target_text,
                                resolved: l.resolved,
                                display: l.display,
                            })
                        })
                        .collect(),
                ))
            }
            "embeds" => {
                let embeds = rec.map(|r| r.embeds.clone()).unwrap_or_default();
                Ok(Value::List(
                    embeds
                        .into_iter()
                        .map(|l| {
                            Value::Link(LinkValue {
                                target: l.target_text,
                                resolved: l.resolved,
                                display: l.display,
                            })
                        })
                        .collect(),
                ))
            }
            "backlinks" => {
                let sources = rec.map(|r| r.backlinks.clone()).unwrap_or_default();
                Ok(Value::List(
                    sources
                        .into_iter()
                        .map(|s| {
                            Value::Link(LinkValue {
                                target: s.clone(),
                                resolved: Some(s),
                                display: None,
                            })
                        })
                        .collect(),
                ))
            }
            "properties" => Ok(self.note_object(path)),
            "file" => Ok(Value::File(path.to_string())),
            other => self.note_property_on(path, other),
        }
    }

    // ---- operators -----------------------------------------------------------------------------

    fn eval_unary(&mut self, op: UnaryOp, value: Value) -> Result<Value, EvalError> {
        match op {
            UnaryOp::Not => Ok(Value::Bool(!truthy(&value))),
            UnaryOp::Neg => {
                let n = to_number(&value).map_err(EvalError::Message)?;
                Ok(Value::Number(-n))
            }
            UnaryOp::Pos => {
                let n = to_number(&value).map_err(EvalError::Message)?;
                Ok(Value::Number(n))
            }
        }
    }

    fn eval_binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr) -> Result<Value, EvalError> {
        // Short-circuiting boolean operators return boolean values (decision, ticket §5.2).
        match op {
            BinaryOp::And => {
                let l = self.eval_expr(left)?;
                if !truthy(&l) {
                    return Ok(Value::Bool(false));
                }
                let r = self.eval_expr(right)?;
                return Ok(Value::Bool(truthy(&r)));
            }
            BinaryOp::Or => {
                let l = self.eval_expr(left)?;
                if truthy(&l) {
                    return Ok(Value::Bool(true));
                }
                let r = self.eval_expr(right)?;
                return Ok(Value::Bool(truthy(&r)));
            }
            _ => {}
        }
        let l = self.eval_expr(left)?;
        let r = self.eval_expr(right)?;
        match op {
            BinaryOp::Add => self.add_values(l, r),
            BinaryOp::Sub => self.sub_values(l, r),
            BinaryOp::Mul => self.mul_values(l, r),
            BinaryOp::Div => self.div_values(l, r),
            BinaryOp::Rem => {
                if let (Value::Duration(_), _) = (&l, &r) {
                    return Err(EvalError::Type(
                        "the `%` operator cannot be used on a duration".to_string(),
                    ));
                }
                let a = to_number(&l).map_err(EvalError::Message)?;
                let b = to_number(&r).map_err(EvalError::Message)?;
                Ok(Value::Number(a % b))
            }
            BinaryOp::Eq => Ok(Value::Bool(loose_eq(&l, &r))),
            BinaryOp::Ne => Ok(Value::Bool(!loose_eq(&l, &r))),
            BinaryOp::StrictEq => Ok(Value::Bool(strict_eq(&l, &r))),
            BinaryOp::StrictNe => Ok(Value::Bool(!strict_eq(&l, &r))),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let ord = compare_values(&l, &r);
                let result = match (op, ord) {
                    (BinaryOp::Lt, Some(o)) => o.is_lt(),
                    (BinaryOp::Le, Some(o)) => o.is_le(),
                    (BinaryOp::Gt, Some(o)) => o.is_gt(),
                    (BinaryOp::Ge, Some(o)) => o.is_ge(),
                    _ => false,
                };
                Ok(Value::Bool(result))
            }
            BinaryOp::And | BinaryOp::Or => unreachable!(),
        }
    }

    fn add_values(&mut self, l: Value, r: Value) -> Result<Value, EvalError> {
        match (&l, &r) {
            (Value::Date(d), Value::Duration(dur)) => Ok(Value::Date(d.add_duration_zoned(
                *dur,
                1,
                self.context.timezone.as_ref(),
            ))),
            (Value::Duration(dur), Value::Date(d)) => Ok(Value::Date(d.add_duration_zoned(
                *dur,
                1,
                self.context.timezone.as_ref(),
            ))),
            (Value::Duration(a), Value::Duration(b)) => Ok(Value::Duration(DurationValue {
                months: a.months.saturating_add(b.months),
                millis: a.millis.saturating_add(b.millis),
            })),
            (Value::String(_) | Value::Url(_), _) | (_, Value::String(_) | Value::Url(_)) => Ok(
                Value::String(format!("{}{}", to_js_string(&l), to_js_string(&r))),
            ),
            _ => {
                if matches!(&l, Value::Duration(_)) || matches!(&r, Value::Duration(_)) {
                    return Err(EvalError::Type(
                        "cannot add a duration to a non-date value".to_string(),
                    ));
                }
                let a = to_number(&l).map_err(EvalError::Message)?;
                let b = to_number(&r).map_err(EvalError::Message)?;
                Ok(Value::Number(a + b))
            }
        }
    }

    fn sub_values(&mut self, l: Value, r: Value) -> Result<Value, EvalError> {
        match (&l, &r) {
            (Value::Date(a), Value::Date(b)) => Ok(Value::Duration(DurationValue {
                months: 0,
                millis: a.epoch_ms.saturating_sub(b.epoch_ms),
            })),
            (Value::Date(d), Value::Duration(dur)) => Ok(Value::Date(d.add_duration_zoned(
                *dur,
                -1,
                self.context.timezone.as_ref(),
            ))),
            (Value::Duration(a), Value::Duration(b)) => Ok(Value::Duration(DurationValue {
                months: a.months.saturating_sub(b.months),
                millis: a.millis.saturating_sub(b.millis),
            })),
            (Value::Duration(_), _) | (_, Value::Duration(_)) => Err(EvalError::Type(
                "cannot subtract a duration and a non-date value".to_string(),
            )),
            _ => {
                let a = to_number(&l).map_err(EvalError::Message)?;
                let b = to_number(&r).map_err(EvalError::Message)?;
                Ok(Value::Number(a - b))
            }
        }
    }

    fn mul_values(&mut self, l: Value, r: Value) -> Result<Value, EvalError> {
        match (&l, &r) {
            (Value::Duration(d), Value::Number(n)) => {
                if !n.is_finite() {
                    return Ok(Value::Number(n * d.total_milliseconds()));
                }
                Ok(Value::Duration(DurationValue {
                    months: (d.months as f64 * n).round() as i64,
                    millis: (d.millis as f64 * n).round() as i64,
                }))
            }
            (Value::Number(_), Value::Duration(_)) => Err(EvalError::Type(
                "duration scalar arithmetic requires the duration on the left (`duration(\"5h\") * 2`)"
                    .to_string(),
            )),
            (Value::Duration(_), _) | (_, Value::Duration(_)) => Err(EvalError::Type(
                "a duration can only be multiplied by a number".to_string(),
            )),
            _ => {
                let a = to_number(&l).map_err(EvalError::Message)?;
                let b = to_number(&r).map_err(EvalError::Message)?;
                Ok(Value::Number(a * b))
            }
        }
    }

    fn div_values(&mut self, l: Value, r: Value) -> Result<Value, EvalError> {
        match (&l, &r) {
            (Value::Duration(d), Value::Number(n)) => Ok(Value::Duration(DurationValue {
                months: (d.months as f64 / n).round() as i64,
                millis: (d.millis as f64 / n).round() as i64,
            })),
            (Value::Duration(a), Value::Duration(b)) => {
                let at = a.total_milliseconds();
                let bt = b.total_milliseconds();
                Ok(Value::Number(at / bt))
            }
            (Value::Duration(_), _) | (_, Value::Duration(_)) => Err(EvalError::Type(
                "a duration can only be divided by a number or another duration".to_string(),
            )),
            _ => {
                let a = to_number(&l).map_err(EvalError::Message)?;
                let b = to_number(&r).map_err(EvalError::Message)?;
                Ok(Value::Number(a / b))
            }
        }
    }

    // ---- calls ---------------------------------------------------------------------------------

    fn eval_call(&mut self, callee: &Expr, args: &[Expr]) -> Result<Value, EvalError> {
        match &callee.kind {
            ExprKind::Ident(name) => {
                if name.as_str() == "if" {
                    if args.len() != 2 && args.len() != 3 {
                        return Err(EvalError::Type(
                            "if() takes a condition and one or two branches".to_string(),
                        ));
                    }
                    let cond = self.eval_expr(&args[0])?;
                    if truthy(&cond) {
                        return self.eval_expr(&args[1]);
                    }
                    return if args.len() == 3 {
                        self.eval_expr(&args[2])
                    } else {
                        Ok(Value::Null)
                    };
                }
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    values.push(self.eval_expr(arg)?);
                }
                self.call_global(name, values)
            }
            ExprKind::Member {
                object, property, ..
            } => {
                let receiver = self.eval_expr(object)?;
                if matches!(property.as_str(), "filter" | "map" | "reduce")
                    && matches!(receiver, Value::List(_))
                {
                    let Value::List(items) = receiver else {
                        unreachable!()
                    };
                    let Some(first) = args.first() else {
                        return Err(EvalError::Type(format!(
                            "{property}() expects an expression"
                        )));
                    };
                    let callback = match &first.kind {
                        ExprKind::String(s) => parse_expr(s).map_err(|e| {
                            EvalError::Message(format!("{property}() expression: {e}"))
                        })?,
                        _ => first.clone(),
                    };
                    let initial = if property == "reduce" {
                        let Some(init) = args.get(1) else {
                            return Err(EvalError::Type(
                                "reduce() takes an expression and an initial value".to_string(),
                            ));
                        };
                        Some(self.eval_expr(init)?)
                    } else {
                        None
                    };
                    return self.eval_list_callback(items, property, &callback, initial);
                }
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    values.push(self.eval_expr(arg)?);
                }
                self.call_method(receiver, property, values)
            }
            _ => Err(EvalError::Type(
                "only named functions and methods can be called".to_string(),
            )),
        }
    }

    fn call_global(&mut self, name: &str, args: Vec<Value>) -> Result<Value, EvalError> {
        let arity = |n: usize, what: &str| -> Result<(), EvalError> {
            if args.len() == n {
                Ok(())
            } else {
                Err(EvalError::Type(format!(
                    "{what} takes {n} argument{}, got {}",
                    if n == 1 { "" } else { "s" },
                    args.len()
                )))
            }
        };
        let arg = |i: usize| -> &Value { &args[i] };
        let as_str = |v: &Value| -> String { to_js_string(v) };
        match name {
            "date" => {
                arity(1, "date()")?;
                let s = as_str(arg(0));
                let d =
                    parse_date_zoned(&s, self.context.offset_secs, self.context.timezone.as_ref())
                        .map_err(EvalError::Message)?;
                Ok(Value::Date(d))
            }
            "duration" => {
                arity(1, "duration()")?;
                let s = as_str(arg(0));
                let d = parse_duration(&s).map_err(EvalError::Message)?;
                Ok(Value::Duration(d))
            }
            "now" => {
                arity(0, "now()")?;
                Ok(Value::Date(DateValue {
                    epoch_ms: self.context.now_ms,
                    offset_secs: self.local_offset(self.context.now_ms),
                    date_only: false,
                    explicit_offset: false,
                }))
            }
            "today" => {
                arity(0, "today()")?;
                let now = DateValue {
                    epoch_ms: self.context.now_ms,
                    offset_secs: self.local_offset(self.context.now_ms),
                    date_only: false,
                    explicit_offset: false,
                };
                Ok(Value::Date(
                    now.strip_time_zoned(self.context.timezone.as_ref()),
                ))
            }
            "random" => {
                arity(0, "random()")?;
                Ok(Value::Number(self.next_random()))
            }
            "min" | "max" => {
                let nums = numeric_args(&args);
                if nums.is_empty() {
                    return Err(EvalError::Type(format!(
                        "{name}() needs at least one number"
                    )));
                }
                if nums.iter().any(|n| n.is_nan()) {
                    return Ok(Value::Number(f64::NAN));
                }
                let folded = nums
                    .into_iter()
                    .reduce(|a, b| if name == "min" { a.min(b) } else { a.max(b) })
                    .unwrap_or(f64::NAN);
                Ok(Value::Number(folded))
            }
            "number" => {
                arity(1, "number()")?;
                match to_number(arg(0)) {
                    Ok(n) => Ok(Value::Number(n)),
                    Err(msg) if msg.contains("duration") => Err(EvalError::Message(msg)),
                    Err(_) => Ok(Value::Number(f64::NAN)),
                }
            }
            "link" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(EvalError::Type(
                        "link() takes a target and an optional display name".to_string(),
                    ));
                }
                let target = match arg(0) {
                    Value::File(p) => p.clone(),
                    other => as_str(other),
                };
                let path_part = target.split('#').next().unwrap_or("").to_string();
                let resolved = self
                    .snapshot
                    .resolve_target(&path_part)
                    .map(|f| f.path.clone());
                let display = args
                    .get(1)
                    .map(|v| match v {
                        Value::Null => None,
                        other => Some(as_str(other)),
                    })
                    .unwrap_or(None);
                Ok(Value::Link(LinkValue {
                    target,
                    resolved,
                    display,
                }))
            }
            "list" => {
                arity(1, "list()")?;
                match arg(0) {
                    Value::Null => Ok(Value::List(Vec::new())),
                    Value::List(items) => Ok(Value::List(items.clone())),
                    other => Ok(Value::List(vec![other.clone()])),
                }
            }
            "file" => {
                arity(1, "file()")?;
                match arg(0) {
                    Value::Null => Ok(Value::Null),
                    Value::File(p) => Ok(Value::File(p.clone())),
                    Value::Link(l) => Ok(match &l.resolved {
                        Some(p) => Value::File(p.clone()),
                        None => Value::Null,
                    }),
                    other => {
                        let raw = as_str(other);
                        let s = raw.trim();
                        if s.starts_with("http://")
                            || s.starts_with("https://")
                            || s.contains("://")
                        {
                            return Err(EvalError::Message(
                                "file() opens vault files, not URLs".to_string(),
                            ));
                        }
                        let path_part = s.split('#').next().unwrap_or("");
                        if path_part.starts_with('/')
                            || path_part.contains(':')
                            || path_part.contains('\\')
                            || path_part.contains('\0')
                            || path_part.split('/').any(|part| part == "..")
                        {
                            return Err(EvalError::Message(
                                "file() refuses a path outside the vault".to_string(),
                            ));
                        }
                        Ok(self
                            .snapshot
                            .resolve_target(path_part)
                            .map(|f| Value::File(f.path.clone()))
                            .unwrap_or(Value::Null))
                    }
                }
            }
            "image" => {
                arity(1, "image()")?;
                if matches!(arg(0), Value::Null) {
                    return Ok(Value::Null);
                }
                let source = match arg(0) {
                    Value::File(p) => p.clone(),
                    Value::Url(u) => u.clone(),
                    Value::Link(l) => l.resolved.clone().unwrap_or_else(|| l.target.clone()),
                    other => as_str(other),
                };
                if crate::view::safe_image_source(&source).is_none() {
                    return Err(EvalError::Message(format!(
                        "image() refuses an unsafe or unsupported source `{source}`"
                    )));
                }
                Ok(Value::Image(source))
            }
            "icon" => {
                arity(1, "icon()")?;
                Ok(Value::Icon(as_str(arg(0))))
            }
            "html" => {
                arity(1, "html()")?;
                Ok(Value::Html(as_str(arg(0))))
            }
            "escapeHTML" => {
                arity(1, "escapeHTML()")?;
                Ok(Value::String(escape_html(&as_str(arg(0)))))
            }
            other => Err(EvalError::UnknownFunction {
                name: other.to_string(),
                suggestion: nearest(other, GLOBAL_FUNCTIONS),
            }),
        }
    }

    fn call_method(
        &mut self,
        receiver: Value,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Value, EvalError> {
        self.tick()?;
        // Methods on every value.
        match name {
            "isTruthy" => {
                if !args.is_empty() {
                    return Err(EvalError::Type("isTruthy() takes no arguments".to_string()));
                }
                return Ok(Value::Bool(truthy(&receiver)));
            }
            "isType" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("isType() takes a type name".to_string()));
                }
                return Ok(Value::Bool(is_type(&receiver, &to_js_string(&args[0]))));
            }
            "toString" => {
                if !args.is_empty() {
                    return Err(EvalError::Type("toString() takes no arguments".to_string()));
                }
                return Ok(Value::String(to_js_string(&receiver)));
            }
            _ => {}
        }
        match receiver {
            Value::Null => {
                if name == "isEmpty" {
                    return Ok(Value::Bool(true));
                }
                Err(EvalError::Type(format!(
                    "cannot call `{name}()` on null/empty"
                )))
            }
            Value::Bool(_) => {
                if name == "isEmpty" {
                    Ok(Value::Bool(false))
                } else {
                    Err(EvalError::Type(format!("boolean has no method `{name}`")))
                }
            }
            Value::Number(n) => self.number_method(n, name, &args),
            Value::String(s) => self.string_method(s, name, &args),
            Value::Url(s) => self.string_method(s, name, &args),
            Value::Html(s) => self.string_method(s, name, &args),
            Value::Image(s) => {
                if name == "isEmpty" {
                    Ok(Value::Bool(s.is_empty()))
                } else {
                    self.string_method(s, name, &args)
                }
            }
            Value::Icon(s) => {
                if name == "isEmpty" {
                    Ok(Value::Bool(s.is_empty()))
                } else {
                    Err(EvalError::Type(format!("icon has no method `{name}`")))
                }
            }
            Value::Date(d) => self.date_method(d, name, &args),
            Value::Duration(_) => match name {
                "isEmpty" => Ok(Value::Bool(false)),
                _ => Err(EvalError::Type(format!(
                    "duration has no method `{name}`; read `.days`, `.hours`, `.minutes` or `.seconds`"
                ))),
            },
            Value::List(items) => self.list_method(items, name, args),
            Value::Object(fields) => match name {
                "isEmpty" => Ok(Value::Bool(fields.is_empty())),
                "keys" => Ok(Value::List(
                    fields
                        .iter()
                        .map(|(k, _)| Value::String(k.clone()))
                        .collect(),
                )),
                "values" => Ok(Value::List(fields.into_iter().map(|(_, v)| v).collect())),
                _ => Err(EvalError::Type(format!("object has no method `{name}`"))),
            },
            Value::File(path) => self.file_method(path, name, &args),
            Value::Link(link) => self.link_method(link, name, &args),
            Value::Regex(regex) => {
                if name == "matches" {
                    if args.len() != 1 {
                        return Err(EvalError::Type("matches() takes one value".to_string()));
                    }
                    let re = compile_js_regex(&regex.pattern, &regex.flags)
                        .map_err(EvalError::Message)?;
                    let subject = to_js_string(&args[0]);
                    self.check_regex_input(&subject)?;
                    Ok(Value::Bool(re.is_match(&subject)))
                } else {
                    Err(EvalError::Type(format!("regex has no method `{name}`")))
                }
            }
        }
    }

    fn number_method(&mut self, n: f64, name: &str, args: &[Value]) -> Result<Value, EvalError> {
        match name {
            "abs" => Ok(Value::Number(n.abs())),
            "ceil" => Ok(Value::Number(n.ceil())),
            "floor" => Ok(Value::Number(n.floor())),
            "round" => {
                if args.len() > 1 {
                    return Err(EvalError::Type(
                        "round() takes zero or one argument".to_string(),
                    ));
                }
                let digits = match args.first() {
                    Some(v) => {
                        let d = to_number(v).map_err(EvalError::Message)?;
                        if !d.is_finite() {
                            return Ok(Value::Number(n));
                        }
                        d.trunc() as i32
                    }
                    None => 0,
                };
                if digits == 0 {
                    // JavaScript Math.round: halves go toward +Infinity.
                    let r = if n.is_finite() { (n + 0.5).floor() } else { n };
                    Ok(Value::Number(r))
                } else {
                    let factor = 10f64.powi(digits);
                    let scaled = n * factor;
                    let r = if scaled.is_finite() {
                        (scaled + 0.5).floor() / factor
                    } else {
                        scaled
                    };
                    Ok(Value::Number(r))
                }
            }
            "toFixed" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("toFixed() takes a precision".to_string()));
                }
                let p = to_number(&args[0]).map_err(EvalError::Message)?;
                if !p.is_finite() || p < 0.0 || p > 100.0 {
                    return Err(EvalError::Message(
                        "toFixed() precision must be between 0 and 100".to_string(),
                    ));
                }
                if n.is_nan() {
                    return Ok(Value::String("NaN".to_string()));
                }
                if n.is_infinite() {
                    return Ok(Value::String(js_number_to_string(n)));
                }
                Ok(Value::String(format!("{:.*}", p as usize, n)))
            }
            "isEmpty" => Ok(Value::Bool(false)),
            _ => Err(EvalError::Type(format!("number has no method `{name}`"))),
        }
    }

    fn string_method(&mut self, s: String, name: &str, args: &[Value]) -> Result<Value, EvalError> {
        let arg_str = |i: usize| -> Result<String, EvalError> {
            args.get(i)
                .map(to_js_string)
                .ok_or_else(|| EvalError::Type(format!("string.{name}() needs an argument")))
        };
        match name {
            "contains" => Ok(Value::Bool(s.contains(&arg_str(0)?))),
            "containsAll" => {
                let needles = string_needles(args)?;
                Ok(Value::Bool(needles.iter().all(|n| s.contains(n.as_str()))))
            }
            "containsAny" => {
                let needles = string_needles(args)?;
                Ok(Value::Bool(needles.iter().any(|n| s.contains(n.as_str()))))
            }
            "startsWith" => Ok(Value::Bool(s.starts_with(&arg_str(0)?))),
            "endsWith" => Ok(Value::Bool(s.ends_with(&arg_str(0)?))),
            "isEmpty" => Ok(Value::Bool(s.is_empty())),
            "lower" => Ok(Value::String(s.to_lowercase())),
            "title" => Ok(Value::String(title_case(&s))),
            "trim" => Ok(Value::String(s.trim().to_string())),
            "replace" => {
                if args.len() != 2 {
                    return Err(EvalError::Type(
                        "replace() takes a pattern and a replacement".to_string(),
                    ));
                }
                let replacement = to_js_string(&args[1]);
                match &args[0] {
                    Value::Regex(r) => {
                        let re =
                            compile_js_regex(&r.pattern, &r.flags).map_err(EvalError::Message)?;
                        self.check_regex_input(&s)?;
                        let rust_repl = js_replacement_to_rust(&replacement);
                        let result = if r.flags.contains('g') {
                            re.replace_all(&s, rust_repl.as_str()).into_owned()
                        } else {
                            re.replace(&s, rust_repl.as_str()).into_owned()
                        };
                        Ok(Value::String(result))
                    }
                    other => {
                        let pat = to_js_string(other);
                        Ok(Value::String(s.replacen(&pat, &replacement, 1)))
                    }
                }
            }
            "repeat" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("repeat() takes a count".to_string()));
                }
                let n = to_number(&args[0]).map_err(EvalError::Message)?;
                if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
                    return Err(EvalError::Message(
                        "repeat() needs a non-negative whole number".to_string(),
                    ));
                }
                let n = n as usize;
                if s.len().saturating_mul(n) > MAX_STRING_BYTES {
                    return Err(EvalError::Message(format!(
                        "repeat() would produce more than {MAX_STRING_BYTES} bytes"
                    )));
                }
                Ok(Value::String(s.repeat(n)))
            }
            "reverse" => {
                let units: Vec<u16> = s.encode_utf16().collect();
                let reversed: Vec<u16> = units.into_iter().rev().collect();
                Ok(Value::String(String::from_utf16_lossy(&reversed)))
            }
            "slice" => {
                let start = match args.first() {
                    Some(v) => to_number(v).map_err(EvalError::Message)?.trunc() as i64,
                    None => 0,
                };
                let end = match args.get(1) {
                    Some(Value::Null) | None => None,
                    Some(v) => Some(to_number(v).map_err(EvalError::Message)?.trunc() as i64),
                };
                Ok(Value::String(utf16_slice(&s, start, end)))
            }
            "split" => {
                let limit = match args.get(1) {
                    Some(Value::Null) | None => None,
                    Some(v) => {
                        let n = to_number(v).map_err(EvalError::Message)?;
                        if n.is_nan() {
                            None
                        } else {
                            Some(n.max(0.0).trunc() as usize)
                        }
                    }
                };
                let parts: Vec<String> = match args.first() {
                    None | Some(Value::Null) => vec![s.clone()],
                    Some(Value::Regex(r)) => {
                        let re =
                            compile_js_regex(&r.pattern, &r.flags).map_err(EvalError::Message)?;
                        self.check_regex_input(&s)?;
                        re.split(&s).map(str::to_string).collect()
                    }
                    Some(Value::String(sep)) => {
                        if sep.is_empty() {
                            let units: Vec<u16> = s.encode_utf16().collect();
                            units
                                .into_iter()
                                .map(|u| String::from_utf16_lossy(&[u]))
                                .collect()
                        } else {
                            s.split(sep.as_str()).map(str::to_string).collect()
                        }
                    }
                    Some(other) => s
                        .split(to_js_string(other).as_str())
                        .map(str::to_string)
                        .collect(),
                };
                let mut parts = parts;
                if let Some(n) = limit {
                    parts.truncate(n);
                }
                Ok(Value::List(parts.into_iter().map(Value::String).collect()))
            }
            _ => Err(EvalError::Type(format!("string has no method `{name}`"))),
        }
    }

    fn date_method(
        &mut self,
        d: DateValue,
        name: &str,
        args: &[Value],
    ) -> Result<Value, EvalError> {
        match name {
            "date" => Ok(Value::Date(
                d.strip_time_zoned(self.context.timezone.as_ref()),
            )),
            "format" => {
                if args.len() != 1 {
                    return Err(EvalError::Type(
                        "format() takes a pattern string".to_string(),
                    ));
                }
                Ok(Value::String(d.format_moment(&to_js_string(&args[0]))))
            }
            "time" => Ok(Value::String(d.time_string())),
            "relative" => Ok(Value::String(d.relative(self.context.now_ms))),
            "isEmpty" => Ok(Value::Bool(false)),
            _ => Err(EvalError::Type(format!("date has no method `{name}`"))),
        }
    }

    fn eval_list_callback(
        &mut self,
        items: Vec<Value>,
        name: &str,
        callback: &Expr,
        initial: Option<Value>,
    ) -> Result<Value, EvalError> {
        match name {
            "filter" => {
                let mut out = Vec::new();
                for (index, item) in items.into_iter().enumerate() {
                    self.tick()?;
                    self.locals.push(vec![
                        ("value".to_string(), item.clone()),
                        ("index".to_string(), Value::Number(index as f64)),
                    ]);
                    let keep = self.eval_expr(callback);
                    self.locals.pop();
                    if truthy(&keep?) {
                        out.push(item);
                    }
                }
                Ok(Value::List(out))
            }
            "map" => {
                let mut out = Vec::with_capacity(items.len());
                for (index, item) in items.into_iter().enumerate() {
                    self.tick()?;
                    self.locals.push(vec![
                        ("value".to_string(), item),
                        ("index".to_string(), Value::Number(index as f64)),
                    ]);
                    let mapped = self.eval_expr(callback);
                    self.locals.pop();
                    out.push(mapped?);
                }
                Ok(Value::List(out))
            }
            "reduce" => {
                let mut acc = initial.unwrap_or(Value::Null);
                for (index, item) in items.into_iter().enumerate() {
                    self.tick()?;
                    self.locals.push(vec![
                        ("value".to_string(), item),
                        ("index".to_string(), Value::Number(index as f64)),
                        ("acc".to_string(), acc),
                    ]);
                    let next = self.eval_expr(callback);
                    self.locals.pop();
                    acc = next?;
                }
                Ok(acc)
            }
            _ => Err(EvalError::Type(format!("unknown list callback `{name}`"))),
        }
    }

    fn list_method(
        &mut self,
        items: Vec<Value>,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Value, EvalError> {
        match name {
            "isEmpty" => Ok(Value::Bool(items.is_empty())),
            "contains" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("contains() takes one value".to_string()));
                }
                Ok(Value::Bool(items.iter().any(|v| loose_eq(v, &args[0]))))
            }
            "containsAll" => {
                let wanted = list_needles(&args);
                Ok(Value::Bool(
                    wanted.iter().all(|w| items.iter().any(|v| loose_eq(v, w))),
                ))
            }
            "containsAny" => {
                let wanted = list_needles(&args);
                Ok(Value::Bool(
                    wanted.iter().any(|w| items.iter().any(|v| loose_eq(v, w))),
                ))
            }
            "join" => {
                let sep = match args.first() {
                    Some(v) => to_js_string(v),
                    None => ",".to_string(),
                };
                Ok(Value::String(
                    items
                        .iter()
                        .map(display_text)
                        .collect::<Vec<_>>()
                        .join(&sep),
                ))
            }
            "reverse" => {
                let mut out = items;
                out.reverse();
                Ok(Value::List(out))
            }
            "slice" => {
                let len = items.len() as i64;
                let norm = |i: i64| -> usize {
                    if i < 0 {
                        (len + i).clamp(0, len) as usize
                    } else {
                        i.clamp(0, len) as usize
                    }
                };
                let start = match args.first() {
                    Some(v) => norm(to_number(v).map_err(EvalError::Message)?.trunc() as i64),
                    None => 0,
                };
                let end = match args.get(1) {
                    Some(Value::Null) | None => items.len(),
                    Some(v) => norm(to_number(v).map_err(EvalError::Message)?.trunc() as i64),
                };
                if end <= start {
                    Ok(Value::List(Vec::new()))
                } else {
                    Ok(Value::List(items[start..end].to_vec()))
                }
            }
            "unique" => {
                let mut out: Vec<Value> = Vec::new();
                for item in items {
                    if !out.iter().any(|v| strict_eq(v, &item)) {
                        out.push(item);
                    }
                }
                Ok(Value::List(out))
            }
            "sort" => {
                let mut out = items;
                out.sort_by(|a, b| match (a, b) {
                    (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
                    (Value::Null, _) => std::cmp::Ordering::Greater,
                    (_, Value::Null) => std::cmp::Ordering::Less,
                    _ => compare_values(a, b)
                        .unwrap_or_else(|| display_text(a).cmp(&display_text(b))),
                });
                Ok(Value::List(out))
            }
            "flat" => {
                let depth = match args.first() {
                    Some(Value::Null) | None => 1usize,
                    Some(v) => {
                        let n = to_number(v).map_err(EvalError::Message)?;
                        if !n.is_finite() || n < 0.0 {
                            0
                        } else {
                            n.trunc() as usize
                        }
                    }
                };
                fn flatten(items: Vec<Value>, depth: usize, out: &mut Vec<Value>) {
                    for item in items {
                        match item {
                            Value::List(inner) if depth > 0 => flatten(inner, depth - 1, out),
                            other => out.push(other),
                        }
                    }
                }
                let mut out = Vec::new();
                flatten(items, depth, &mut out);
                Ok(Value::List(out))
            }
            "filter" | "map" | "reduce" => {
                let expr_src = match args.first() {
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => to_js_string(other),
                    None => {
                        return Err(EvalError::Type(format!(
                            "{name}() expects an expression string"
                        )));
                    }
                };
                let callback = parse_expr(&expr_src)
                    .map_err(|e| EvalError::Message(format!("{name}() expression: {e}")))?;
                match name {
                    "filter" => {
                        let mut out = Vec::new();
                        for (index, item) in items.into_iter().enumerate() {
                            self.tick()?;
                            self.locals.push(vec![
                                ("value".to_string(), item.clone()),
                                ("index".to_string(), Value::Number(index as f64)),
                            ]);
                            let keep = self.eval_expr(&callback);
                            self.locals.pop();
                            if truthy(&keep?) {
                                out.push(item);
                            }
                        }
                        Ok(Value::List(out))
                    }
                    "map" => {
                        let mut out = Vec::with_capacity(items.len());
                        for (index, item) in items.into_iter().enumerate() {
                            self.tick()?;
                            self.locals.push(vec![
                                ("value".to_string(), item),
                                ("index".to_string(), Value::Number(index as f64)),
                            ]);
                            let mapped = self.eval_expr(&callback);
                            self.locals.pop();
                            out.push(mapped?);
                        }
                        Ok(Value::List(out))
                    }
                    "reduce" => {
                        if args.len() < 2 {
                            return Err(EvalError::Type(
                                "reduce() takes an expression and an initial value".to_string(),
                            ));
                        }
                        let mut acc = args[1].clone();
                        for (index, item) in items.into_iter().enumerate() {
                            self.tick()?;
                            self.locals.push(vec![
                                ("value".to_string(), item),
                                ("index".to_string(), Value::Number(index as f64)),
                                ("acc".to_string(), acc),
                            ]);
                            let next = self.eval_expr(&callback);
                            self.locals.pop();
                            acc = next?;
                        }
                        Ok(acc)
                    }
                    _ => unreachable!(),
                }
            }
            "mean" | "stddev" | "median" => {
                let mut nums: Vec<f64> = items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Number(n) if n.is_finite() => Some(*n),
                        _ => None,
                    })
                    .collect();
                if nums.is_empty() {
                    return Ok(Value::Null);
                }
                match name {
                    "mean" => {
                        let sum: f64 = nums.iter().sum();
                        Ok(Value::Number(sum / nums.len() as f64))
                    }
                    "median" => {
                        nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                        let mid = nums.len() / 2;
                        if nums.len() % 2 == 1 {
                            Ok(Value::Number(nums[mid]))
                        } else {
                            Ok(Value::Number((nums[mid - 1] + nums[mid]) / 2.0))
                        }
                    }
                    "stddev" => {
                        let mean = nums.iter().sum::<f64>() / nums.len() as f64;
                        let var = nums.iter().map(|n| (n - mean) * (n - mean)).sum::<f64>()
                            / nums.len() as f64;
                        Ok(Value::Number(var.sqrt()))
                    }
                    _ => unreachable!(),
                }
            }
            _ => Err(EvalError::Type(format!("list has no method `{name}`"))),
        }
    }

    fn file_method(
        &mut self,
        path: String,
        name: &str,
        args: &[Value],
    ) -> Result<Value, EvalError> {
        match name {
            "asLink" => {
                if args.len() > 1 {
                    return Err(EvalError::Type(
                        "asLink() takes an optional display name".to_string(),
                    ));
                }
                let display = args.first().and_then(|v| match v {
                    Value::Null => None,
                    other => Some(to_js_string(other)),
                });
                Ok(Value::Link(LinkValue {
                    target: path.clone(),
                    resolved: Some(path),
                    display,
                }))
            }
            "hasLink" => {
                if args.len() != 1 {
                    return Err(EvalError::Type(
                        "hasLink() takes one file or link".to_string(),
                    ));
                }
                let target = match &args[0] {
                    Value::File(p) => p.clone(),
                    Value::Link(l) => l.resolved.clone().unwrap_or_else(|| l.target.clone()),
                    other => to_js_string(other),
                };
                let has = self
                    .scope_value(&path)
                    .is_some_and(|r| r.has_link_to(&target));
                Ok(Value::Bool(has))
            }
            "hasProperty" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("hasProperty() takes one name".to_string()));
                }
                let key = to_js_string(&args[0]);
                let has = self
                    .scope_value(&path)
                    .is_some_and(|r| r.has_property(&key));
                Ok(Value::Bool(has))
            }
            "hasTag" => {
                // Matches the tag itself or nested tags beneath it; with several arguments the
                // call is true when any one of them matches.
                if args.is_empty() {
                    return Err(EvalError::Type(
                        "hasTag() takes at least one tag".to_string(),
                    ));
                }
                let has = self.scope_value(&path).is_some_and(|r| {
                    args.iter().any(|v| {
                        let tag = to_js_string(v);
                        r.has_tag(&tag)
                    })
                });
                Ok(Value::Bool(has))
            }
            "inFolder" => {
                if args.len() != 1 {
                    return Err(EvalError::Type("inFolder() takes one folder".to_string()));
                }
                let folder = to_js_string(&args[0]);
                let inside = match self.scope_value(&path) {
                    Some(r) => r.in_folder(&folder),
                    None => {
                        let f = folder.trim().trim_matches('/');
                        f.is_empty() || {
                            let path_folder = path.rfind('/').map_or("", |i| &path[..i]);
                            path_folder == f
                                || path_folder
                                    .strip_prefix(f)
                                    .is_some_and(|r| r.starts_with('/'))
                        }
                    }
                };
                Ok(Value::Bool(inside))
            }
            "isEmpty" => Ok(Value::Bool(false)),
            _ => Err(EvalError::Type(format!("file has no method `{name}`"))),
        }
    }

    fn resolve_link(&self, link: &LinkValue) -> Option<String> {
        if let Some(path) = &link.resolved {
            return Some(path.clone());
        }
        let target = link.target.split('#').next().unwrap_or("").trim();
        self.snapshot.resolve_target(target).map(|f| f.path.clone())
    }

    fn link_method(
        &mut self,
        link: LinkValue,
        name: &str,
        args: &[Value],
    ) -> Result<Value, EvalError> {
        match name {
            "asFile" => Ok(match self.resolve_link(&link) {
                Some(p) => Value::File(p),
                None => Value::Null,
            }),
            "linksTo" => {
                if args.len() != 1 {
                    return Err(EvalError::Type(
                        "linksTo() takes one file or link".to_string(),
                    ));
                }
                let target = match &args[0] {
                    Value::File(p) => p.clone(),
                    Value::Link(l) => l.resolved.clone().unwrap_or_else(|| l.target.clone()),
                    other => to_js_string(other),
                };
                let Some(source) = self.resolve_link(&link) else {
                    return Ok(Value::Bool(false));
                };
                let has = self
                    .scope_value(&source)
                    .is_some_and(|r| r.has_link_to(&target));
                Ok(Value::Bool(has))
            }
            "isEmpty" => Ok(Value::Bool(false)),
            _ => Err(EvalError::Type(format!(
                "link has no method `{name}` (URLs and strings use string methods)"
            ))),
        }
    }
}

fn is_file_field(name: &str) -> bool {
    matches!(
        name,
        "name"
            | "basename"
            | "path"
            | "folder"
            | "ext"
            | "size"
            | "ctime"
            | "mtime"
            | "tags"
            | "links"
            | "backlinks"
            | "embeds"
            | "properties"
            | "file"
    )
}

fn string_needles(args: &[Value]) -> Result<Vec<String>, EvalError> {
    if args.is_empty() {
        return Err(EvalError::Type(
            "containsAll/containsAny need at least one value".to_string(),
        ));
    }
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Value::List(items) => {
                for item in items {
                    out.push(to_js_string(item));
                }
            }
            other => out.push(to_js_string(other)),
        }
    }
    Ok(out)
}

fn list_needles(args: &[Value]) -> Vec<Value> {
    if args.len() == 1
        && let Value::List(items) = &args[0]
    {
        return items.clone();
    }
    args.to_vec()
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut new_word = true;
    for c in s.chars() {
        if c.is_alphanumeric() || c == '_' {
            if new_word {
                for u in c.to_uppercase() {
                    out.push(u);
                }
                new_word = false;
            } else {
                for l in c.to_lowercase() {
                    out.push(l);
                }
            }
        } else {
            out.push(c);
            new_word = true;
        }
    }
    out
}

fn numeric_args(args: &[Value]) -> Vec<f64> {
    let mut out = Vec::new();
    for arg in args {
        if let Value::List(items) = arg {
            for item in items {
                if let Ok(n) = to_number(item) {
                    out.push(n);
                } else {
                    out.push(f64::NAN);
                }
            }
        } else {
            match to_number(arg) {
                Ok(n) => out.push(n),
                Err(_) => out.push(f64::NAN),
            }
        }
    }
    out
}

/// Convert a frontmatter [`PropertyValue`] into a Base [`Value`], parsing nested YAML kept as
/// `Other`, recognizing URLs, and parsing dates in the configured offset.
pub fn property_value_to_value(pv: &PropertyValue, offset_secs: i32) -> Value {
    property_value_to_value_zoned(pv, offset_secs, None)
}

/// Like [`property_value_to_value`], resolving property dates in the injected time zone.
pub fn property_value_to_value_zoned(
    pv: &PropertyValue,
    offset_secs: i32,
    zone: Option<&jiff::tz::TimeZone>,
) -> Value {
    match pv {
        PropertyValue::Text(s) => string_property_value(s),
        PropertyValue::List(items) => {
            Value::List(items.iter().map(|s| string_property_value(s)).collect())
        }
        PropertyValue::TypedList(items) => Value::List(
            items
                .iter()
                .map(|v| property_value_to_value_zoned(v, offset_secs, zone))
                .collect(),
        ),
        PropertyValue::Number(n) => Value::Number(*n),
        PropertyValue::Checkbox(b) => Value::Bool(*b),
        PropertyValue::Date(s) | PropertyValue::DateTime(s) => {
            match parse_date_zoned(s, offset_secs, zone) {
                Ok(d) => Value::Date(d),
                Err(_) => Value::String(s.clone()),
            }
        }
        PropertyValue::Other(raw) => {
            if let Some(node) = parse_embedded_yaml(raw) {
                yaml_node_to_value_zoned(&node, offset_secs, zone)
            } else {
                Value::String(raw.clone())
            }
        }
    }
}

fn string_property_value(s: &str) -> Value {
    if s.starts_with("http://") || s.starts_with("https://") {
        return Value::Url(s.to_string());
    }
    if let Some(inner) = s.strip_prefix("[[")
        && let Some(inner) = inner.strip_suffix("]]")
    {
        let (target_part, display) = match inner.split_once('|') {
            Some((target, display)) => (target, Some(display.trim().to_string())),
            None => (inner, None),
        };
        let target = target_part.trim();
        if !target.is_empty() {
            return Value::Link(LinkValue {
                target: target.to_string(),
                resolved: None,
                display: display.filter(|d| !d.is_empty()),
            });
        }
    }
    Value::String(s.to_string())
}

/// Parse a YAML fragment embedded in a frontmatter `Other` value by stripping the common
/// indentation of its non-blank lines. Returns `None` when it is not a mapping/sequence/scalar.
pub fn parse_embedded_yaml(raw: &str) -> Option<YamlNode> {
    let trimmed = raw.trim_end();
    if trimmed.trim().is_empty() {
        return None;
    }
    // Keep the first content line's indentation so nested blocks dedent uniformly.
    let lines: Vec<&str> = trimmed
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let first_content = lines.iter().position(|l| !l.trim().is_empty())?;
    let lines = &lines[first_content..];
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ').count())
        .min()
        .unwrap_or(0);
    let normalized: Vec<String> = lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                let skip = l
                    .char_indices()
                    .nth(min_indent)
                    .map_or(l.len(), |(idx, _)| idx);
                l[skip..].to_string()
            }
        })
        .collect();
    let text = normalized.join("\n");
    parse_yaml(&text).ok()
}

/// Convert a YAML node (from nested frontmatter or inline data) to a Base value.
pub fn yaml_node_to_value(node: &YamlNode) -> Value {
    yaml_node_to_value_zoned(node, 0, None)
}

/// Convert a YAML node with dates resolved in the injected offset/time zone.
pub fn yaml_node_to_value_zoned(
    node: &YamlNode,
    offset_secs: i32,
    zone: Option<&jiff::tz::TimeZone>,
) -> Value {
    match &node.kind {
        YamlKind::Null => Value::Null,
        YamlKind::Bool(b) => Value::Bool(*b),
        YamlKind::Integer(i) => Value::Number(*i as f64),
        YamlKind::Float(f) => Value::Number(*f),
        YamlKind::String(s) => {
            if looks_like_iso_date(s)
                && let Ok(d) = parse_date_zoned(s, offset_secs, zone)
            {
                return Value::Date(d);
            }
            string_property_value(s)
        }
        YamlKind::Sequence(items) => Value::List(
            items
                .iter()
                .map(|item| yaml_node_to_value_zoned(item, offset_secs, zone))
                .collect(),
        ),
        YamlKind::Mapping(entries) => Value::Object(
            entries
                .iter()
                .map(|e| {
                    (
                        e.key.clone(),
                        yaml_node_to_value_zoned(&e.value, offset_secs, zone),
                    )
                })
                .collect(),
        ),
    }
}

fn looks_like_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..10].iter().all(u8::is_ascii_digit)
        && (b.len() == 10 || matches!(b[10], b'T' | b't' | b' '))
}

/// Display text for any value (re-exported convenience).
pub fn value_text(value: &Value) -> String {
    display_text(value)
}

/// Evaluate a formula's expression for every file in a snapshot (mostly for tests/diagnostics).
pub fn evaluate_formula_for_all(
    doc: &BaseDoc,
    compiled: &CompiledDoc,
    snapshot: &BaseSnapshot,
    context: &EvalContext,
    name: &str,
) -> Vec<(String, Result<Value, EvalError>)> {
    let evaluator = Evaluator::new(doc, compiled, snapshot, context);
    let mut out = Vec::new();
    for file in &snapshot.files {
        let mut row = evaluator.row(&file.path);
        out.push((file.path.clone(), row.eval_formula(name)));
    }
    out
}

/// The record lookup helper used by the view model for `file` fields without evaluation.
pub fn file_record_for<'a>(snapshot: &'a BaseSnapshot, path: &str) -> Option<&'a FileRecord> {
    snapshot.get_folded(path)
}

/// File category of a path when it is not in the snapshot (helper for UI/summary placeholders).
pub fn category_for_path(path: &str) -> FileCategory {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "md" => FileCategory::Note,
        "base" => FileCategory::Base,
        "pdf" => FileCategory::Pdf,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" => FileCategory::Image,
        _ => FileCategory::Other,
    }
}

/// Evaluate an object literal field without re-parsing (helper for tests).
pub fn object_literal(fields: &[(&str, Value)]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect(),
    )
}

/// The list of global function names, for autocomplete/validation.
pub fn global_function_names() -> &'static [&'static str] {
    GLOBAL_FUNCTIONS
}

/// The list of method names for a value type, for autocomplete/validation.
pub fn method_names(type_name: &str) -> &'static [&'static str] {
    match type_name {
        "string" | "url" | "html" | "image" => &[
            "contains",
            "containsAll",
            "containsAny",
            "startsWith",
            "endsWith",
            "isEmpty",
            "lower",
            "title",
            "trim",
            "replace",
            "repeat",
            "reverse",
            "slice",
            "split",
        ],
        "number" => &["abs", "ceil", "floor", "round", "toFixed", "isEmpty"],
        "date" => &["date", "format", "time", "relative", "isEmpty"],
        "list" => &[
            "contains",
            "containsAll",
            "containsAny",
            "filter",
            "map",
            "reduce",
            "flat",
            "join",
            "reverse",
            "slice",
            "sort",
            "unique",
            "isEmpty",
            "mean",
            "stddev",
            "median",
        ],
        "object" => &["isEmpty", "keys", "values"],
        "file" => &["asLink", "hasLink", "hasProperty", "hasTag", "inFolder"],
        "link" => &["asFile", "linksTo"],
        "regex" => &["matches"],
        "duration" => &["isEmpty"],
        _ => &["isTruthy", "isType", "toString", "isEmpty"],
    }
}

/// Collect formula references from an expression (re-exported for editor validation).
pub fn expression_formula_refs(expr: &Expr) -> Vec<(String, crate::yaml::Span)> {
    let mut out = Vec::new();
    formula_references(expr, &mut out);
    out
}

/// Validate an expression for the formula editor: returns parsed refs plus any error text.
pub fn validate_expression(expr: &str) -> Result<Expr, String> {
    parse_expr(expr).map_err(|e| format!("line {}: {}", e.line, e.message))
}

/// Unused helper kept to make `ObjectField` available for callers building expressions.
pub fn object_field(key: &str, value: Expr) -> ObjectField {
    let span = value.span;
    ObjectField {
        key: key.to_string(),
        key_span: span,
        value,
    }
}
