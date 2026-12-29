//! Formula and custom-summary compilation: parsing, dependency graph, cycles and diagnostics.

use std::collections::{BTreeMap, BTreeSet};

use crate::expr::{Expr, ExprError, formula_references, parse_expr};
use crate::schema::{BaseDoc, Diagnostic, Severity};
use crate::yaml::{SourceMap, Span};

/// A parsed formula with its source span.
#[derive(Clone, Debug)]
pub struct CompiledFormula {
    /// Formula name.
    pub name: String,
    /// Parsed expression, or `None` when parsing failed.
    pub expr: Option<Expr>,
    /// Parse error message when `expr` is `None`.
    pub error: Option<String>,
    /// YAML span of the expression scalar.
    pub span: Span,
}

/// A parsed custom summary with its source span.
#[derive(Clone, Debug)]
pub struct CompiledSummary {
    /// Summary name.
    pub name: String,
    /// Parsed expression.
    pub expr: Option<Expr>,
    /// Parse error message when `expr` is `None`.
    pub error: Option<String>,
    /// YAML span of the expression scalar.
    pub span: Span,
}

/// All formulas and summaries compiled from a document, plus dependency diagnostics.
#[derive(Clone, Debug, Default)]
pub struct CompiledDoc {
    /// Formulas by name (first definition wins; duplicate diagnostics are in `BaseDoc`).
    pub formulas: BTreeMap<String, CompiledFormula>,
    /// Custom summaries by name.
    pub summaries: BTreeMap<String, CompiledSummary>,
    /// Dependency diagnostics (parse errors, missing references, cycles, override warnings).
    pub diagnostics: Vec<Diagnostic>,
    /// Detected cycles, each as a path `a -> b -> a`.
    pub cycles: Vec<Vec<String>>,
    /// Formula dependency graph (including edges to missing names).
    pub dependencies: BTreeMap<String, Vec<String>>,
    /// Topologically ordered acyclic formulas (dependencies first).
    pub order: Vec<String>,
}

/// Built-in summary names (lower-cased) for override detection.
pub const BUILTIN_SUMMARIES: [&str; 13] = [
    "average",
    "min",
    "max",
    "sum",
    "range",
    "median",
    "stddev",
    "earliest",
    "latest",
    "checked",
    "unchecked",
    "empty",
    "filled",
];

/// Whether `name` is a built-in summary name (case-insensitive). `Unique` is included separately.
pub fn is_builtin_summary(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "unique" || BUILTIN_SUMMARIES.contains(&lower.as_str())
}

fn error_for_expr(source: &str, span: Span, err: &ExprError) -> Diagnostic {
    let map = SourceMap::new(source);
    let lc = map.line_col(span.start);
    let line = lc.line.saturating_add(err.line.saturating_sub(1));
    let col = if err.line <= 1 {
        lc.col.saturating_add(err.col.saturating_sub(1))
    } else {
        err.col
    };
    Diagnostic {
        severity: Severity::Error,
        line,
        col,
        span,
        message: err.message.clone(),
    }
}

/// Compile all formulas and custom summaries of `doc`.
pub fn compile_doc(doc: &BaseDoc, source: &str) -> CompiledDoc {
    let mut compiled = CompiledDoc::default();
    for f in &doc.formulas {
        match parse_expr(&f.expr) {
            Ok(expr) => {
                compiled.formulas.insert(
                    f.name.clone(),
                    CompiledFormula {
                        name: f.name.clone(),
                        expr: Some(expr),
                        error: None,
                        span: f.expr_span,
                    },
                );
            }
            Err(err) => {
                compiled
                    .diagnostics
                    .push(error_for_expr(source, f.expr_span, &err));
                compiled.formulas.insert(
                    f.name.clone(),
                    CompiledFormula {
                        name: f.name.clone(),
                        expr: None,
                        error: Some(err.to_string()),
                        span: f.expr_span,
                    },
                );
            }
        }
    }
    for s in &doc.summaries {
        if is_builtin_summary(&s.name) {
            compiled.diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                line: SourceMap::new(source).line_col(s.key_span.start).line,
                col: SourceMap::new(source).line_col(s.key_span.start).col,
                span: s.key_span,
                message: format!(
                    "custom summary `{}` overrides the built-in summary of the same name",
                    s.name
                ),
            });
        }
        match parse_expr(&s.expr) {
            Ok(expr) => {
                compiled.summaries.insert(
                    s.name.clone(),
                    CompiledSummary {
                        name: s.name.clone(),
                        expr: Some(expr),
                        error: None,
                        span: s.expr_span,
                    },
                );
            }
            Err(err) => {
                compiled
                    .diagnostics
                    .push(error_for_expr(source, s.expr_span, &err));
                compiled.summaries.insert(
                    s.name.clone(),
                    CompiledSummary {
                        name: s.name.clone(),
                        expr: None,
                        error: Some(err.to_string()),
                        span: s.expr_span,
                    },
                );
            }
        }
    }

    // Dependencies: only formula.* references are formula dependencies.
    let names: BTreeSet<String> = compiled.formulas.keys().cloned().collect();
    let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, f) in &compiled.formulas {
        let mut refs = Vec::new();
        if let Some(expr) = &f.expr {
            let mut raw = Vec::new();
            formula_references(expr, &mut raw);
            for (dep, span) in raw {
                // Self-reference is a one-node cycle; still report it as a dependency.
                refs.push(dep.clone());
                if !names.contains(&dep) {
                    let map = SourceMap::new(source);
                    let lc = map.line_col(f.span.start);
                    compiled.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        line: lc.line,
                        col: lc.col,
                        span,
                        message: format!("formula `{name}` references missing formula `{dep}`"),
                    });
                }
            }
        }
        refs.sort();
        refs.dedup();
        deps.insert(name.clone(), refs);
    }
    compiled.dependencies = deps.clone();

    // Cycle detection (DFS colours). Report each cycle once.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        White,
        Grey,
        Black,
    }
    let mut colors: BTreeMap<String, Color> =
        names.iter().map(|n| (n.clone(), Color::White)).collect();
    let mut stack: Vec<String> = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn visit(
        node: &str,
        deps: &BTreeMap<String, Vec<String>>,
        colors: &mut BTreeMap<String, Color>,
        stack: &mut Vec<String>,
        cycles: &mut Vec<Vec<String>>,
        diagnostics: &mut Vec<Diagnostic>,
        compiled_formulas: &BTreeMap<String, CompiledFormula>,
        source: &str,
    ) {
        colors.insert(node.to_string(), Color::Grey);
        stack.push(node.to_string());
        for dep in deps.get(node).into_iter().flatten() {
            if !colors.contains_key(dep) {
                // Missing reference, already diagnosed above.
                continue;
            }
            match colors.get(dep).copied().unwrap_or(Color::White) {
                Color::White => {
                    visit(
                        dep,
                        deps,
                        colors,
                        stack,
                        cycles,
                        diagnostics,
                        compiled_formulas,
                        source,
                    );
                }
                Color::Grey => {
                    if let Some(pos) = stack.iter().position(|s| s == dep) {
                        let mut cycle: Vec<String> = stack[pos..].to_vec();
                        cycle.push(dep.clone());
                        // Only report a cycle if none already contains it.
                        if !cycles.iter().any(|c| c == &cycle) {
                            let span = compiled_formulas
                                .get(dep)
                                .map(|f| f.span)
                                .unwrap_or_default();
                            let lc = SourceMap::new(source).line_col(span.start);
                            diagnostics.push(Diagnostic {
                                severity: Severity::Error,
                                line: lc.line,
                                col: lc.col,
                                span,
                                message: format!(
                                    "circular formula reference: {}",
                                    cycle.join(" -> ")
                                ),
                            });
                            cycles.push(cycle);
                        }
                    }
                }
                Color::Black => {}
            }
        }
        stack.pop();
        colors.insert(node.to_string(), Color::Black);
    }
    for name in &names {
        if colors.get(name).copied() == Some(Color::White) {
            visit(
                name,
                &deps,
                &mut colors,
                &mut stack,
                &mut compiled.cycles,
                &mut compiled.diagnostics,
                &compiled.formulas,
                source,
            );
        }
    }

    // A simple topological order of acyclic formulas (dependencies first). Cyclic formulas are
    // left out of the order but still present in `formulas`; evaluation reports the cycle error.
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut order = Vec::new();
    fn topo(
        node: &str,
        deps: &BTreeMap<String, Vec<String>>,
        visited: &mut BTreeSet<String>,
        visiting: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) {
        if visited.contains(node) || visiting.contains(node) {
            return;
        }
        visiting.insert(node.to_string());
        for dep in deps.get(node).into_iter().flatten() {
            if deps.contains_key(dep) {
                topo(dep, deps, visited, visiting, order);
            }
        }
        visiting.remove(node);
        if visited.insert(node.to_string()) {
            order.push(node.to_string());
        }
    }
    let mut visiting = BTreeSet::new();
    for name in &names {
        topo(name, &deps, &mut visited, &mut visiting, &mut order);
    }
    // Drop formulas in any cycle from the usable order.
    let cyclic: BTreeSet<String> = compiled
        .cycles
        .iter()
        .flatten()
        .filter(|n| n.as_str() != "")
        .cloned()
        .collect();
    compiled.order = order.into_iter().filter(|n| !cyclic.contains(n)).collect();
    compiled
}

impl CompiledDoc {
    /// The names of formulas in a cycle containing `name`.
    pub fn cycle_for<'a>(&'a self, name: &str) -> Option<&'a [String]> {
        self.cycles
            .iter()
            .find(|cycle| cycle.iter().any(|n| n == name))
            .map(Vec::as_slice)
    }
}
