#![no_main]
// The Bases expression parser/evaluator and prepared-document evaluation must never panic and must
// stay bounded by the step, recursion, row and diagnostic budgets for arbitrary UTF-8.
use libfuzzer_sys::fuzz_target;
use regolith_markdown_base::{
    EvalContext, EvalLimits, EvaluateOptions, MemoryData, compile_doc, eval_expression,
    evaluate_source, parse_base_doc, parse_expr,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = parse_expr(text);

        let document = parse_base_doc("");
        let compiled = compile_doc(&document, "");
        let data = MemoryData::default();
        let snapshot = data.snapshot();
        let mut context = EvalContext::default();
        context.limits = EvalLimits {
            max_steps: 20_000,
            max_rows: 32,
            max_recursion: 24,
            max_diagnostics: 20,
            max_time_ms: 1_000,
        };
        let _ = eval_expression(
            text,
            &document,
            &compiled,
            &snapshot,
            &context,
            Some("fuzz.md"),
        );
        let result = evaluate_source(text, &data, &EvaluateOptions::default(), &context);
        for diagnostic in &result.diagnostics {
            assert!(diagnostic.line >= 1 && diagnostic.col >= 1);
        }
    }
});
