//! Performance budgets for large synthetic vaults (ticket Slice 5).
//!
//! Budgets follow the ticket's documented targets: a 10k-note base with a simple filter, formula,
//! sort and summary evaluates within 250 ms in a release build, and a 50k-note vault evaluation is
//! bounded by the injected time budget and returns cancellable partial results. A debug build is
//! much slower, so like `crates/blocks/tests/performance.rs` the limits are multiplied by 20 there;
//! the real check is `cargo test --release -p regolith-markdown-base --test performance`.
//!
//! The crate is pure: these tests only build in-memory `MemoryData` rows and inject a clock; no
//! files are read or written and no real clock is consulted by the evaluator.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use regolith_markdown_base::*;
use regolith_markdown_syntax::PropertyValue;

fn budget(ms: u64) -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(ms * 20)
    } else {
        Duration::from_millis(ms)
    }
}

fn synthetic_vault(files: usize) -> MemoryData {
    let records: Vec<FileRecord> = (0..files)
        .map(|i| {
            let status = match i % 4 {
                0 => "archived",
                1 => "active",
                2 => "draft",
                _ => "active",
            };
            let mut rec = FileRecord::new(format!("notes/{i:06}.md"), FileCategory::Note);
            rec.size = 2_000 + (i % 500) as u64;
            rec.mtime_ns = 1_700_000_000_000_000_000 + i as i128 * 1_000_000;
            rec.created_ns = Some(1_600_000_000_000_000_000 + i as i128 * 1_000_000);
            rec.properties = vec![
                (
                    "status".to_string(),
                    PropertyValue::Text(status.to_string()),
                ),
                ("price".to_string(), PropertyValue::Number((i % 100) as f64)),
                (
                    "category".to_string(),
                    PropertyValue::Text(format!("cat-{}", i % 7)),
                ),
            ];
            rec.tags = if i % 5 == 0 {
                vec!["project/alpha".to_string()]
            } else {
                Vec::new()
            };
            rec
        })
        .collect();
    MemoryData::new(1, records)
}

#[test]
fn req_base_perf_10k_vault_simple_view_within_budget() {
    let data = synthetic_vault(10_000);
    let source = "filters: 'note.status == \"active\"'\nformulas:\n  total: 'note.price * 2'\nviews:\n  - type: table\n    name: V\n    order: [file.name, note.status, formula.total]\n    sort:\n      - property: formula.total\n        direction: DESC\n    summaries:\n      formula.total: Average\n";
    let context = EvalContext::fixed(1_700_000_000_000, 0);
    let started = Instant::now();
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &context);
    let took = started.elapsed();
    assert!(!result.fatal, "{:?}", result.diagnostics);
    assert!(!result.partial);
    assert_eq!(result.rows.len(), 5_000);
    assert!(
        result.rows[0]
            .value("formula.total")
            .map(|c| c.display() == "198")
            .unwrap_or(false)
    );
    assert!(
        result
            .summaries
            .iter()
            .any(|s| s.property == "formula.total"),
        "summary missing"
    );
    assert!(
        took <= budget(250),
        "a 10k-note base took {took:?}, budget {:?}",
        budget(250)
    );
}

#[test]
fn req_base_perf_50k_vault_budgeted_cancellable_evaluation() {
    let data = synthetic_vault(50_000);
    let source = "filters: 'note.status != \"archived\" && note.price >= 0'\nformulas:\n  total: 'note.price * 2'\nviews:\n  - type: table\n    name: V\n    order: [file.name, note.status, formula.total]\n    sort:\n      - property: formula.total\n        direction: DESC\n    summaries:\n      formula.total: Sum\n";
    let counter = Arc::new(AtomicU64::new(0));
    let clock_counter = Arc::clone(&counter);
    let mut context = EvalContext::fixed(1_700_000_000_000, 0);
    context.limits.max_time_ms = 5;
    context.clock = Some(EvalClock::new(move || {
        clock_counter.fetch_add(1, Ordering::Relaxed)
    }));
    let started = Instant::now();
    let result = evaluate_source(source, &data, &EvaluateOptions::default(), &context);
    let took = started.elapsed();
    assert!(result.partial, "the soft time budget must stop evaluation");
    assert!(result.rows.len() < 50_000);
    assert!(
        counter.load(Ordering::Relaxed) > 0,
        "injected clock was consulted"
    );
    assert!(
        result
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("time budget"),
        "{:?}",
        result.notice
    );
    assert!(
        took <= budget(250),
        "the budgeted 50k evaluation took {took:?}, budget {:?}",
        budget(250)
    );
}
