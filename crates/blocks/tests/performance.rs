//! Performance budgets and hostile inputs of 6.18.11 (REQ-BLK-3, REQ-BLK-11; AC-BLK-2).
//!
//! The budgets are the specification's (a chart of 1,000 points under 50 ms; a sanitized 60 KB
//! hostile block under 200 ms). A debug build is slower by a large factor, so the limits are
//! multiplied by 20 there and the real check is `cargo test --release -p regolith-markdown-blocks
//! --test performance`, which the owner runs (6.18.13). Written, not compiled (D54).

use std::time::{Duration, Instant};

use regolith_markdown_blocks::chart::{ChartTheme, parse_chart, render_chart};
use regolith_markdown_blocks::sanitize::{sanitize_html, verify_html_output};

fn budget(ms: u64) -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(ms * 20)
    } else {
        Duration::from_millis(ms)
    }
}

#[test]
fn req_blk_3d_a_a_chart_of_1000_points_draws_within_budget() {
    let values: Vec<String> = (0..1000).map(|i| ((i * 37) % 101).to_string()).collect();
    let src = format!(
        "type: line\nseries:\n  - name: a\n    values: [{}]\n",
        values.join(", ")
    );
    let started = Instant::now();
    let spec = parse_chart(&src).expect("parse");
    let svg = render_chart(&spec, &ChartTheme::default(), 640);
    let took = started.elapsed();
    assert!(svg.svg.starts_with("<svg"));
    assert!(
        took <= budget(50),
        "a 1000-point chart took {took:?}, budget {:?}",
        budget(50)
    );
}

#[test]
fn req_blk_3d_b_a_hostile_60_kb_html_block_is_sanitized_within_budget_and_the_output_is_valid() {
    let unit = "<div style=\"color: red; background: url(javascript:x)\" onclick=\"x()\"><script>alert(1)</script><a href=\"javascript:x\">x</a></div>";
    let mut src = String::new();
    while src.len() + unit.len() < 60_000 {
        src.push_str(unit);
    }
    let started = Instant::now();
    let out = sanitize_html(&src);
    let took = started.elapsed();
    assert!(
        took <= budget(200),
        "the hostile block took {took:?}, budget {:?}",
        budget(200)
    );
    if let Ok(h) = out {
        assert!(
            verify_html_output(&h.html).is_ok(),
            "the output passes the verifier"
        );
        assert!(
            !h.html.contains("javascript:")
                && !h.html.contains("onclick")
                && !h.html.contains("alert")
        );
    }
}

#[test]
fn req_blk_3d_c_deep_nesting_and_huge_numbers_never_panic_and_stay_bounded() {
    let deep = "<div>".repeat(5000);
    let _ = sanitize_html(&deep);
    let _ = parse_chart("type: bar\nseries:\n  - values: [1e400, 99999999999999999999999999]\n");
    let _ = parse_chart("type: bar\nseries:\n  - values: [-0, 0.0000000000000000000000000001]\n");
}

#[test]
fn req_blk_11c_yaml_anchors_aliases_and_tags_are_refused_with_a_position() {
    for src in [
        "a: &x 1\nb: *x\n",
        "a: !!str 1\n",
        "base: &b\n  k: 1\nmerged:\n  <<: *b\n",
    ] {
        let err = regolith_markdown_syntax::parse_yaml(src)
            .expect_err("refused by the strict subset (D71)");
        assert!(err.line >= 1 && err.col >= 1, "{src:?}: {err:?}");
    }
}

#[test]
fn req_blk_3d_d_a_query_over_10000_notes_is_within_budget_cold_and_from_the_cache() {
    use regolith_markdown_blocks::chart::ChartTheme;
    use regolith_markdown_blocks::query::{Budget, Clock, MemoryData, NoteRow};
    use regolith_markdown_blocks::{BlockCache, BlockKey, RenderContext, render_block};
    use regolith_markdown_tasks::Weekday;
    let notes: Vec<NoteRow> = (0..10_000)
        .map(|i| NoteRow {
            path: format!("notes/{i}.md"),
            name: format!("{i}.md"),
            folder: "notes".into(),
            title: format!("Note {i}"),
            ext: "md".into(),
            modified_secs: 1_790_000_000 - i as i64 * 60,
            size: 2_000 + i as u64,
            tags: if i % 7 == 0 {
                vec!["project".into()]
            } else {
                Vec::new()
            },
            aliases: Vec::new(),
            props: Vec::new(),
            links_out: i % 5,
            links_in: i % 3,
            orphan: i % 11 == 0,
            headings: 2,
            open_tasks: i % 4,
            unresolved_links: 0,
            words: 300,
        })
        .collect();
    let data = MemoryData {
        version: 1,
        notes,
        ..Default::default()
    };
    let src = "from: notes\nwhere:\n  tags: project\nsort: [-modified]\nlimit: 50\nview: list\n";
    let theme = ChartTheme::default();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let ctx = RenderContext {
        query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
        theme: &theme,
        width: 600,
        data: Some(&data),
        clock: Clock::from_unix(1_790_000_000, 0, Weekday::Monday),
        budget: Budget::scan_only(1_000_000),
        cancel: &cancel,
    };
    let started = Instant::now();
    let out = render_block("rg-query", src, &ctx);
    let cold = started.elapsed();
    assert!(
        matches!(out, regolith_markdown_blocks::BlockOutput::Query(_)),
        "{out:?}"
    );
    assert!(
        cold <= budget(250),
        "a query over 10,000 notes took {cold:?}, budget {:?}",
        budget(250)
    );

    let key = BlockKey::new("rg-query", src, "light", 600);
    let mut cache = BlockCache::new(4);
    cache.insert(key.clone(), out);
    let started = Instant::now();
    for _ in 0..1000 {
        let _ = cache.lookup(&key);
    }
    let warm = started.elapsed() / 1000;
    assert!(
        warm <= budget(1),
        "a cached lookup took {warm:?} on average"
    );
}
