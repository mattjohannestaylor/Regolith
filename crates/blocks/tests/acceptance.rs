//! Acceptance tests of section 6.18 (rich blocks and query blocks), one or more per requirement.
//! Written against the interfaces of this crate; the tests that need the editor or the window live
//! with those crates and stay in `acceptance_pending.rs` until their interfaces exist.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regolith_markdown_blocks::block::{BlockCache, BlockKey, BlockOutput, Lookup, RenderContext};
use regolith_markdown_blocks::chart::{ChartTheme, parse_chart, render_chart};
use regolith_markdown_blocks::query::*;
use regolith_markdown_blocks::sanitize::{
    HTML_ELEMENTS, SVG_ELEMENTS, sanitize_html, sanitize_svg, verify_html_output, verify_svg_output,
};
use regolith_markdown_blocks::{
    DEFAULT_BLOCK_TIMEOUT, QUERY_DEBOUNCE_MS, RefreshPlan, STARTERS, plan_print, render_block,
    starter, width_bucket,
};
use regolith_markdown_index::{
    Index, IndexError, IndexOptions, IndexSource, SourceFile, open_index,
};
use regolith_markdown_syntax::{
    BLOCK_KINDS, ParseOptions, SyntaxSnapshot, block_kind, block_source, find_blocks, line_start,
    parse,
};
use regolith_markdown_tasks::{
    Date, DueRange, IndexedTask, StatusFilter, TaskError, TaskFilter, ToggleOptions, View, Weekday,
    line_hash, parse_task_line, verified_toggle,
};
use regolith_markdown_testkit::rng::{DEFAULT_SEED, Rng};

// ---- helpers ----------------------------------------------------------------------------------

fn d(y: i32, m: u8, day: u8) -> Date {
    Date {
        year: y,
        month: m,
        day,
    }
}

/// Thursday 2026-10-29, 12:00 UTC, weeks start on Monday.
fn clock() -> Clock {
    Clock::from_unix(
        days_from_date(d(2026, 10, 29)) * 86_400 + 12 * 3600,
        0,
        Weekday::Monday,
    )
}

fn note(path: &str, size: u64, tags: &[&str], days_ago: i64, orphan: bool) -> NoteRow {
    let (folder, file) = match path.rsplit_once('/') {
        Some((f, n)) => (f.to_string(), n),
        None => (String::new(), path),
    };
    let name = file.trim_end_matches(".md").to_string();
    NoteRow {
        path: path.to_string(),
        title: name.clone(),
        name,
        folder,
        ext: "md".to_string(),
        modified_secs: clock().now_secs - days_ago * 86_400,
        size,
        tags: tags.iter().map(|t| t.to_string()).collect(),
        aliases: Vec::new(),
        props: Vec::new(),
        links_out: 0,
        links_in: 0,
        orphan,
        headings: 1,
        open_tasks: 0,
        unresolved_links: 0,
        words: (size / 6) as usize,
    }
}

fn task(path: &str, line: usize, text: &str, heading: Option<&str>) -> TaskItem {
    let parsed = parse_task_line(text).unwrap_or_else(|| panic!("not a task: {text}"));
    let (folder, file) = match path.rsplit_once('/') {
        Some((f, n)) => (f.to_string(), n),
        None => (String::new(), path),
    };
    TaskItem {
        indexed: IndexedTask {
            path: path.to_string(),
            line,
            line_start: line * 40,
            text: text.to_string(),
            task: parsed,
        },
        name: file.trim_end_matches(".md").to_string(),
        folder,
        heading: heading.map(str::to_string),
    }
}

/// Six notes and six tasks with known values; rows are in the orders `QueryData` names.
fn sample() -> MemoryData {
    let mut zed = note("Zed.md", 9000, &["home"], 10, false);
    zed.props = vec![
        ("rating".into(), Value::Num(3.0)),
        ("status".into(), Value::Text("draft".into())),
    ];
    let notes = vec![
        note("Café.md", 2000, &[], 400, true),
        note("Daily/2026-10-29.md", 120, &["daily"], 0, false),
        note("Inbox.md", 80, &["Work"], 3, true),
        note("Projects/Alpha.md", 3000, &["work", "work/alpha"], 1, false),
        note("Projects/Beta.md", 500, &["work"], 40, false),
        zed,
    ];
    let tasks = vec![
        task(
            "Projects/Alpha.md",
            4,
            "- [ ] write report \u{1F4C5} 2026-10-30 \u{23EB} #work",
            Some("Plan"),
        ),
        task(
            "Projects/Alpha.md",
            6,
            "- [x] done thing \u{2705} 2026-10-01",
            Some("Plan"),
        ),
        task(
            "Projects/Beta.md",
            2,
            "- [ ] call bank \u{1F4C5} 2026-11-20",
            None,
        ),
        task("Inbox.md", 0, "- [ ] someday", None),
        task("Inbox.md", 1, "- [-] cancelled \u{1F4C5} 2026-10-31", None),
        task(
            "Zed.md",
            3,
            "- [ ] overdue \u{1F4C5} 2026-10-20 \u{1F53D} #home",
            Some("Later"),
        ),
    ];
    let tags = tag_items(notes.iter().map(|n| n.tags.as_slice()));
    MemoryData {
        version: 1,
        notes,
        tasks,
        links: Vec::new(),
        tags,
        headings: Vec::new(),
        views: Vec::new(),
    }
}

fn run_at(src: &str, data: &dyn QueryData, clock: &Clock) -> QueryResult {
    let q = parse_query(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    let cancel = AtomicBool::new(false);
    evaluate(&q, data, clock, &Budget::scan_only(MAX_SCAN), &cancel)
        .unwrap_or_else(|e| panic!("{src}\n{e}"))
}

fn run(src: &str, data: &dyn QueryData) -> QueryResult {
    run_at(src, data, &clock())
}

fn ids(r: &QueryResult) -> Vec<String> {
    r.groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .map(|row| match &row.target {
            Some(RowTarget::Note { path }) => path.clone(),
            Some(RowTarget::Task(t)) => format!("{}:{}", t.path, t.line),
            Some(RowTarget::Tag(t)) => t.clone(),
            Some(RowTarget::Line { path, heading }) => format!("{path}#{heading}"),
            None => match row.cells.first() {
                Some(Cell::Text(t)) => t.clone(),
                other => format!("{other:?}"),
            },
        })
        .collect()
}

fn theme() -> ChartTheme {
    ChartTheme::default()
}

fn with_ctx<T>(data: Option<&dyn QueryData>, f: impl FnOnce(&RenderContext<'_>) -> T) -> T {
    let theme = theme();
    let cancel = AtomicBool::new(false);
    let ctx = RenderContext {
        query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
        theme: &theme,
        width: 600,
        data,
        clock: clock(),
        budget: Budget::scan_only(MAX_SCAN),
        cancel: &cancel,
    };
    f(&ctx)
}

fn tree(text: &str) -> Arc<dyn SyntaxSnapshot> {
    parse(text, &ParseOptions::default()).snapshot()
}

fn is_error(o: &BlockOutput) -> bool {
    matches!(o, BlockOutput::Error(_))
}

// ---- REQ-BLK -----------------------------------------------------------------------------------

#[test]
fn req_blk_1_the_sample_notes_hold_exactly_the_registered_blocks_and_they_all_render() {
    let data = sample();
    for file in [
        "test_vaults/test_vault_primary/blocks/Rich blocks.md",
        "test_vaults/test_vault_primary/blocks/Queries.md",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(file);
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let snap = tree(&text);
        let found = find_blocks(&text, snap.as_ref());
        assert!(!found.is_empty(), "{file}");
        for b in &found {
            let src = block_source(&text, b, line_start(&text, b.range.start));
            let out = with_ctx(Some(&data), |c| render_block(b.kind, &src, c));
            assert!(!is_error(&out), "{file}: {} block failed: {out:?}", b.kind);
        }
        if file.ends_with("Rich blocks.md") {
            let kinds: Vec<&str> = found.iter().map(|b| b.kind).collect();
            assert_eq!(
                kinds,
                vec!["rg-chart", "rg-html", "rg-svg"],
                "the plain ```html fence stays code"
            );
        }
    }
}

#[test]
fn req_blk_3_a_result_is_cached_by_kind_content_theme_width_and_for_queries_version_and_day() {
    let key = |theme: &str, w: u32| BlockKey::new("rg-query", "from: notes", theme, w);
    let base = key("dark", 600).with_query(7, d(2026, 10, 29));
    assert_eq!(
        base,
        key("dark", 590).with_query(7, d(2026, 10, 29)),
        "widths share a bucket"
    );
    assert_ne!(base, key("dark", 700).with_query(7, d(2026, 10, 29)));
    assert_ne!(base, key("light", 600).with_query(7, d(2026, 10, 29)));
    assert_ne!(
        base,
        key("dark", 600).with_query(8, d(2026, 10, 29)),
        "a new index version is a new result"
    );
    assert_ne!(
        base,
        key("dark", 600).with_query(7, d(2026, 10, 30)),
        "a new day is a new result"
    );
    assert_ne!(
        base,
        BlockKey::new("rg-query", "from: tasks", "dark", 600).with_query(7, d(2026, 10, 29))
    );
    assert_eq!(width_bucket(600), width_bucket(601));
    assert_eq!(DEFAULT_BLOCK_TIMEOUT, Duration::from_secs(2));

    // A stale result stays visible until the new one arrives; a result is never recomputed for the same key.
    let mut cache = BlockCache::new(8);
    let out = with_ctx(None, |c| {
        render_block("rg-chart", starter("rg-chart").expect("starter"), c)
    });
    let k1 = BlockKey::new(
        "rg-chart",
        starter("rg-chart").expect("starter"),
        "dark",
        600,
    );
    assert_eq!(cache.lookup(&k1), Lookup::Miss);
    cache.insert(k1.clone(), out.clone());
    assert_eq!(cache.lookup(&k1), Lookup::Fresh(&out));
    let k2 = BlockKey::new(
        "rg-chart",
        starter("rg-chart").expect("starter"),
        "light",
        600,
    );
    assert_eq!(
        cache.lookup(&k2),
        Lookup::Stale(&out),
        "shown with a refreshing mark"
    );
}

#[test]
fn req_blk_4_every_output_is_svg_text_or_typed_rows_and_the_cache_holds_nothing_else() {
    let data = sample();
    for (kind, text) in STARTERS {
        let out = with_ctx(Some(&data), |c| render_block(kind, text, c));
        match &out {
            BlockOutput::Chart(c) => {
                assert!(c.svg.starts_with("<svg "));
                let r = regolith_markdown_blocks::as_rendered(c);
                assert!(
                    r.svg.starts_with("<svg "),
                    "the same kind of rendering as a diagram (SVG text)"
                );
                for tag in ["<image", "<foreignObject", "<script", "data:image"] {
                    assert!(!c.svg.contains(tag), "{tag}");
                }
            }
            BlockOutput::Svg { svg, .. } => assert!(svg.starts_with("<svg ")),
            BlockOutput::Html(h) => assert!(!h.html.contains("data:image/png")),
            BlockOutput::Query(_) => {}
            BlockOutput::Error(e) => panic!("{kind}: {e:?}"),
        }
    }
    // A bitmap named by a block is only a reference the interface decodes while it is on screen.
    let html = sanitize_html("<img src=\"pics/a.png\" alt=\"A\">").expect("html");
    assert_eq!(html.html, "<img src=\"pics/a.png\" alt=\"A\"/>");
}

#[test]
fn req_blk_5_the_registry_is_closed_and_a_block_has_no_includes_imports_or_templating() {
    for kind in [
        "rg-custom",
        "rg-include",
        "rg-js",
        "script",
        "python",
        "RG-",
        "rg",
    ] {
        assert_eq!(block_kind(kind), None, "{kind}");
    }
    assert_eq!(BLOCK_KINDS.len(), 6);
    assert!(BLOCK_KINDS.contains(&"base"));
    for src in [
        "include: other.md\n",
        "!include other.md\n",
        "import: x\n",
        "$ref: x\n",
        "<<: *x\n",
        "type: bar\n{{ 1 + 1 }}: x\n",
    ] {
        assert!(parse_chart(src).is_err(), "{src:?}");
        assert!(parse_query(src).is_err(), "{src:?}");
    }
    // Template syntax in a value is plain text, never evaluated.
    let spec =
        parse_chart("type: bar\ntitle: '{{ 1 + 1 }} ${x} <%= y %>'\nseries:\n  - values: [1]\n")
            .expect("chart");
    assert_eq!(spec.title.as_deref(), Some("{{ 1 + 1 }} ${x} <%= y %>"));
    let html = sanitize_html("<p>{{ 1 + 1 }} ${x}</p>").expect("html");
    assert_eq!(html.html, "<p>{{ 1 + 1 }} ${x}</p>");
}

#[test]
fn req_blk_6_a_block_over_its_limits_shows_an_error_and_draws_nothing() {
    let data = sample();
    let big = |n: usize| "x".repeat(n);
    let cases: Vec<(&str, String)> = vec![
        (
            "rg-chart",
            format!(
                "type: bar\ntitle: {}\nseries:\n  - values: [1]\n",
                big(16 * 1024)
            ),
        ),
        (
            "rg-query",
            format!("from: notes\ntitle: {}\n", big(16 * 1024)),
        ),
        (
            "rg-svg",
            format!("<svg><text>{}</text></svg>", big(16 * 1024)),
        ),
        ("rg-html", format!("<p>{}</p>", big(64 * 1024))),
        ("rg-html", "<div>".repeat(33)),
        ("rg-html", "<b></b>".repeat(2001)),
        (
            "rg-svg",
            format!("<svg>{}{}</svg>", "<g>".repeat(32), "</g>".repeat(32)),
        ),
        (
            "rg-chart",
            format!(
                "type: line\nseries:\n  - values: [{}]\n",
                vec!["1"; 5001].join(",")
            ),
        ),
    ];
    for (kind, src) in cases {
        let out = with_ctx(Some(&data), |c| render_block(kind, &src, c));
        match out {
            BlockOutput::Error(f) => assert!(!f.error.message.is_empty(), "{kind}"),
            other => panic!("{kind} over its limit must be an error, got {other:?}"),
        }
    }
    // Exactly at the limits is fine.
    let ok_html = format!("<p>{}</p>", big(64 * 1024 - 7));
    assert!(!is_error(&with_ctx(None, |c| render_block(
        "rg-html", &ok_html, c
    ))));
    assert!(!is_error(&with_ctx(None, |c| render_block(
        "rg-html",
        &"<div>".repeat(32),
        c
    ))));
    assert!(!is_error(&with_ctx(None, |c| render_block(
        "rg-html",
        &"<b></b>".repeat(2000),
        c
    ))));
    let ok_chart = format!(
        "type: line\nseries:\n  - values: [{}]\n",
        vec!["1"; 5000].join(",")
    );
    assert!(!is_error(&with_ctx(None, |c| render_block(
        "rg-chart", &ok_chart, c
    ))));
}

#[test]
fn req_blk_7_a_block_reaches_no_network_and_no_file_but_the_images_it_names() {
    // The sanitizers remove every way to fetch something.
    let html = sanitize_html(
        "<img src=\"http://x.example/a.png\"><img src=\"//x.example/a.png\"><img src=\"file:///etc/passwd\"><link rel=stylesheet href=\"http://x\">\
         <style>@import url(http://x)</style><p style=\"background: url(http://x/y.png)\">t</p><iframe src=\"http://x\"></iframe>\
         <a href=\"https://example.com/\">go</a><a href=\"mailto:a@b.co\">mail</a><img src=\"pics/ok.png\">",
    )
    .expect("html");
    assert_eq!(
        html.html,
        "<img/><img/><img/><p>t</p><a href=\"https://example.com/\">go</a><a href=\"mailto:a@b.co\">mail</a><img src=\"pics/ok.png\"/>"
    );
    assert_eq!(html.report.urls, 3);
    let svg = sanitize_svg("<svg><image href=\"http://x/a.png\"/><image href=\"pics/a.png\"/><use href=\"http://x/s.svg#a\"/></svg>").expect("svg");
    assert!(
        !svg.svg
            .replace("http://www.w3.org/2000/svg", "")
            .contains("http"),
        "{}",
        svg.svg
    );
    assert!(svg.svg.contains("pics/a.png"));
    // `data:` images only within the limits.
    let png = "iVBORw0KGgoBAgM=";
    assert!(
        sanitize_html(&format!("<img src=\"data:image/png;base64,{png}\">"))
            .expect("html")
            .html
            .contains("data:image/png;base64")
    );
    assert_eq!(
        sanitize_html("<img src=\"data:text/html;base64,PHA+\">")
            .expect("html")
            .report
            .urls,
        1
    );
    // The crate itself has no way to reach a file, a process, or the network.
    let src_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let forbidden = [
        "std::fs",
        "std::net",
        "std::process",
        "std::env",
        "TcpStream",
        "UdpSocket",
        "Command::new",
        "File::open",
        "File::create",
        "reqwest",
        "ureq",
        "hyper",
        "tokio",
    ];
    let mut stack = vec![src_dir];
    let mut scanned = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                scanned += 1;
                let text = std::fs::read_to_string(&path).expect("read");
                for (n, line) in text.lines().enumerate() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    for f in forbidden {
                        assert!(!line.contains(f), "{}:{} uses {f}", path.display(), n + 1);
                    }
                }
            }
        }
    }
    assert!(scanned >= 10, "the scan found the sources");
}

const XSS_HTML: &[&str] = &[
    "<script>alert(1)</script>",
    "<img src=x onerror=alert(1)>",
    "<svg onload=alert(1)>",
    "<a href=\"javascript:alert(1)\">x</a>",
    "<a href=\"JaVaScRiPt:alert(1)\">x</a>",
    "<a href=\"&#106;avascript:alert(1)\">x</a>",
    "<a href=\"java&Tab;script:alert(1)\">x</a>",
    "<iframe src=\"javascript:alert(1)\"></iframe>",
    "<p style=\"background:url(javascript:alert(1))\">x</p>",
    "<p style=\"width: expression(alert(1))\">x</p>",
    "<style>@import 'http://evil.example/x.css'</style>",
    "<form action=\"http://evil.example\"><input name=x><button>go</button></form>",
    "<object data=\"data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==\"></object>",
    "<math><mi xlink:href=\"javascript:alert(1)\">x</mi></math>",
    "<details open ontoggle=alert(1)>x</details>",
    "<p onmouseover=\"alert(1)\">x</p>",
    "<a href=\"data:text/html,<script>alert(1)</script>\">x</a>",
    "<img src=\"data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+\">",
    "<!--<script>alert(1)</script>-->",
    "<scr<script>ipt>alert(1)</scr</script>ipt>",
    "<base href=\"http://evil.example/\">",
    "<meta http-equiv=\"refresh\" content=\"0;url=http://evil.example\">",
];

#[test]
fn req_blk_8_html_is_sanitized_against_the_allowlist_and_what_was_removed_is_counted() {
    for src in XSS_HTML {
        let r = sanitize_html(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(verify_html_output(&r.html), Ok(()), "{src} gave {}", r.html);
        let lower = r.html.to_lowercase();
        for bad in [
            "<script",
            "onerror",
            "onload",
            "onmouseover",
            "ontoggle",
            "javascript:",
            "<iframe",
            "<style",
            "<object",
            "<form",
            "<input",
            "<meta",
            "<base",
            "expression(",
            "@import",
        ] {
            assert!(!lower.contains(bad), "{src} left {bad} in {}", r.html);
        }
        assert!(
            r.report.total() >= 1
                || r.html.is_empty()
                || !src.contains('<')
                || src.starts_with("<!--"),
            "{src} must count what it removed"
        );
    }
    let r = sanitize_html(
        "<p onclick=\"x\" style=\"position:fixed;color:red\">a<script>b</script></p>",
    )
    .expect("html");
    assert_eq!(r.html, "<p style=\"color:red\">a</p>");
    assert_eq!(
        (
            r.report.elements,
            r.report.attributes,
            r.report.properties,
            r.report.urls
        ),
        (1, 1, 1, 0)
    );
    assert_eq!(
        r.report.summary(),
        "Removed 3 items: 1 element, 1 attribute, 1 style property"
    );
    for t in HTML_ELEMENTS {
        let r = sanitize_html(&format!("<{t}>x</{t}>")).expect("html");
        assert!(r.html.contains(&format!("<{t}")), "{t} is allowed");
    }
}

const XSS_SVG: &[&str] = &[
    "<svg onload=\"alert(1)\"/>",
    "<svg><script>alert(1)</script></svg>",
    "<svg><foreignObject><body onload=alert(1)></body></foreignObject></svg>",
    "<svg><a href=\"javascript:alert(1)\"><text>x</text></a></svg>",
    "<svg><animate attributeName=\"href\" values=\"javascript:alert(1)\"/></svg>",
    "<svg><set attributeName=\"onmouseover\" to=\"alert(1)\"/></svg>",
    "<svg><use href=\"http://evil.example/x.svg#a\"/></svg>",
    "<svg><use xlink:href=\"data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=\"/></svg>",
    "<svg><image href=\"http://evil.example/x.png\"/></svg>",
    "<svg><style>@import url(http://evil.example)</style></svg>",
    "<svg><rect style=\"fill:url(http://evil.example/x)\"/></svg>",
    "<svg><rect fill=\"url(http://evil.example/x#a)\"/></svg>",
    "<svg><rect filter=\"url(#f)\"/><filter id=\"f\"><feImage href=\"http://evil.example\"/></filter></svg>",
    "<!DOCTYPE svg [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><svg><text>&x;</text></svg>",
    "<!DOCTYPE svg [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">]><svg><text>&b;</text></svg>",
    "<svg><text><![CDATA[<script>alert(1)</script>]]></text></svg>",
    "<svg><g onclick=\"alert(1)\" class=\"x\"><path d=\"M0 0 L5 5\" onmouseover=\"alert(1)\"/></g></svg>",
    "<svg><switch><foreignObject/><text>x</text></switch></svg>",
];

#[test]
fn req_blk_9_svg_is_sanitized_with_no_scripts_animation_foreign_objects_or_external_references() {
    for src in XSS_SVG {
        let r = sanitize_svg(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(verify_svg_output(&r.svg), Ok(()), "{src} gave {}", r.svg);
        for bad in [
            "<script",
            "<foreignObject",
            "<animate",
            "<set",
            "onload=",
            "onclick=",
            "onmouseover=",
            "javascript:",
            "http://evil",
            "file:",
            "<style",
            "<filter",
            "ENTITY",
            "passwd",
        ] {
            assert!(!r.svg.contains(bad), "{src} left {bad} in {}", r.svg);
        }
    }
    for t in SVG_ELEMENTS {
        assert!(
            sanitize_svg(&format!("<svg><{t}/></svg>"))
                .expect("svg")
                .svg
                .contains(&format!("<{t}"))
                || t == "svg",
            "{t} is allowed"
        );
    }
}

#[test]
fn req_blk_10_a_chart_is_deterministic_and_takes_its_colors_from_the_theme() {
    let src = "type: bar\ntitle: Notes per month\nx: { label: Month }\ny: { label: Notes, min: 0 }\nlabels: [Jan, Feb, Mar]\nseries:\n  - name: 2026\n    values: [12, 18, 15]\n  - name: 2025\n    values: [9, 11, 14]\n";
    let spec = parse_chart(src).expect("chart");
    let a = render_chart(&spec, &theme(), 640);
    for _ in 0..5 {
        assert_eq!(
            render_chart(&spec, &theme(), 640).svg,
            a.svg,
            "the same bytes every time"
        );
    }
    assert_eq!(
        render_chart(&parse_chart(src).expect("chart"), &theme(), 640),
        a,
        "and from a fresh parse"
    );
    // Every color in the output is one of the theme's.
    let t = theme();
    let mut allowed: Vec<String> = t.series.clone();
    allowed.extend([t.foreground.clone(), t.muted.clone(), t.grid.clone()]);
    for attr in ["fill=\"", "stroke=\""] {
        for piece in a.svg.split(attr).skip(1) {
            let value = &piece[..piece.find('"').expect("closing quote")];
            assert!(
                value == "none" || allowed.iter().any(|c| c == value),
                "{attr}{value}\" is not a theme color"
            );
        }
    }
    // Another theme gives other colors and the same structure.
    let dark = ChartTheme {
        id: "other".into(),
        series: vec!["#111111".into(), "#222222".into()],
        ..t.clone()
    };
    let b = render_chart(&spec, &dark, 640);
    assert_ne!(a.svg, b.svg);
    assert!(
        b.svg.contains("#111111") && b.svg.contains("#222222") && !b.svg.contains(&t.series[0])
    );
    // Golden files: always compared; written only with REGOLITH_UPDATE_GOLDEN=1. A missing
    // golden is a failure, never a silent pass (D358).
    let golden =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/chart_bar.svg");
    if std::env::var("REGOLITH_UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(golden.parent().expect("dir")).expect("mkdir");
        std::fs::write(&golden, &a.svg).expect("write golden");
    } else {
        let expected = std::fs::read_to_string(&golden).unwrap_or_else(|error| {
            panic!(
                "missing golden {} ({error}); run with REGOLITH_UPDATE_GOLDEN=1",
                golden.display()
            )
        });
        assert_eq!(
            a.svg, expected,
            "the chart changed; if it is meant to, rerun with REGOLITH_UPDATE_GOLDEN=1"
        );
    }
}

#[test]
fn req_blk_12_a_failing_block_shows_message_position_and_source_and_nothing_else_fails() {
    let data = sample();
    let cases: Vec<(&str, &str, u32, u32)> = vec![
        ("rg-chart", "type: donut\nseries:\n  - values: [1]\n", 1, 7),
        ("rg-chart", "type: bar\nseries:\n  - values: [1\n", 3, 13),
        ("rg-query", "from: notes\nwher:\n  name: a\n", 2, 1),
        ("rg-query", "from: tasks\nwhere:\n  due: soon\n", 3, 8),
        ("rg-query", "from: notes\nfrom: tasks\n", 2, 1),
    ];
    for (kind, src, line, col) in cases {
        match with_ctx(Some(&data), |c| render_block(kind, src, c)) {
            BlockOutput::Error(f) => {
                assert_eq!(
                    (f.error.line, f.error.col),
                    (line, col),
                    "{kind}: {}",
                    f.error
                );
                assert!(!f.error.message.is_empty());
                assert_eq!(f.source, src, "the source is shown so it can be fixed");
                assert!(
                    f.error
                        .to_string()
                        .contains(&format!("line {line}, column {col}"))
                );
            }
            other => panic!("{kind}: {other:?}"),
        }
    }
    // A whole-block error has no position and says so.
    match with_ctx(Some(&data), |c| render_block("rg-svg", "not an svg", c)) {
        BlockOutput::Error(f) => assert_eq!((f.error.line, f.error.col), (0, 0)),
        other => panic!("{other:?}"),
    }
    // A note with many failing blocks still renders every block, one by one, without a panic.
    let mut errors = 0;
    for src in XSS_HTML.iter().chain(XSS_SVG.iter()) {
        for kind in ["rg-html", "rg-svg", "rg-chart", "rg-query"] {
            if is_error(&with_ctx(Some(&data), |c| render_block(kind, src, c))) {
                errors += 1;
            }
        }
    }
    assert!(errors > 0);
}

#[test]
fn req_blk_13_every_block_has_a_text_alternative_and_query_results_are_rows_with_counts() {
    let data = sample();
    let chart = with_ctx(None, |c| {
        render_block(
            "rg-chart",
            "type: bar\nlabels: [a, b, c]\nseries:\n  - values: [1, 2, 3]\n  - values: [4, 5, 6]\n",
            c,
        )
    });
    assert_eq!(chart.alt(), "Chart: bar, 2 series, 6 points");
    let titled = with_ctx(None, |c| {
        render_block(
            "rg-chart",
            "type: bar\nalt: Notes per month\nseries:\n  - values: [1]\n",
            c,
        )
    });
    assert_eq!(titled.alt(), "Notes per month");
    let svg = with_ctx(None, |c| {
        render_block("rg-svg", "<svg><title>A red box</title><rect/></svg>", c)
    });
    assert_eq!(svg.alt(), "A red box");
    let svg2 = with_ctx(None, |c| {
        render_block("rg-svg", "<svg><rect/><circle/></svg>", c)
    });
    assert_eq!(svg2.alt(), "Drawing: SVG, 3 elements");
    assert!(
        !with_ctx(None, |c| render_block("rg-html", "<p>x</p>", c))
            .alt()
            .is_empty()
    );
    let q = with_ctx(Some(&data), |c| {
        render_block("rg-query", "from: notes\nview: table\nlimit: 3\n", c)
    });
    match &q {
        BlockOutput::Query(o) => {
            assert_eq!(o.result.announcement, "Table with 3 rows and 4 columns");
            assert!(
                o.result.row_count() == 3 && o.result.columns.len() == 4,
                "typed rows, not a picture"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(!q.alt().is_empty());
}

#[test]
fn req_blk_14_printing_keeps_a_block_whole_when_it_fits_and_scales_a_wide_one_and_charts_stay_vector()
 {
    let p = plan_print(1200.0, 300.0, 600.0, 800.0, 500.0);
    assert_eq!((p.scale, p.width, p.height), (0.5, 600.0, 150.0));
    assert!(!p.new_page);
    let p = plan_print(500.0, 300.0, 600.0, 800.0, 100.0);
    assert!(p.new_page, "not split across pages");
    let p = plan_print(500.0, 900.0, 600.0, 800.0, 100.0);
    assert!(
        !p.new_page,
        "taller than a page, so it cannot be kept whole"
    );
    // The same renderer at print width: still SVG text.
    let spec = parse_chart(starter("rg-chart").expect("starter")).expect("chart");
    let print = render_chart(&spec, &theme(), 1500);
    assert!(print.svg.starts_with("<svg ") && !print.svg.contains("<image"));
    assert_eq!(print.width, 1500);
}

#[test]
fn req_blk_15_parsers_and_sanitizers_never_panic_and_finish_in_bounded_time() {
    let started = Instant::now();
    let mut rng = Rng::new(DEFAULT_SEED);
    let pieces = [
        "<",
        ">",
        "</",
        "<svg>",
        "</svg>",
        "<p>",
        "</p>",
        "<a href=\"",
        "<img src=\"",
        "style=\"",
        "color:red;",
        "\"",
        "'",
        "=",
        "&",
        "&#x",
        ";",
        "<script>",
        "</script>",
        "<!--",
        "-->",
        "javascript:",
        "data:image/png;base64,",
        "type: bar",
        "series:",
        "  - values: [1, 2]",
        "labels: [a, b]",
        "from: notes",
        "where:",
        "  name: ",
        "{ contains: x }",
        "sort: [-name]",
        "group: modified:month",
        "limit: 5",
        "[",
        "]",
        "{",
        "}",
        ",",
        ":",
        "- ",
        "\n",
        " ",
        "\t",
        "é",
        "\u{0}",
        "--- ",
        "&a;",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE x [",
        "]>",
        "url(",
        ")",
        "#",
        "|",
        "!",
        "*",
    ];
    let data = sample();
    let cancel = AtomicBool::new(false);
    let theme = theme();
    for round in 0..4000 {
        let mut s = String::new();
        for _ in 0..rng.range_inclusive(1, 60) {
            s.push_str(rng.pick(&pieces));
        }
        let _ = regolith_markdown_syntax::parse_yaml(&s);
        let ctx = RenderContext {
            query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
            theme: &theme,
            width: 400,
            data: Some(&data),
            clock: clock(),
            budget: Budget::scan_only(1000),
            cancel: &cancel,
        };
        for kind in ["rg-chart", "rg-query", "rg-svg", "rg-html"] {
            let out = render_block(kind, &s, &ctx);
            // INV-BLK-2: whatever the sanitizers emit is inside the allowlist.
            match &out {
                BlockOutput::Html(h) => {
                    assert_eq!(verify_html_output(&h.html), Ok(()), "round {round}: {s:?}")
                }
                BlockOutput::Svg { svg, .. } => {
                    assert_eq!(verify_svg_output(svg), Ok(()), "round {round}: {s:?}")
                }
                BlockOutput::Chart(c) => assert!(!c.svg.contains("NaN"), "round {round}: {s:?}"),
                _ => {}
            }
        }
    }
    // Idempotence: sanitizing the output again changes nothing and removes nothing.
    for src in XSS_HTML {
        let once = sanitize_html(src).expect("html");
        let twice = sanitize_html(&once.html).expect("html");
        assert_eq!(once.html, twice.html);
        assert!(twice.report.is_clean());
    }
    for src in XSS_SVG {
        let once = sanitize_svg(src).expect("svg");
        let twice = sanitize_svg(&once.svg).expect("svg");
        assert_eq!(once.svg, twice.svg);
        assert!(twice.report.is_clean());
    }
    assert!(started.elapsed() < Duration::from_secs(60), "bounded time");
}

#[test]
fn req_blk_16_each_kind_has_a_valid_starter_for_the_slash_menu() {
    let data = sample();
    let kinds: Vec<&str> = STARTERS.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, vec!["rg-chart", "rg-query", "rg-svg", "rg-html"]);
    for (kind, text) in STARTERS {
        assert!(BLOCK_KINDS.contains(&kind));
        let out = with_ctx(Some(&data), |c| render_block(kind, text, c));
        assert!(!is_error(&out), "{kind}");
        assert!(
            out.removed().is_none(),
            "{kind}: a starter loses nothing to the sanitizer"
        );
        // Inserted between fences, the text is found again as a block of its kind.
        let note = format!(
            "# T\n\n{}\nafter\n",
            regolith_markdown_blocks::starter_block(kind).expect("starter")
        );
        let snap = tree(&note);
        let found = find_blocks(&note, snap.as_ref());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, kind);
        assert_eq!(
            block_source(&note, &found[0], line_start(&note, found[0].range.start)),
            text
        );
    }
}

// ---- REQ-QRY -----------------------------------------------------------------------------------

#[test]
fn req_qry_1_the_keys_are_fixed_an_unknown_key_names_the_closest_and_from_is_required() {
    let q = parse_query(
        "from: notes\nwhere:\n  name: x\nsort: [name]\ngroup: folder\nlimit: 5\ncolumns: [name]\nview: table\ntitle: T\nalt: A\nempty: E\n",
    );
    assert!(
        q.is_err(),
        "group with fields in a table is an error, but every key is known"
    );
    let ok = parse_query("from: notes\nwhere:\n  name: x\nsort: [name]\nlimit: 5\ncolumns: [name]\nview: table\ntitle: T\nalt: A\nempty: E\n").expect("all keys");
    assert_eq!(
        (
            ok.title.as_deref(),
            ok.alt.as_deref(),
            ok.empty.as_deref(),
            ok.limit
        ),
        (Some("T"), Some("A"), Some("E"), 5)
    );
    for (typo, want) in [
        ("frm", "from"),
        ("wher", "where"),
        ("srt", "sort"),
        ("grp", "group"),
        ("limt", "limit"),
        ("colums", "columns"),
        ("veiw", "view"),
        ("chrt", "chart"),
        ("titel", "title"),
        ("alts", "alt"),
        ("emtpy", "empty"),
    ] {
        let e = parse_query(&format!("from: notes\n{typo}: x\n")).expect_err(typo);
        assert!(
            e.message.contains(&format!("did you mean `{want}`")),
            "{typo}: {}",
            e.message
        );
        assert_eq!((e.line, e.col), (2, 1));
    }
    let e = parse_query("where:\n  name: x\n").expect_err("no from");
    assert!(e.message.contains("`from` is required"));
    assert!(
        parse_query("from: notes\nzzzzzz: 1\n")
            .expect_err("far")
            .message
            .contains("the keys are")
    );
}

#[test]
fn req_qry_2_sources_and_fields_are_checked_with_the_position_of_the_key_or_value() {
    for s in ["notes", "tasks", "links", "tags", "headings", "view:Today"] {
        parse_query(&format!("from: {s}\n")).unwrap_or_else(|e| panic!("{s}: {e}"));
    }
    let table: Vec<(&str, &str)> = vec![
        (
            "notes",
            "path name folder title ext modified size tags aliases links_out links_in orphan headings open_tasks unresolved_links words",
        ),
        (
            "tasks",
            "text status done open due start scheduled created done_date priority tags recurrence path name folder line heading",
        ),
        ("links", "source target resolved kind embed fragment broken"),
        ("tags", "tag count notes"),
        ("headings", "text level path"),
    ];
    for (source, fields) in table {
        for f in fields.split(' ') {
            // Every listed field is accepted for `exists`, whatever its type.
            parse_query(&format!(
                "from: {source}\nwhere:\n  {f}: {{ exists: true }}\n"
            ))
            .unwrap_or_else(|e| panic!("{source}.{f}: {e}"));
        }
    }
    let e = parse_query("from: notes\nwhere:\n  due: today\n").expect_err("field");
    assert_eq!((e.line, e.col), (3, 3));
    assert!(e.message.contains("notes has no field `due`"));
    let e = parse_query("from: notes\nwhere:\n  size: big\n").expect_err("type");
    assert_eq!((e.line, e.col), (3, 9));
    let e = parse_query("from: tasks\nwhere:\n  due: { before: whenever }\n").expect_err("date");
    assert_eq!(e.line, 3);
    let e = parse_query("from: tasks\nsort: [-prio]\n").expect_err("sort");
    assert!(e.message.contains("did you mean `priority`"));
    assert!(parse_query("from: notes\nwhere:\n  orphan: { contains: x }\n").is_err());
}

#[test]
fn req_qry_3_operators_combinators_and_text_folding() {
    let data = sample();
    let q = |w: &str| ids(&run(&format!("from: notes\nwhere:\n{w}\n"), &data));
    assert_eq!(
        q("  name: Alpha"),
        vec!["Projects/Alpha.md"],
        "a bare value is `is`"
    );
    assert_eq!(
        q("  name: { is: alpha }"),
        vec!["Projects/Alpha.md"],
        "case folded"
    );
    assert_eq!(
        q("  name: \"Cafe\\u0301\""),
        vec!["Café.md"],
        "normalization folded: a decomposed é finds a precomposed one"
    );
    assert_eq!(q("  name: { not: alpha }").len(), 5);
    assert_eq!(
        q("  name: { in: [alpha, beta, nothing] }"),
        vec!["Projects/Alpha.md", "Projects/Beta.md"]
    );
    assert_eq!(
        q("  name: { not_in: [alpha, beta, zed, inbox, café] }"),
        vec!["Daily/2026-10-29.md"]
    );
    assert_eq!(q("  name: { contains: lph }"), vec!["Projects/Alpha.md"]);
    assert_eq!(q("  name: { starts_with: in }"), vec!["Inbox.md"]);
    assert_eq!(q("  name: { ends_with: ed }"), vec!["Zed.md"]);
    assert_eq!(
        q("  name: { matches: '^[AB].*a$' }"),
        vec!["Projects/Alpha.md", "Projects/Beta.md"],
        "matches uses the pattern as written"
    );
    assert_eq!(
        q("  name: { matches: '(?i)^[ab].*a$' }"),
        vec!["Projects/Alpha.md", "Projects/Beta.md"]
    );
    assert_eq!(q("  size: { lt: 120 }"), vec!["Inbox.md"]);
    assert_eq!(
        q("  size: { lte: 120 }"),
        vec!["Daily/2026-10-29.md", "Inbox.md"]
    );
    assert_eq!(q("  size: { gt: 3000 }"), vec!["Zed.md"]);
    assert_eq!(
        q("  size: { gte: 3000 }"),
        vec!["Projects/Alpha.md", "Zed.md"]
    );
    assert_eq!(
        q("  size: { between: [120, 2000] }"),
        vec!["Café.md", "Daily/2026-10-29.md", "Projects/Beta.md"],
        "inclusive"
    );
    assert_eq!(q("  props.rating: { exists: true }"), vec!["Zed.md"]);
    assert_eq!(
        q("  props.status: { empty: true }").len(),
        5,
        "a missing property is empty"
    );
    assert_eq!(q("  props.rating: { gte: 3 }"), vec!["Zed.md"]);
    assert_eq!(q("  props.status: draft"), vec!["Zed.md"]);
    // Lists: membership, with a nested tag counting under its parent.
    assert_eq!(
        q("  tags: work"),
        vec!["Inbox.md", "Projects/Alpha.md", "Projects/Beta.md"]
    );
    assert_eq!(
        q("  tags: { contains: work/alpha }"),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        q("  tags: [home, daily]"),
        vec!["Daily/2026-10-29.md", "Zed.md"]
    );
    assert_eq!(
        q("  tags: { not: work }"),
        vec!["Café.md", "Daily/2026-10-29.md", "Zed.md"]
    );
    assert_eq!(q("  tags: { empty: true }"), vec!["Café.md"]);
    // Combinators.
    assert_eq!(
        q("  and:\n    - tags: work\n    - size: { gt: 1000 }"),
        vec!["Projects/Alpha.md"]
    );
    assert_eq!(
        q("  or:\n    - name: zed\n    - orphan: true"),
        vec!["Café.md", "Inbox.md", "Zed.md"]
    );
    assert_eq!(
        q("  not:\n    or:\n      - tags: work\n      - orphan: true").len(),
        2,
        "not over or"
    );
    assert_eq!(
        q("  orphan: true\n  size: { lt: 1000 }"),
        vec!["Inbox.md"],
        "keys of one mapping are all required"
    );
}

#[test]
fn req_qry_4_dates_resolve_once_in_the_local_zone_with_the_locale_week_start() {
    let data = sample();
    let t = |w: &str| ids(&run(&format!("from: tasks\nwhere:\n  {w}\n"), &data));
    assert_eq!(t("due: 2026-10-30"), vec!["Projects/Alpha.md:4"]);
    assert_eq!(t("due: tomorrow"), vec!["Projects/Alpha.md:4"]);
    assert_eq!(t("due: { before: today }"), vec!["Zed.md:3"]);
    assert_eq!(t("due: { before: yesterday }"), vec!["Zed.md:3"]);
    assert_eq!(
        t("due: { after: today+1d }"),
        vec!["Projects/Beta.md:2", "Inbox.md:1"]
    );
    assert_eq!(
        t("due: { between: [start_of_month, end_of_month] }"),
        vec!["Projects/Alpha.md:4", "Inbox.md:1", "Zed.md:3"]
    );
    assert_eq!(
        t("due: { between: [today-9d, today+1d] }"),
        vec!["Projects/Alpha.md:4", "Zed.md:3"]
    );
    assert_eq!(
        t("due: { lte: end_of_week }"),
        vec!["Projects/Alpha.md:4", "Inbox.md:1", "Zed.md:3"],
        "the week ends on Sunday 2026-11-01, so the 31st is in it"
    );
    assert_eq!(t("due: { gte: today+3w }"), vec!["Projects/Beta.md:2"]);
    assert_eq!(
        t("due: { gte: today+1m }"),
        Vec::<String>::new(),
        "one month ahead is 2026-11-29"
    );
    assert_eq!(
        t("due: { exists: false }"),
        vec!["Projects/Alpha.md:6", "Inbox.md:0"]
    );
    // Resolved once per evaluation: the same query on the next day gives the shifted answer.
    let tomorrow = Clock::from_unix(clock().now_secs + 86_400, 0, Weekday::Monday);
    assert_eq!(
        ids(&run("from: tasks\nwhere:\n  due: today\n", &data)),
        Vec::<String>::new()
    );
    assert_eq!(
        ids(&run_at(
            "from: tasks\nwhere:\n  due: today\n",
            &data,
            &tomorrow
        )),
        vec!["Projects/Alpha.md:4"]
    );
    // The local time zone decides the day: 23:30 UTC is already tomorrow at +02:00.
    let late = Clock::from_unix(
        days_from_date(d(2026, 10, 29)) * 86_400 + 23 * 3600 + 1800,
        2 * 3600,
        Weekday::Monday,
    );
    assert_eq!(late.today, d(2026, 10, 30));
    assert_eq!(
        ids(&run_at("from: tasks\nwhere:\n  due: today\n", &data, &late)),
        vec!["Projects/Alpha.md:4"]
    );
    // The week start of the locale.
    let weeks = |c: &Clock| -> Vec<String> {
        run_at("from: tasks\ngroup: due:week\nview: table\n", &data, c).groups[0]
            .rows
            .iter()
            .map(|r| match &r.cells[0] {
                Cell::Text(t) => t.clone(),
                o => format!("{o:?}"),
            })
            .collect()
    };
    assert_eq!(
        weeks(&clock()),
        vec![
            "Week of 2026-10-19",
            "Week of 2026-10-26",
            "Week of 2026-11-16",
            "(none)"
        ]
    );
    let sunday = Clock::from_unix(clock().now_secs, 0, Weekday::Sunday);
    assert_eq!(
        weeks(&sunday),
        vec![
            "Week of 2026-10-18",
            "Week of 2026-10-25",
            "Week of 2026-11-15",
            "(none)"
        ]
    );
    // Modified is a time: dates compare by the local day.
    let n = |w: &str| ids(&run(&format!("from: notes\nwhere:\n  {w}\n"), &data));
    assert_eq!(n("modified: today"), vec!["Daily/2026-10-29.md"]);
    assert_eq!(
        n("modified: { after: today-4d }"),
        vec!["Daily/2026-10-29.md", "Inbox.md", "Projects/Alpha.md"]
    );
    assert_eq!(n("modified: { before: today-100d }"), vec!["Café.md"]);
}

#[test]
fn req_qry_5_sort_is_stable_with_missing_values_last_group_buckets_and_five_aggregates() {
    let data = sample();
    let t = |extra: &str| ids(&run(&format!("from: tasks\n{extra}\n"), &data));
    let all_due_asc = vec![
        "Zed.md:3",
        "Projects/Alpha.md:4",
        "Inbox.md:1",
        "Projects/Beta.md:2",
        "Projects/Alpha.md:6",
        "Inbox.md:0",
    ];
    assert_eq!(t("sort: [due]"), all_due_asc);
    assert_eq!(t("sort: due"), all_due_asc);
    assert_eq!(
        t("sort: [-due]"),
        vec![
            "Projects/Beta.md:2",
            "Inbox.md:1",
            "Projects/Alpha.md:4",
            "Zed.md:3",
            "Projects/Alpha.md:6",
            "Inbox.md:0"
        ],
        "missing last in both directions, and equal keys keep their order"
    );
    assert_eq!(
        t("sort: [-priority, due]"),
        vec![
            "Projects/Alpha.md:4",
            "Zed.md:3",
            "Inbox.md:1",
            "Projects/Beta.md:2",
            "Projects/Alpha.md:6",
            "Inbox.md:0"
        ]
    );
    assert_eq!(t("sort: [-heading]").len(), 6);
    let n = |extra: &str| ids(&run(&format!("from: notes\n{extra}\n"), &data));
    assert_eq!(
        n("sort: [-size]"),
        vec![
            "Zed.md",
            "Projects/Alpha.md",
            "Café.md",
            "Projects/Beta.md",
            "Daily/2026-10-29.md",
            "Inbox.md"
        ]
    );
    assert_eq!(
        n("sort: [name]"),
        vec![
            "Daily/2026-10-29.md",
            "Projects/Alpha.md",
            "Projects/Beta.md",
            "Café.md",
            "Inbox.md",
            "Zed.md"
        ],
        "folded order of the names: 2026-10-29, alpha, beta, café, inbox, zed"
    );
    // Group by one field, with the aggregates and nothing else.
    let r = run(
        "from: notes\nview: table\ngroup: folder\ncolumns: [count, sum(size), min(size), max(size), avg(size)]\n",
        &data,
    );
    assert_eq!(
        r.columns,
        vec![
            "folder",
            "count",
            "sum(size)",
            "min(size)",
            "max(size)",
            "avg(size)"
        ]
    );
    let rows: Vec<Vec<Cell>> = r.groups[0].rows.iter().map(|x| x.cells.clone()).collect();
    assert_eq!(
        rows[0],
        vec![
            Cell::Text("(empty)".into()),
            Cell::Number(3.0),
            Cell::Number(11_080.0),
            Cell::Number(80.0),
            Cell::Number(9000.0),
            Cell::Number(11_080.0 / 3.0)
        ]
    );
    assert_eq!(
        rows[1],
        vec![
            Cell::Text("Daily".into()),
            Cell::Number(1.0),
            Cell::Number(120.0),
            Cell::Number(120.0),
            Cell::Number(120.0),
            Cell::Number(120.0)
        ]
    );
    assert_eq!(
        rows[2],
        vec![
            Cell::Text("Projects".into()),
            Cell::Number(2.0),
            Cell::Number(3500.0),
            Cell::Number(500.0),
            Cell::Number(3000.0),
            Cell::Number(1750.0)
        ]
    );
    assert!(
        parse_query("from: notes\nview: table\ngroup: folder\ncolumns: [median(size)]\n").is_err()
    );
    assert!(
        parse_query("from: notes\nview: table\ngroup: folder\ncolumns: [sum(name)]\n").is_err()
    );
    assert!(parse_query("from: notes\ngroup: tags\n").is_err());
    // Buckets.
    for (bucket, first) in [
        ("day", "2026-10-20"),
        ("week", "Week of 2026-10-19"),
        ("month", "2026-10"),
        ("year", "2026"),
    ] {
        let r = run(
            &format!("from: tasks\nview: table\ngroup: due:{bucket}\n"),
            &data,
        );
        assert_eq!(
            r.groups[0].rows[0].cells[0],
            Cell::Text(first.into()),
            "{bucket}"
        );
    }
}

#[test]
fn req_qry_6_views_truncation_notice_and_the_empty_text() {
    let data = sample();
    let r = run("from: notes\nsort: [name]\nlimit: 2\n", &data);
    assert_eq!((r.total, r.shown, r.truncated), (6, 2, true));
    assert_eq!(r.notice, "Showing 2 of 6");
    assert_eq!(r.announcement, "List of 2 items");
    let r = run("from: notes\n", &data);
    assert!(!r.truncated && r.notice.is_empty());
    let r = run("from: notes\nwhere:\n  name: nothing-like-this\n", &data);
    assert_eq!((r.row_count(), r.empty_text.as_str()), (0, "No results."));
    let r = run(
        "from: notes\nwhere:\n  name: nothing-like-this\nempty: Nothing yet\n",
        &data,
    );
    assert_eq!(r.empty_text, "Nothing yet");
    // count
    let r = run("from: notes\nview: count\nwhere:\n  orphan: true\n", &data);
    assert_eq!(r.count, Some(Cell::Number(2.0)));
    assert_eq!(r.announcement, "Count: 2");
    let r = run("from: notes\nview: count\ncolumns: [sum(size)]\n", &data);
    assert_eq!(r.count, Some(Cell::Number(14_700.0)));
    // table
    let r = run(
        "from: notes\nview: table\ncolumns: [name, { field: size, label: Bytes }]\nsort: [-size]\nlimit: 3\n",
        &data,
    );
    assert_eq!(r.columns, vec!["name", "Bytes"]);
    assert_eq!(
        r.groups[0].rows[0].cells,
        vec![
            Cell::Link {
                text: "Zed".into(),
                path: "Zed.md".into()
            },
            Cell::Number(9000.0)
        ]
    );
    assert_eq!(r.announcement, "Table with 3 rows and 2 columns");
    // grouped list keeps its rows and gives each group a title
    let r = run("from: tasks\ngroup: status\nsort: [due]\n", &data);
    let titles: Vec<Option<String>> = r.groups.iter().map(|g| g.title.clone()).collect();
    assert_eq!(
        titles,
        vec![
            Some("cancelled".into()),
            Some("done".into()),
            Some("open".into())
        ]
    );
    // tasks view
    let r = run("from: tasks\nview: tasks\nwhere:\n  open: true\n", &data);
    assert_eq!(r.row_count(), 4);
    assert!(matches!(
        r.groups[0].rows[0].target,
        Some(RowTarget::Task(_))
    ));
    // chart
    let r = run(
        "from: tasks\nview: chart\ngroup: due:week\nchart: { type: bar, x: { label: Week }, y: { label: Tasks } }\n",
        &data,
    );
    let spec = r.chart.expect("a chart spec");
    assert_eq!(
        spec.labels,
        vec![
            "Week of 2026-10-19",
            "Week of 2026-10-26",
            "Week of 2026-11-16",
            "(none)"
        ]
    );
    assert_eq!(spec.series[0].values, vec![1.0, 2.0, 1.0, 2.0]);
    assert!(r.announcement.starts_with("Chart: bar, 1 series, 4 points"));
    let drawn = with_ctx(Some(&data), |c| {
        render_block(
            "rg-query",
            "from: tasks\nview: chart\ngroup: due:week\nchart: { type: pie }\n",
            c,
        )
    });
    match drawn {
        BlockOutput::Query(o) => assert!(o.chart.expect("drawn").svg.contains("<path")),
        other => panic!("{other:?}"),
    }
    // an empty chart has nothing to plot
    let r = run(
        "from: tasks\nview: chart\ngroup: due:week\nwhere:\n  name: none\nchart: { type: bar }\n",
        &data,
    );
    assert!(r.chart.is_none() && r.announcement == "Chart: no data");
}

#[test]
fn req_qry_7_limits_budgets_and_cancellation() {
    let mut data = MemoryData::default();
    for i in 0..300 {
        data.notes
            .push(note(&format!("n{i:04}.md"), i, &[], 0, false));
    }
    let r = run("from: notes\n", &data);
    assert_eq!(
        (r.total, r.shown, r.truncated),
        (300, 200, true),
        "the default limit is 200"
    );
    assert_eq!(r.notice, "Showing 200 of 300");
    assert!(parse_query("from: notes\nlimit: 5000\n").is_ok());
    assert!(parse_query("from: notes\nlimit: 5001\n").is_err());
    assert!(parse_query("from: notes\nlimit: 0\n").is_err());
    // A scan budget returns a partial result and says so.
    let q = parse_query("from: notes\nlimit: 5000\n").expect("query");
    let cancel = AtomicBool::new(false);
    let r = evaluate(&q, &data, &clock(), &Budget::scan_only(100), &cancel).expect("result");
    assert!(r.partial && !r.canceled);
    assert_eq!((r.scanned, r.total), (100, 100));
    assert!(r.notice.starts_with("Partial result"));
    // Cancelable.
    let cancel = AtomicBool::new(true);
    let r = evaluate(&q, &data, &clock(), &Budget::scan_only(MAX_SCAN), &cancel).expect("result");
    assert!(r.canceled && r.partial);
    assert_eq!(r.notice, "Canceled");
    assert_eq!(r.scanned, 0);
    // The time budget stops a long scan.
    let mut big = MemoryData::default();
    for i in 0..20_000 {
        big.notes
            .push(note(&format!("n{i:05}.md"), i, &[], 0, false));
    }
    let q = parse_query("from: notes\nwhere:\n  name: { matches: '(a|b)*c' }\n").expect("query");
    let started = Instant::now();
    let r = evaluate(
        &q,
        &big,
        &clock(),
        &Budget {
            max_scan: MAX_SCAN,
            max_time: Some(Duration::from_millis(1)),
        },
        &AtomicBool::new(false),
    )
    .expect("result");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(r.scanned <= 20_000);
    // The documented defaults.
    assert_eq!(MAX_SCAN, 200_000);
    assert_eq!(DEFAULT_TIME_BUDGET, Duration::from_millis(250));
    assert_eq!((DEFAULT_LIMIT, MAX_LIMIT), (200, 5000));
    // A pattern that would take exponential time stops at its step limit and cannot hang.
    let evil = "from: notes\nwhere:\n  name: { matches: '(a|aa)*b' }\n";
    let mut aaa = MemoryData::default();
    aaa.notes
        .push(note(&format!("{}.md", "a".repeat(400)), 1, &[], 0, false));
    let started = Instant::now();
    let r = run(evil, &aaa);
    assert_eq!(r.total, 0);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "bounded by the regex step limit"
    );
}

#[test]
fn req_qry_8_a_result_is_a_pure_function_of_the_query_the_data_and_the_clock() {
    let data = sample();
    let src =
        "from: tasks\nwhere:\n  due: { before: today+1d }\nsort: [-priority, due]\ngroup: status\n";
    let a = run(src, &data);
    for _ in 0..5 {
        assert_eq!(run(src, &data), a);
    }
    // Rebuilding the data from scratch gives the same rows in the same order.
    assert_eq!(run(src, &sample()), a);
    // The clock is the only other input: another day, another answer; the same day, the same.
    let later = Clock::from_unix(clock().now_secs + 10 * 86_400, 0, Weekday::Monday);
    assert_ne!(run_at(src, &data, &later), a);
    assert_eq!(run_at(src, &data, &clock()), a);
    // Same clock reading, other time of day: dates only depend on the day.
    let noon_plus = Clock::from_unix(clock().now_secs + 3600, 0, Weekday::Monday);
    assert_eq!(run_at(src, &data, &noon_plus), a);
}

#[test]
fn req_qry_9_results_refresh_250_ms_after_the_last_index_change_and_when_the_day_changes() {
    assert_eq!(QUERY_DEBOUNCE_MS, 250);
    let mut plan = RefreshPlan::new(d(2026, 10, 29));
    plan.index_changed(10_000);
    assert!(!plan.poll(10_249, d(2026, 10, 29)));
    assert!(plan.poll(10_250, d(2026, 10, 29)));
    assert!(plan.poll(10_300, d(2026, 10, 30)), "the date changed");
    // A new index version is a new cache key, so a refresh really recomputes.
    let k =
        |v: u64| BlockKey::new("rg-query", "from: notes", "t", 600).with_query(v, d(2026, 10, 29));
    assert_ne!(k(1), k(2));
}

#[test]
fn req_qry_10_a_row_names_where_a_click_goes_and_a_task_toggle_is_the_verified_edit() {
    let data = sample();
    let r = run("from: notes\nlimit: 1\n", &data);
    assert_eq!(
        r.groups[0].rows[0].target,
        Some(RowTarget::Note {
            path: "Café.md".into()
        })
    );
    let r = run(
        "from: tasks\nview: tasks\nwhere:\n  text: { contains: report }\n",
        &data,
    );
    let Some(RowTarget::Task(t)) = r.groups[0].rows[0].target.clone() else {
        panic!("a task row names its task")
    };
    assert_eq!((t.path.as_str(), t.line), ("Projects/Alpha.md", 4));
    // The checkbox runs the verified edit of REQ-TASK-6 on the file as just read.
    let file = "# Plan\n\n- keep\n\n- [ ] write report \u{1F4C5} 2026-10-30 \u{23EB} #work\n";
    let line = 4;
    let text = file.lines().nth(line).expect("line");
    let edit = verified_toggle(
        file,
        line,
        line_hash(text),
        d(2026, 10, 29),
        &ToggleOptions::default(),
    )
    .expect("verified");
    let mut changed = file.to_string();
    changed.replace_range(edit.range.clone(), &edit.text);
    assert!(changed.contains("- [x] write report"), "{changed}");
    assert!(
        changed.starts_with("# Plan\n\n- keep\n\n"),
        "only that line changed"
    );
    // AC-QRY-4: exactly one line of the note changed.
    let (old_lines, new_lines): (Vec<&str>, Vec<&str>) =
        (file.lines().collect(), changed.lines().collect());
    assert_eq!(old_lines.len(), new_lines.len());
    assert_eq!(
        old_lines
            .iter()
            .zip(&new_lines)
            .filter(|(a, b)| a != b)
            .count(),
        1,
        "one line of one note"
    );
    // A file that changed since the index saw it is refused.
    assert_eq!(
        verified_toggle(
            file,
            line,
            line_hash("- [ ] something else"),
            d(2026, 10, 29),
            &ToggleOptions::default()
        ),
        Err(TaskError::Changed)
    );
    // A heading row names its note and its heading.
    let mut with_heading = MemoryData::default();
    with_heading.headings.push(HeadingItem {
        text: "Plan".into(),
        level: 2,
        path: "A.md".into(),
    });
    assert_eq!(
        ids(&run("from: headings\n", &with_heading)),
        vec!["A.md#Plan"]
    );
}

#[test]
fn req_qry_11_a_saved_view_is_the_filter_and_a_missing_view_lists_the_saved_ones() {
    let mut data = sample();
    data.views = vec![
        View {
            name: "Soon".into(),
            filters: vec![
                TaskFilter::Due(DueRange::NextDays(7)),
                TaskFilter::Status(StatusFilter::NotDone),
            ],
            ..Default::default()
        },
        View {
            name: "Done".into(),
            filters: vec![TaskFilter::Status(StatusFilter::Done)],
            ..Default::default()
        },
    ];
    assert_eq!(
        ids(&run("from: view:Soon\n", &data)),
        vec!["Projects/Alpha.md:4", "Inbox.md:1"]
    );
    assert_eq!(
        ids(&run("from: view:Done\n", &data)),
        vec!["Projects/Alpha.md:6"]
    );
    assert_eq!(
        ids(&run("from: view:Soon\nwhere:\n  status: open\n", &data)),
        vec!["Projects/Alpha.md:4"],
        "the block's own keys refine the view"
    );
    assert_eq!(
        ids(&run("from: view:Soon\nsort: [-due]\nlimit: 1\n", &data)),
        vec!["Inbox.md:1"]
    );
    let q = parse_query("from: view:Nope\n").expect("parses; the view is checked when it runs");
    let e = evaluate(
        &q,
        &data,
        &clock(),
        &Budget::scan_only(1000),
        &AtomicBool::new(false),
    )
    .expect_err("missing view");
    assert!(
        e.message.contains("`Nope`") && e.message.contains("Soon") && e.message.contains("Done"),
        "{e}"
    );
    let none = evaluate(
        &q,
        &MemoryData::default(),
        &clock(),
        &Budget::scan_only(1000),
        &AtomicBool::new(false),
    )
    .expect_err("no views");
    assert!(none.message.contains("no saved views"), "{none}");
    // The same view gives the same tasks as the panel's engine.
    let indexed: Vec<IndexedTask> = data.tasks.iter().map(|t| t.indexed.clone()).collect();
    let panel = regolith_markdown_tasks::apply_view(&data.views[0], &indexed, clock().today);
    let panel_ids: Vec<String> = panel
        .iter()
        .flat_map(|g| g.tasks.iter())
        .map(|t| format!("{}:{}", t.path, t.line))
        .collect();
    assert_eq!(ids(&run("from: view:Soon\n", &data)), panel_ids);
}

// A vault in memory that counts every file read, to show that queries read none.
/// Path to (bytes, modified time in ms).
type MemFiles = BTreeMap<String, (Vec<u8>, i128)>;

#[derive(Clone, Default)]
struct MemorySource {
    files: Arc<Mutex<MemFiles>>,
    reads: Arc<AtomicUsize>,
}

impl MemorySource {
    fn put(&self, path: &str, text: &str) {
        let mut f = self.files.lock().expect("lock");
        let at = 1_000_000_000 * (f.len() as i128 + 1);
        f.insert(path.to_string(), (text.as_bytes().to_vec(), at));
    }
}

impl IndexSource for MemorySource {
    fn files(&self) -> Result<Vec<SourceFile>, IndexError> {
        let f = self.files.lock().expect("lock");
        Ok(f.iter()
            .map(|(p, (b, m))| SourceFile {
                path: p.clone(),
                size: b.len() as u64,
                mtime_ns: *m,
                created_ns: None,
            })
            .collect())
    }
    fn read(&self, path: &str) -> Result<Vec<u8>, IndexError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.files
            .lock()
            .expect("lock")
            .get(path)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| IndexError::NotFound(path.to_string()))
    }
}

#[test]
fn req_qry_12_a_query_reads_only_the_index_never_a_note_body_or_a_file() {
    let source = MemorySource::default();
    source.put("Quantum.md", "---\ntags: [physics]\nstatus: open\nrating: 4\n---\n# Quantum\n\nSee [[Mechanics]] and [[Missing]]. #physics/quantum\n\n- [ ] read paper \u{1F4C5} 2026-10-30\n");
    source.put(
        "Notes/Mechanics.md",
        "# Mechanics\n\nBack to [[Quantum]].\n\n## Forces\n\n- [x] draw diagram\n",
    );
    source.put("Lonely.md", "# Lonely\n\nNo links here.\n");
    let reads = source.reads.clone();
    let mut index: Box<dyn Index> =
        open_index(Box::new(source.clone()), &IndexOptions::default()).expect("index");
    index.reconcile().expect("reconcile");
    let before = reads.load(Ordering::SeqCst);
    assert!(before >= 3, "indexing reads the notes");
    let version = index.version();
    assert!(version >= 1);
    let data = IndexData::new(index.as_ref(), Vec::new());
    let q = |s: &str| ids(&run(s, &data));
    assert_eq!(
        q("from: notes\nwhere:\n  props.status: open\n"),
        vec!["Quantum.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  props.rating: { gte: 3 }\n"),
        vec!["Quantum.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  orphan: true\n"),
        vec!["Lonely.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  unresolved_links: { gt: 0 }\n"),
        vec!["Quantum.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  tags: physics\n"),
        vec!["Quantum.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  name: mechanics\n"),
        vec!["Notes/Mechanics.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  folder: Notes\n"),
        vec!["Notes/Mechanics.md"]
    );
    assert_eq!(
        q("from: notes\nwhere:\n  links_in: { gte: 1 }\nsort: [name]\n"),
        vec!["Notes/Mechanics.md", "Quantum.md"]
    );
    assert_eq!(
        q("from: tasks\nwhere:\n  open: true\n"),
        vec!["Quantum.md:9"]
    );
    assert_eq!(
        q("from: tasks\nwhere:\n  done: true\n"),
        vec!["Notes/Mechanics.md:6"]
    );
    assert_eq!(
        q("from: tasks\nwhere:\n  heading: Forces\n"),
        vec!["Notes/Mechanics.md:6"]
    );
    assert_eq!(q("from: links\nwhere:\n  broken: true\n").len(), 1);
    assert_eq!(
        q("from: headings\nwhere:\n  level: 2\n"),
        vec!["Notes/Mechanics.md#Forces"]
    );
    assert_eq!(
        q("from: tags\nwhere:\n  tag: { starts_with: physics }\n"),
        vec!["physics", "physics/quantum"]
    );
    assert_eq!(
        reads.load(Ordering::SeqCst),
        before,
        "evaluating queries read no file"
    );
    // The index version moves when the content does.
    source.put("New.md", "# New\n");
    index.reconcile().expect("reconcile");
    assert!(index.version() > version);
    assert!(
        reads.load(Ordering::SeqCst) > before,
        "only the index update reads the new note"
    );
    // The fields of a source are all a query can reach: no other key is accepted anywhere.
    assert!(parse_query("from: notes\nwhere:\n  body: x\n").is_err());
    assert!(parse_query("from: notes\nwhere:\n  text: x\n").is_err());
    assert!(parse_query("from: notes\nwhere:\n  content: x\n").is_err());
}

#[test]
fn req_qry_14_results_are_exposed_as_a_list_or_a_table_with_row_and_column_counts() {
    let data = sample();
    let cases = [
        (
            "from: notes\nview: table\nlimit: 4\n",
            "Table with 4 rows and 4 columns",
        ),
        (
            "from: notes\nview: table\ncolumns: [name]\nlimit: 1\n",
            "Table with 1 row and 1 column",
        ),
        ("from: notes\nlimit: 6\n", "List of 6 items"),
        ("from: notes\nlimit: 1\n", "List of 1 item"),
        ("from: notes\nview: count\n", "Count: 6"),
        (
            "from: tasks\nview: table\ngroup: status\n",
            "Table with 3 rows and 2 columns",
        ),
    ];
    for (src, want) in cases {
        assert_eq!(run(src, &data).announcement, want, "{src}");
    }
    let r = run("from: notes\nview: table\ntitle: Recent\n", &data);
    assert_eq!(r.alt, "Recent. Table with 6 rows and 4 columns");
    let r = run("from: notes\nview: table\nalt: My notes\n", &data);
    assert_eq!(r.alt, "My notes");
}

// ---- the corpora and invariants of 6.18.11 ----------------------------------------------------------

fn corpus(dir: &str, ext: &str) -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/queries")
        .join(dir);
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap_or_else(|e| panic!("{}: {e}", root.display())) {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|e| e == ext) {
            out.push((
                path.file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned(),
                std::fs::read_to_string(&path).expect("read"),
            ));
        }
    }
    out.sort();
    out
}

#[test]
fn req_qry_13c_every_file_of_the_query_corpus_gives_its_expected_rows() {
    // AC-QRY-1: each file holds a vault name, the expected rows and a query.
    let files = corpus("", "query");
    assert!(files.len() >= 12);
    let data = sample();
    for (name, text) in files {
        let (head, query) = text
            .split_once("\n---\n")
            .unwrap_or_else(|| panic!("{name}: no ---"));
        let mut lines = head.lines();
        assert_eq!(lines.next(), Some("vault: sample"), "{name}");
        assert_eq!(lines.next(), Some("expect:"), "{name}");
        let want: Vec<&str> = lines.collect();
        let got = ids(&run(query, &data));
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_qry_2c_every_file_of_the_error_corpus_gives_one_stable_message_at_the_right_place() {
    // AC-QRY-3: every kind of mistake gives one message with the right line and column.
    let files = corpus("errors", "err");
    assert!(files.len() >= 13);
    for (name, text) in files {
        let (head, query) = text
            .split_once("\n---\n")
            .unwrap_or_else(|| panic!("{name}: no ---"));
        let want = head
            .strip_prefix("error: ")
            .unwrap_or_else(|| panic!("{name}: no error line"));
        let e = parse_query(query).expect_err(&name);
        let got = format!("{}:{}: {}", e.line, e.col, e.message);
        assert!(
            got.starts_with(want),
            "{name}: expected `{want}`, got `{got}`"
        );
    }
}

fn hash_tree(dir: &std::path::Path, into: &mut Vec<(String, u64)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("dir")
        .map(|e| e.expect("entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            hash_tree(&p, into);
        } else {
            into.push((
                p.display().to_string(),
                regolith_markdown_blocks::content_hash(&String::from_utf8_lossy(
                    &std::fs::read(&p).expect("read"),
                )),
            ));
        }
    }
}

#[test]
fn req_blk_7b_drawing_every_kind_leaves_the_vault_tree_and_the_note_byte_identical() {
    // INV-BLK-1 and AC-BLK-3: the tree is hashed before and after a session that draws every kind.
    let tmp = regolith_markdown_testkit::tempdir::TempDir::new("blocks-inv1").expect("tempdir");
    let note = format!(
        "# Note\n\n{}\n{}\n{}\n{}\n",
        starter_block_of("rg-chart"),
        starter_block_of("rg-query"),
        starter_block_of("rg-svg"),
        starter_block_of("rg-html")
    );
    std::fs::write(tmp.path().join("Note.md"), &note).expect("write");
    std::fs::create_dir_all(tmp.path().join("sub")).expect("mkdir");
    std::fs::write(tmp.path().join("sub/Other.md"), "# Other\n- [ ] task\n").expect("write");
    let (mut before, mut after) = (Vec::new(), Vec::new());
    hash_tree(tmp.path(), &mut before);
    let data = sample();
    let text = std::fs::read_to_string(tmp.path().join("Note.md")).expect("read");
    let snap = tree(&text);
    let found = find_blocks(&text, snap.as_ref());
    assert_eq!(found.len(), 4);
    for round in 0..3 {
        for b in &found {
            let src = block_source(&text, b, line_start(&text, b.range.start));
            let out = with_ctx(Some(&data), |c| render_block(b.kind, &src, c));
            assert!(!is_error(&out), "round {round}: {} {out:?}", b.kind);
        }
    }
    hash_tree(tmp.path(), &mut after);
    assert_eq!(before, after, "no file was written, removed or changed");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("Note.md")).expect("read"),
        note
    );
}

fn starter_block_of(kind: &str) -> String {
    regolith_markdown_blocks::starter_block(kind).expect("starter")
}

#[test]
fn req_blk_15b_the_hostile_corpus_is_drawn_without_a_panic_a_write_or_a_budget_overrun() {
    // AC-BLK-2: script tags, javascript: links, url() in CSS, data: bombs, deep nesting, YAML
    // anchors, huge numbers and invalid UTF-8.
    let data = sample();
    let mut corpus: Vec<String> = Vec::new();
    corpus.extend(XSS_HTML.iter().map(|s| s.to_string()));
    corpus.extend(XSS_SVG.iter().map(|s| s.to_string()));
    corpus.push(format!(
        "<img src=\"data:image/png;base64,{}\">",
        "A".repeat(60_000)
    ));
    corpus.push(format!(
        "<img src=\"data:image/svg+xml;base64,{}\">",
        "PHN2Zz48L3N2Zz4=".repeat(3000)
    ));
    corpus.push(format!(
        "<p style=\"background:url({})\">x</p>",
        "a".repeat(30_000)
    ));
    corpus.push("<div>".repeat(5000));
    corpus.push("<svg>".repeat(5000));
    corpus.push("[".repeat(20_000));
    corpus.push(format!("a: &a [{}]\nb: *a\n", "x".repeat(100)));
    corpus.push(
        "type: bar\nseries:\n  - values: [1e999, 99999999999999999999, -1e-999]\n".to_string(),
    );
    corpus.push(
        "from: notes\nwhere:\n  size: { gt: 1e999 }\nlimit: 99999999999999999999\n".to_string(),
    );
    corpus.push(format!(
        "from: notes\nwhere:\n  name: {{ in: [{}] }}\n",
        vec!["x"; 5000].join(",")
    ));
    let bytes: Vec<u8> = vec![
        0xff, 0xfe, b'<', b'p', b'>', 0xc3, 0x28, b'<', b'/', b'p', b'>', 0xed, 0xa0, 0x80,
    ];
    corpus.push(String::from_utf8_lossy(&bytes).into_owned());
    let started = Instant::now();
    for (i, src) in corpus.iter().enumerate() {
        for kind in ["rg-html", "rg-svg", "rg-chart", "rg-query"] {
            let out = with_ctx(Some(&data), |c| render_block(kind, src, c));
            match out {
                BlockOutput::Html(h) => assert_eq!(verify_html_output(&h.html), Ok(()), "{i}"),
                BlockOutput::Svg { svg, .. } => assert_eq!(verify_svg_output(&svg), Ok(()), "{i}"),
                _ => {}
            }
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "no budget overrun"
    );
}

#[test]
fn req_qry_9b_a_midnight_rollover_refreshes_a_today_query_with_a_fake_clock() {
    // AC-QRY-5.
    let data = sample();
    let q = parse_query("from: tasks\nwhere:\n  due: today\n").expect("query");
    let cancel = AtomicBool::new(false);
    let budget = Budget::scan_only(MAX_SCAN);
    let evening = Clock::from_unix(
        days_from_date(d(2026, 10, 29)) * 86_400 + 23 * 3600 + 59 * 60,
        0,
        Weekday::Monday,
    );
    let mut plan = RefreshPlan::new(evening.today);
    let before = evaluate(&q, &data, &evening, &budget, &cancel).expect("result");
    assert!(before.row_count() == 0, "nothing is due on the 29th");
    assert!(!plan.poll(1_000, evening.today), "no change, no refresh");
    let morning = Clock::from_unix(evening.now_secs + 2 * 60, 0, Weekday::Monday);
    assert_eq!(morning.today, d(2026, 10, 30));
    assert!(
        plan.poll(2_000, morning.today),
        "the date changed with the app open"
    );
    let after = evaluate(&q, &data, &morning, &budget, &cancel).expect("result");
    assert_eq!(
        ids(&after),
        vec!["Projects/Alpha.md:4"],
        "the today query now shows what is due on the 30th"
    );
    assert!(!plan.poll(3_000, morning.today), "once");
}

// ---- 6.18.12 WP 8, WP 10, WP 13 (written, not compiled; D54) -----------------------------------------------

fn svg_done() -> regolith_markdown_blocks::BlockOutput {
    regolith_markdown_blocks::BlockOutput::Svg {
        svg: "<svg/>".into(),
        report: Default::default(),
        alt: "x".into(),
    }
}

fn wait_for_output(renderer: &mut regolith_markdown_blocks::BlockRenderer) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if renderer.pump(std::time::Instant::now()) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    false
}

#[test]
fn req_blk_3b_a_drawing_runs_off_the_calling_thread_and_returns_at_once() {
    use regolith_markdown_blocks::{BlockKey, RenderService};
    let mut svc = RenderService::new(std::time::Duration::from_secs(30));
    let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
    let started = std::time::Instant::now();
    svc.submit(
        BlockKey::new("rg-svg", "a", "light", 400),
        "rg-svg",
        "a",
        move |_| {
            let _ = gate_rx.recv();
            svg_done()
        },
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "submit does not wait for the work"
    );
    assert!(
        svc.poll(std::time::Instant::now()).is_empty(),
        "nothing is ready while the work waits"
    );
    assert_eq!(svc.in_flight(), 1);
    gate_tx.send(()).expect("release");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut got = Vec::new();
    while got.is_empty() && std::time::Instant::now() < deadline {
        got = svc.poll(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(got.len(), 1);
    assert!(!got[0].timed_out);
    assert_eq!(svc.in_flight(), 0);
}

#[test]
fn req_blk_3c_a_slow_drawing_times_out_as_an_error_and_its_work_sees_the_cancel_flag() {
    use regolith_markdown_blocks::{BlockKey, BlockOutput, RenderService};
    let mut svc = RenderService::new(std::time::Duration::from_millis(50));
    let saw_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&saw_cancel);
    svc.submit(
        BlockKey::new("rg-chart", "slow", "light", 400),
        "rg-chart",
        "slow",
        move |cancel| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !cancel.load(std::sync::atomic::Ordering::SeqCst)
                && std::time::Instant::now() < until
            {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            seen.store(
                cancel.load(std::sync::atomic::Ordering::SeqCst),
                std::sync::atomic::Ordering::SeqCst,
            );
            svg_done()
        },
    );
    // Judged at a reading far later than the timeout, so the outcome does not depend on scheduling.
    let reports = svc.poll(std::time::Instant::now() + std::time::Duration::from_secs(60));
    assert_eq!(reports.len(), 1);
    assert!(reports[0].timed_out);
    match &reports[0].output {
        BlockOutput::Error(f) => {
            assert!(f.error.message.contains("50 ms"), "{}", f.error.message);
            assert_eq!(f.source, "slow");
        }
        other => panic!("{other:?}"),
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !saw_cancel.load(std::sync::atomic::Ordering::SeqCst)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        saw_cancel.load(std::sync::atomic::Ordering::SeqCst),
        "the work stopped on the flag"
    );
    assert_eq!(svc.in_flight(), 0);
}

#[test]
fn req_blk_3c_b_a_panic_inside_a_drawing_becomes_an_error_for_that_block_only() {
    use regolith_markdown_blocks::{BlockKey, BlockOutput, RenderService};
    let mut svc = RenderService::new(std::time::Duration::from_secs(30));
    svc.submit(
        BlockKey::new("rg-chart", "p", "light", 400),
        "rg-chart",
        "p",
        |_| panic!("boom"),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut got = Vec::new();
    while got.is_empty() && std::time::Instant::now() < deadline {
        got = svc.poll(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(got.len(), 1);
    match &got[0].output {
        BlockOutput::Error(f) => assert!(
            f.error.message.contains("drawing failed"),
            "{}",
            f.error.message
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn req_blk_3e_a_note_with_more_blocks_than_threads_draws_them_all() {
    // C9: the ninth block of a page was refused, and the refusal was kept as its drawing.
    use regolith_markdown_blocks::{BlockKey, BlockRenderer, Display, MAX_RENDER_THREADS};
    use std::time::{Duration, Instant};
    let mut renderer = BlockRenderer::new(Duration::from_secs(30), 64);
    let key = |i: usize| BlockKey::new("rg-svg", &format!("s{i}"), "light", 400);
    let blocks = MAX_RENDER_THREADS * 3;
    for i in 0..blocks {
        assert!(renderer.want(key(i), "rg-svg", &format!("s{i}"), |_| {
            std::thread::sleep(Duration::from_millis(5));
            svg_done()
        }));
        assert!(!renderer.want(key(i), "rg-svg", "twice", |_| svg_done()));
    }
    assert_eq!(renderer.in_flight(), blocks);
    let deadline = Instant::now() + Duration::from_secs(20);
    while renderer.in_flight() > 0 && Instant::now() < deadline {
        renderer.pump(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    for i in 0..blocks {
        assert_eq!(
            renderer.display(&key(i)),
            Display::Ready(&svg_done()),
            "{i}"
        );
    }
}

#[test]
fn req_blk_3d_renders_are_refused_past_the_thread_cap_and_orphans_hold_a_slot() {
    // Media 4 (owner decision): at most MAX_RENDER_THREADS threads run at once, orphans
    // included; past the cap a submit is refused with an error report and no thread starts.
    use regolith_markdown_blocks::{BlockKey, BlockOutput, MAX_RENDER_THREADS, RenderService};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !f() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        f()
    }

    // Fill the cap with drawings waiting for a release.
    let mut svc = RenderService::new(std::time::Duration::from_secs(30));
    let release = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicUsize::new(0));
    for i in 0..MAX_RENDER_THREADS {
        let rel = Arc::clone(&release);
        let st = Arc::clone(&started);
        let source = format!("s{i}");
        svc.submit(
            BlockKey::new("rg-svg", &source, "light", 400),
            "rg-svg",
            &source,
            move |_| {
                st.fetch_add(1, Ordering::SeqCst);
                while !rel.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                svg_done()
            },
        );
    }
    assert!(
        wait_until(|| started.load(Ordering::SeqCst) == MAX_RENDER_THREADS),
        "every capped drawing started its thread"
    );
    // The next submit is refused: its work never runs and poll reports the refusal at once.
    let refused_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&refused_calls);
    let refused_id = svc.submit(
        BlockKey::new("rg-svg", "overflow", "light", 400),
        "rg-svg",
        "overflow",
        move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            svg_done()
        },
    );
    let reports = svc.poll(std::time::Instant::now());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].id, refused_id);
    assert!(!reports[0].timed_out, "a refusal is not a timeout");
    match &reports[0].output {
        BlockOutput::Error(f) => {
            assert!(f.error.message.contains("refused"), "{}", f.error.message)
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        refused_calls.load(Ordering::SeqCst),
        0,
        "refused work never starts"
    );
    release.store(true, Ordering::SeqCst);
    assert!(wait_until(|| {
        svc.poll(std::time::Instant::now());
        svc.in_flight() == 0
    }));

    // Orphans hold their slots: jobs that time out keep counting until their threads finish.
    let mut svc = RenderService::new(std::time::Duration::from_millis(50));
    let release = Arc::new(AtomicBool::new(false));
    for i in 0..MAX_RENDER_THREADS {
        let rel = Arc::clone(&release);
        let source = format!("o{i}");
        svc.submit(
            BlockKey::new("rg-svg", &source, "light", 400),
            "rg-svg",
            &source,
            move |_| {
                while !rel.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                svg_done()
            },
        );
    }
    let reports = svc.poll(std::time::Instant::now() + std::time::Duration::from_secs(60));
    assert_eq!(reports.len(), MAX_RENDER_THREADS);
    assert!(
        reports.iter().all(|r| r.timed_out),
        "every capped job timed out"
    );
    let refused_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&refused_calls);
    svc.submit(
        BlockKey::new("rg-svg", "still-full", "light", 400),
        "rg-svg",
        "still-full",
        move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            svg_done()
        },
    );
    let reports = svc.poll(std::time::Instant::now());
    assert_eq!(
        reports.len(),
        1,
        "orphans still hold every slot, so this is refused"
    );
    assert_eq!(refused_calls.load(Ordering::SeqCst), 0);
    // Once the orphans finish and are collected, submissions are accepted again. Probe with a
    // fresh drawing until one is accepted and runs to its output: a refused probe reports the
    // refusal at once, and polling between probes collects the finished orphans.
    svc.set_timeout(std::time::Duration::from_secs(30));
    release.store(true, Ordering::SeqCst);
    let mut accepted = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !accepted && std::time::Instant::now() < deadline {
        let id = svc.submit(
            BlockKey::new("rg-svg", "again", "light", 400),
            "rg-svg",
            "again",
            |_| svg_done(),
        );
        loop {
            let reports = svc.poll(std::time::Instant::now());
            if let Some(report) = reports.iter().find(|r| r.id == id) {
                accepted = matches!(report.output, BlockOutput::Svg { .. });
                break;
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if !accepted {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert!(accepted, "a fresh drawing runs once the orphans finish");
}

#[test]
fn req_blk_3e_a_changed_block_keeps_the_old_drawing_marked_refreshing_until_the_new_one_arrives() {
    use regolith_markdown_blocks::{BlockKey, BlockRenderer, Display};
    let mut r = BlockRenderer::new(std::time::Duration::from_secs(30), 8);
    let src = "one";
    let k1 = BlockKey::new("rg-svg", src, "light", 400);
    assert!(
        matches!(r.display(&k1), Display::Placeholder),
        "nothing yet: a placeholder"
    );
    assert!(r.want(k1.clone(), "rg-svg", src, |_| svg_done()));
    assert!(
        !r.want(k1.clone(), "rg-svg", src, |_| svg_done()),
        "asked once while in flight"
    );
    assert!(wait_for_output(&mut r));
    assert!(matches!(r.display(&k1), Display::Ready(_)));
    let k2 = BlockKey::new("rg-svg", src, "dark", 400);
    assert!(
        matches!(r.display(&k2), Display::Refreshing(_)),
        "the old drawing stays, marked refreshing"
    );
    assert!(r.want(k2.clone(), "rg-svg", src, |_| svg_done()));
    assert!(wait_for_output(&mut r));
    assert!(
        matches!(r.display(&k2), Display::Ready(_)),
        "the new drawing replaces the mark"
    );
}

#[test]
fn req_blk_8b_the_removal_badge_counts_what_was_removed_and_is_absent_when_nothing_was() {
    use regolith_markdown_blocks::BlockOutput;
    use regolith_markdown_blocks::sanitize::sanitize_html;
    let out = BlockOutput::Html(
        sanitize_html("<p>ok</p><script>x()</script><span onclick=\"x\">b</span>")
            .expect("sanitize"),
    );
    let badge = out.badge().expect("something was removed");
    assert!(badge.starts_with("Removed "), "{badge}");
    let clean = BlockOutput::Html(sanitize_html("<p>ok</p>").expect("sanitize"));
    assert_eq!(clean.badge(), None);
}

#[test]
fn req_blk_8c_a_sanitized_block_is_laid_out_and_the_removed_parts_never_reach_the_layout() {
    use regolith_markdown_blocks::layout_html;
    use regolith_markdown_blocks::sanitize::sanitize_html;
    use regolith_markdown_render_diagrams::Theme;
    let theme = Theme {
        id: "light".into(),
        foreground: "#111111".into(),
        background: "#ffffff".into(),
    };
    let h = sanitize_html("<p>Hello <b>world</b></p><script>steal()</script>").expect("sanitize");
    let svg = layout_html(&h, 480.0, &theme).svg();
    assert!(svg.contains("Hello") && svg.contains("world"));
    assert!(
        !svg.contains("steal"),
        "script content never reaches the layout (INV-BLK-2)"
    );
    let again = layout_html(&h, 480.0, &theme).svg();
    assert_eq!(
        svg, again,
        "the same tree lays out the same way (REQ-BLK-10)"
    );
}

#[test]
fn req_blk_13c_each_kind_exposes_the_role_of_its_text_alternative() {
    use regolith_markdown_blocks::chart::ChartTheme;
    use regolith_markdown_blocks::query::{Budget, Clock, MemoryData};
    use regolith_markdown_blocks::{RenderContext, render_block, starter};
    use regolith_markdown_tasks::Weekday;
    let theme = ChartTheme::default();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let data = MemoryData::default();
    let ctx = RenderContext {
        query_limit_default: regolith_markdown_blocks::query::DEFAULT_LIMIT,
        theme: &theme,
        width: 600,
        data: Some(&data),
        clock: Clock::from_unix(1_790_000_000, 0, Weekday::Monday),
        budget: Budget::scan_only(10_000),
        cancel: &cancel,
    };
    assert_eq!(
        render_block("rg-chart", starter("rg-chart").expect("starter"), &ctx).role(),
        "img"
    );
    assert_eq!(
        render_block("rg-svg", starter("rg-svg").expect("starter"), &ctx).role(),
        "img"
    );
    assert_eq!(
        render_block("rg-html", starter("rg-html").expect("starter"), &ctx).role(),
        "document"
    );
    assert_eq!(
        render_block("rg-query", starter("rg-query").expect("starter"), &ctx).role(),
        "list",
        "a list result is a list, not a picture"
    );
    assert_eq!(
        render_block("rg-query", "from: notes\nview: count\n", &ctx).role(),
        "status"
    );
    assert_eq!(
        render_block("rg-query", "from: notes\nview: table\n", &ctx).role(),
        "table"
    );
    assert_eq!(
        render_block("rg-query", "from: notes\nwrong: 1\n", &ctx).role(),
        "alert"
    );
}

#[test]
fn req_blk_10b_golden_sanitized_svg_is_compared_when_present_and_is_idempotent() {
    use regolith_markdown_blocks::sanitize::{sanitize_svg, verify_svg_output};
    let src = "<svg viewBox=\"0 0 100 40\"><rect x=\"2\" y=\"2\" width=\"96\" height=\"36\" rx=\"6\" fill=\"none\" stroke=\"currentcolor\"/><text x=\"50\" y=\"25\" text-anchor=\"middle\" font-size=\"12\">Hello</text></svg>";
    let out = sanitize_svg(src).expect("sanitize");
    assert!(out.report.is_clean());
    assert!(
        verify_svg_output(&out.svg).is_ok(),
        "the output passes the independent verifier"
    );
    assert_eq!(
        sanitize_svg(&out.svg).expect("again").svg,
        out.svg,
        "sanitizing the output changes nothing"
    );
    let golden =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/sanitized_svg.svg");
    if std::env::var("REGOLITH_UPDATE_GOLDEN").is_ok() {
        std::fs::create_dir_all(golden.parent().expect("dir")).expect("mkdir");
        std::fs::write(&golden, &out.svg).expect("write golden");
    } else {
        let expected = std::fs::read_to_string(&golden).unwrap_or_else(|error| {
            panic!(
                "missing golden {} ({error}); run with REGOLITH_UPDATE_GOLDEN=1",
                golden.display()
            )
        });
        assert_eq!(
            out.svg, expected,
            "the sanitized SVG changed; if meant, rerun with REGOLITH_UPDATE_GOLDEN=1"
        );
    }
}

#[test]
fn req_blk_10c_golden_sanitized_html_tree_and_its_layout_are_compared_when_present() {
    use regolith_markdown_blocks::layout_html;
    use regolith_markdown_blocks::sanitize::sanitize_html;
    use regolith_markdown_render_diagrams::Theme;
    let theme = Theme {
        id: "light".into(),
        foreground: "#111111".into(),
        background: "#ffffff".into(),
    };
    let h = sanitize_html(
        "<h2>Status</h2><p>Open <strong>tasks</strong>:</p><ul><li>one</li><li>two</li></ul>",
    )
    .expect("sanitize");
    let tree = h.html.clone();
    let layout = layout_html(&h, 480.0, &theme).svg();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    for (name, text) in [("sanitized_html.html", tree), ("html_layout.svg", layout)] {
        let golden = dir.join(name);
        if std::env::var("REGOLITH_UPDATE_GOLDEN").is_ok() {
            std::fs::create_dir_all(&dir).expect("mkdir");
            std::fs::write(&golden, &text).expect("write golden");
        } else {
            let expected = std::fs::read_to_string(&golden).unwrap_or_else(|error| {
                panic!(
                    "missing golden {} ({error}); run with REGOLITH_UPDATE_GOLDEN=1",
                    golden.display()
                )
            });
            assert_eq!(
                text, expected,
                "{name} changed; if meant, rerun with REGOLITH_UPDATE_GOLDEN=1"
            );
        }
    }
}

#[test]
fn req_blk_15b_a_non_ascii_image_source_never_panics_and_is_dropped() {
    // A multi-byte character at the position the data-URI check used to slice at (byte 5) panicked.
    // A source that is neither a vault image path nor a permitted `data:` URI loses its `src`, and the
    // removal is counted (REQ-BLK-8: an attribute is removed, never repaired). The `img` element stays,
    // as it does for `http:` and `file:` sources in `req_blk_7_a_block_reaches_no_network_...`.
    for src in [
        "<img src=\"éééé\">",
        "<img src=\"dataé:x\">",
        "<img src=\"データ:x\">",
    ] {
        let r = sanitize_html(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert_eq!(verify_html_output(&r.html), Ok(()), "{src} gave {}", r.html);
        assert_eq!(
            r.html, "<img/>",
            "{src} kept a source that is not a safe image"
        );
        assert_eq!(
            r.report.urls, 1,
            "{src}: the removed source is counted: {:?}",
            r.report
        );
    }
    // A non-ASCII file name is a legal vault-relative path (6.18.4, `img[src]`): it is kept whole.
    let r = sanitize_html("<img src=\"ééé.png\">").expect("sanitize");
    assert_eq!(verify_html_output(&r.html), Ok(()), "{}", r.html);
    assert_eq!(r.html, "<img src=\"ééé.png\"/>");
    assert_eq!(r.report.urls, 0, "{:?}", r.report);
}

#[test]
fn req_blk_8b_an_svg_embedded_in_img_counts_what_its_nested_sanitizer_removed() {
    let r = sanitize_html("<img src=\"data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+\">")
        .expect("sanitize");
    assert!(!r.html.contains("onload"), "{}", r.html);
    assert!(
        r.report.total() >= 1,
        "the onload removed inside the image is counted: {:?}",
        r.report
    );
}

#[test]
fn req_blk_13b_a_title_or_alt_key_replaces_the_generated_summary() {
    // REQ-BLK-13: `alt` wins, then `title`, then the summary the chart generates from its data.
    let with_alt = with_ctx(None, |c| {
        render_block(
            "rg-chart",
            "type: bar\nalt: Monthly notes\ntitle: Ignored\nseries:\n  - values: [1]\n",
            c,
        )
    });
    assert_eq!(with_alt.alt(), "Monthly notes");
    let with_title = with_ctx(None, |c| {
        render_block(
            "rg-chart",
            "type: bar\ntitle: Notes per month\nseries:\n  - values: [1]\n",
            c,
        )
    });
    assert_eq!(
        with_title.alt(),
        "Notes per month",
        "a title is the text alternative when there is no alt"
    );
    let plain = with_ctx(None, |c| {
        render_block(
            "rg-chart",
            "type: bar\nlabels: [a, b]\nseries:\n  - values: [1, 2]\n",
            c,
        )
    });
    assert_eq!(plain.alt(), "Chart: bar, 1 series, 2 points");
}

// ---- REQ-QRY-7: the default row limit comes from the setting (0.2.37) ----------------------------------

#[test]
fn req_qry_7_the_default_limit_follows_the_setting_when_no_limit_is_given() {
    use regolith_markdown_blocks::query::parse_query_with_default;
    // No `limit` in the block: the setting's value is used.
    let q = parse_query_with_default("from: notes\n", 50).expect("the query parses");
    assert_eq!(q.limit, 50, "the setting's default is the row limit");
    // A `limit` in the block wins over the setting.
    let explicit =
        parse_query_with_default("from: notes\nlimit: 7\n", 50).expect("the query parses");
    assert_eq!(
        explicit.limit, 7,
        "an explicit limit is not changed by the default"
    );
    // The plain parser still uses the built-in default.
    let plain = regolith_markdown_blocks::query::parse_query("from: notes\n").expect("parses");
    assert_eq!(plain.limit, regolith_markdown_blocks::query::DEFAULT_LIMIT);
}

#[test]
fn req_qry_11_a_a_changed_saved_view_changes_the_version_of_the_index_copy() {
    // REQ-QRY-11: a query that names a saved view must not keep rows from before the view changed.
    let source = MemorySource::default();
    source.put("a.md", "# a\n");
    let mut index: Box<dyn Index> =
        open_index(Box::new(source.clone()), &IndexOptions::default()).expect("index");
    index.reconcile().expect("reconcile");
    let today = regolith_markdown_tasks::View {
        name: "today".to_string(),
        ..regolith_markdown_tasks::View::default()
    };
    let later = regolith_markdown_tasks::View {
        name: "today".to_string(),
        limit: Some(3),
        ..regolith_markdown_tasks::View::default()
    };
    let a = IndexData::new(index.as_ref(), vec![today.clone()]).version();
    let same = IndexData::new(index.as_ref(), vec![today.clone()]).version();
    let b = IndexData::new(index.as_ref(), vec![later]).version();
    let none = IndexData::new(index.as_ref(), Vec::new()).version();
    assert_eq!(a, same, "the same views give the same version");
    assert_ne!(a, b, "a changed view changes the version");
    assert_ne!(a, none, "no views is a different copy");
}
