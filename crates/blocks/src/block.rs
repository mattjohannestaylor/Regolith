//! Putting the pieces together for the editor (6.18.1 to 6.18.3): one call that turns the source
//! of a block into what the interface draws, the cache key of REQ-BLK-3 with the stale-result
//! rule, the print placement of REQ-BLK-14 and the starters of REQ-BLK-16.
//!
//! Nothing here runs code of the note, opens the network, reads a file or writes one (P12).
//! A block that fails becomes [`BlockOutput::Error`] with the message, the position and the
//! source (REQ-BLK-12); it never panics and never stops the note from opening.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use regolith_markdown_tasks::Date;

use crate::chart::{ChartSvg, ChartTheme, chart_from_yaml, parse_chart, render_chart, summary};
use crate::common::BlockError;
use crate::query::{
    Budget, Clock, QueryData, QueryResult, ViewKind, evaluate, parse_query_with_default,
};
use crate::sanitize::{SanitizeReport, SanitizedHtml, SvgNode, sanitize_html, sanitize_svg};

/// A slow block times out after this long unless the setting says otherwise (REQ-BLK-3).
pub const DEFAULT_BLOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// What a render needs besides the source.
pub struct RenderContext<'a> {
    /// Colors and font of charts; its `id` is part of the cache key.
    pub theme: &'a ChartTheme,
    /// Available width in pixels.
    pub width: u32,
    /// The rows queries read; `None` when no index is open.
    pub data: Option<&'a dyn QueryData>,
    /// The one clock reading of this render (REQ-QRY-4).
    pub clock: Clock,
    /// Budgets of query evaluation.
    pub budget: Budget,
    /// Set to cancel an evaluation.
    pub cancel: &'a AtomicBool,
    /// Rows a query block shows when it gives no `limit` (`blocks.query.limit_default`, REQ-QRY-7).
    pub query_limit_default: usize,
}

/// A query result with the chart it draws, if its view is a chart.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryOutput {
    /// Typed rows, for the interface to draw as a list or table with roles (REQ-QRY-14).
    pub result: QueryResult,
    /// The drawn chart of `view: chart`.
    pub chart: Option<ChartSvg>,
}

/// A failed block: shown where the block would be (REQ-BLK-12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockFailure {
    /// The kind that failed.
    pub kind: String,
    /// What is wrong and where.
    pub error: BlockError,
    /// The block's source, shown so the user can fix it.
    pub source: String,
}

/// What a block turns into.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockOutput {
    /// `rg-chart`: a deterministic SVG.
    Chart(ChartSvg),
    /// `rg-svg`: sanitized SVG with the count of what was removed.
    Svg {
        /// The canonical sanitized document.
        svg: String,
        /// What was removed.
        report: SanitizeReport,
        /// The text alternative (REQ-BLK-13).
        alt: String,
    },
    /// `rg-html`: the sanitized tree, ready for layout.
    Html(SanitizedHtml),
    /// `rg-query`: rows, groups and notices.
    Query(Box<QueryOutput>),
    /// A failure.
    Error(BlockFailure),
}

impl BlockOutput {
    /// The text alternative for assistive technology (REQ-BLK-13).
    pub fn alt(&self) -> String {
        match self {
            BlockOutput::Chart(c) => c.alt.clone(),
            BlockOutput::Svg { alt, .. } => alt.clone(),
            BlockOutput::Html(_) => "Formatted text block".to_string(),
            BlockOutput::Query(q) => q.result.alt.clone(),
            BlockOutput::Error(f) => format!("{} block with an error: {}", f.kind, f.error),
        }
    }

    /// The removal count to show with the block, if anything was removed (REQ-BLK-8).
    pub fn removed(&self) -> Option<&SanitizeReport> {
        match self {
            BlockOutput::Svg { report, .. } if !report.is_clean() => Some(report),
            BlockOutput::Html(h) if !h.report.is_clean() => Some(&h.report),
            _ => None,
        }
    }

    /// The text of the removal badge in the block's chrome (REQ-BLK-8): `SanitizeReport::summary()`
    /// when anything was removed, otherwise nothing.
    pub fn badge(&self) -> Option<String> {
        self.removed()
            .map(SanitizeReport::summary)
            .filter(|s| !s.is_empty())
    }

    /// The role the accessibility tree gives the block (REQ-BLK-13, REQ-QRY-14): a picture with its
    /// text alternative, a document, a list or a table with its rows, a status for a count, or an
    /// alert for a failed block. Query results are never exposed as a picture.
    pub fn role(&self) -> &'static str {
        match self {
            BlockOutput::Chart(_) | BlockOutput::Svg { .. } => "img",
            BlockOutput::Html(_) => "document",
            BlockOutput::Query(q) => match q.result.view {
                ViewKind::List | ViewKind::Tasks => "list",
                ViewKind::Table => "table",
                ViewKind::Count => "status",
                ViewKind::Chart => "img",
            },
            BlockOutput::Error(_) => "alert",
        }
    }
}

fn fail(kind: &str, source: &str, error: BlockError) -> BlockOutput {
    BlockOutput::Error(BlockFailure {
        kind: kind.to_string(),
        error,
        source: source.to_string(),
    })
}

fn svg_alt(root: &crate::sanitize::SvgElement) -> String {
    let title = root.children.iter().find_map(|c| match c {
        SvgNode::Element(e) if e.tag == "title" => Some(e),
        _ => None,
    });
    let text = title.map(|t| {
        t.children
            .iter()
            .filter_map(|c| {
                if let SvgNode::Text(s) = c {
                    Some(s.as_str())
                } else {
                    None
                }
            })
            .collect::<String>()
    });
    match text {
        Some(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => {
            fn count(e: &crate::sanitize::SvgElement) -> usize {
                1 + e
                    .children
                    .iter()
                    .map(|c| {
                        if let SvgNode::Element(x) = c {
                            count(x)
                        } else {
                            0
                        }
                    })
                    .sum::<usize>()
            }
            format!("Drawing: SVG, {} elements", count(root))
        }
    }
}

/// Turn the source of a block into its output. `kind` is a registered kind from the registry;
/// `mermaid` is drawn by the diagram service and is an error here.
pub fn render_block(kind: &str, source: &str, ctx: &RenderContext<'_>) -> BlockOutput {
    match kind {
        "rg-chart" => match parse_chart(source) {
            Ok(spec) => BlockOutput::Chart(render_chart(&spec, ctx.theme, ctx.width)),
            Err(e) => fail(kind, source, e),
        },
        "rg-svg" => match sanitize_svg(source) {
            Ok(s) => {
                let alt = svg_alt(&s.root);
                BlockOutput::Svg {
                    svg: s.svg,
                    report: s.report,
                    alt,
                }
            }
            Err(e) => fail(kind, source, e),
        },
        "rg-html" => match sanitize_html(source) {
            Ok(h) => BlockOutput::Html(h),
            Err(e) => fail(kind, source, e),
        },
        "rg-query" => {
            let query = match parse_query_with_default(source, ctx.query_limit_default) {
                Ok(q) => q,
                Err(e) => return fail(kind, source, e),
            };
            let Some(data) = ctx.data else {
                return fail(
                    kind,
                    source,
                    BlockError::whole("no vault index is open, so there is nothing to query"),
                );
            };
            match evaluate(&query, data, &ctx.clock, &ctx.budget, ctx.cancel) {
                Ok(result) => {
                    let chart = if query.view == ViewKind::Chart {
                        result
                            .chart
                            .as_ref()
                            .map(|spec| render_chart(spec, ctx.theme, ctx.width))
                    } else {
                        None
                    };
                    BlockOutput::Query(Box::new(QueryOutput { result, chart }))
                }
                Err(e) => fail(kind, source, e),
            }
        }
        other => fail(
            other,
            source,
            BlockError::whole(format!("`{other}` is not drawn by the block renderers")),
        ),
    }
}

/// FNV-1a over the bytes: a stable hash that does not depend on the process (std's hashers are
/// randomly seeded), so a cache key is the same in every run.
pub fn content_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Widths are rounded up to a multiple of 32 so that dragging a window edge does not redraw
/// every block on every pixel (REQ-BLK-3).
pub fn width_bucket(width: u32) -> u32 {
    (width.clamp(1, 4000).div_ceil(32)) * 32
}

/// The cache key of REQ-BLK-3: kind, content hash, theme and width bucket, and for queries the
/// index version and the date.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockKey {
    /// The kind.
    pub kind: String,
    /// Hash of the source text.
    pub source_hash: u64,
    /// The theme id.
    pub theme: String,
    /// Width bucket.
    pub width_bucket: u32,
    /// Index version; queries only.
    pub index_version: Option<u64>,
    /// Today; queries only, so a result with relative dates is recomputed when the day changes.
    pub day: Option<(i32, u8, u8)>,
}

impl BlockKey {
    /// A key for a block that does not read the index.
    pub fn new(kind: &str, source: &str, theme_id: &str, width: u32) -> BlockKey {
        BlockKey {
            kind: kind.to_string(),
            source_hash: content_hash(source),
            theme: theme_id.to_string(),
            width_bucket: width_bucket(width),
            index_version: None,
            day: None,
        }
    }

    /// The same key for a query: add the index version and the date.
    pub fn with_query(mut self, index_version: u64, today: Date) -> BlockKey {
        self.index_version = Some(index_version);
        self.day = Some((today.year, today.month, today.day));
        self
    }

    fn same_source(&self, other: &BlockKey) -> bool {
        self.kind == other.kind && self.source_hash == other.source_hash
    }
}

/// What a cache lookup found.
#[derive(Debug, PartialEq)]
pub enum Lookup<'a> {
    /// An entry for exactly this key.
    Fresh(&'a BlockOutput),
    /// No entry for this key, but one for the same source under another theme, width, version or
    /// day: keep showing it with a "refreshing" mark until the new one arrives (REQ-BLK-3).
    Stale(&'a BlockOutput),
    /// Nothing; draw a placeholder and ask for a render.
    Miss,
}

/// A small cache of block outputs. Outputs are text and typed rows: nothing in it is a bitmap
/// (REQ-BLK-4). The oldest entry is dropped first.
#[derive(Debug)]
pub struct BlockCache {
    capacity: usize,
    entries: Vec<(BlockKey, BlockOutput)>,
}

impl BlockCache {
    /// A cache of at most `capacity` entries.
    pub fn new(capacity: usize) -> BlockCache {
        BlockCache {
            capacity: capacity.max(1),
            entries: Vec::new(),
        }
    }

    /// Look up `key`. A hit moves the entry to the newest position.
    pub fn lookup(&mut self, key: &BlockKey) -> Lookup<'_> {
        if let Some(i) = self.entries.iter().position(|(k, _)| k == key) {
            let e = self.entries.remove(i);
            self.entries.push(e);
            return Lookup::Fresh(&self.entries[self.entries.len() - 1].1);
        }
        match self.entries.iter().rev().find(|(k, _)| k.same_source(key)) {
            Some((_, v)) => Lookup::Stale(v),
            None => Lookup::Miss,
        }
    }

    /// Store a finished output.
    pub fn insert(&mut self, key: BlockKey, output: BlockOutput) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push((key, output));
        while self.entries.len() > self.capacity {
            self.entries.remove(0);
        }
    }

    /// Entries held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Where a block goes when printing (REQ-BLK-14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintPlacement {
    /// Scale applied to the block; 1 unless it is wider than the page.
    pub scale: f64,
    /// Width on the page.
    pub width: f64,
    /// Height on the page.
    pub height: f64,
    /// Start a new page first: the block does not fit in what is left but does fit on a page.
    pub new_page: bool,
}

/// Place a block of `w` by `h` on pages of `page_w` by `page_h` with `remaining_h` left on the
/// current page. A block that fits a page is not split; a wider one is scaled to the page width.
pub fn plan_print(w: f64, h: f64, page_w: f64, page_h: f64, remaining_h: f64) -> PrintPlacement {
    let scale = if w > page_w && w > 0.0 {
        page_w / w
    } else {
        1.0
    };
    let (width, height) = (w * scale, h * scale);
    PrintPlacement {
        scale,
        width,
        height,
        new_page: height > remaining_h && height <= page_h,
    }
}

/// A small valid block of each kind, for the slash menu and the "Insert block" commands
/// (REQ-BLK-16). The text is what goes between the fences.
pub const STARTERS: [(&str, &str); 4] = [
    (
        "rg-chart",
        "type: bar\ntitle: Notes per month\nlabels: [Jan, Feb, Mar]\nseries:\n  - name: Notes\n    values: [12, 18, 15]\n",
    ),
    (
        "rg-query",
        "from: notes\nsort: [-modified]\nlimit: 10\nview: list\n",
    ),
    (
        "rg-svg",
        "<svg viewBox=\"0 0 100 40\">\n  <rect x=\"2\" y=\"2\" width=\"96\" height=\"36\" rx=\"6\" fill=\"none\" stroke=\"currentcolor\"/>\n  <text x=\"50\" y=\"25\" text-anchor=\"middle\" font-size=\"12\">Hello</text>\n</svg>\n",
    ),
    (
        "rg-html",
        "<div style=\"padding: 8px; border: 1px solid var(--rg-border)\">\n  <p>Hello</p>\n</div>\n",
    ),
];

/// The starter for a kind.
pub fn starter(kind: &str) -> Option<&'static str> {
    STARTERS.iter().find(|(k, _)| *k == kind).map(|(_, s)| *s)
}

/// The fenced text of a starter: the fence, the kind and the source (what the slash menu inserts).
pub fn starter_block(kind: &str) -> Option<String> {
    starter(kind).map(|s| format!("```{kind}\n{s}```\n"))
}

/// Check a chart mapping that came from somewhere other than a block (for the query chart view).
pub fn chart_summary_of(source: &str) -> Option<String> {
    let y = regolith_markdown_syntax::parse_yaml(source).ok()?;
    chart_from_yaml(&y).ok().map(|s| summary(&s))
}

/// The drawn output of a chart as a diagram-service result, so charts and diagrams share one
/// kind of finished rendering (REQ-DGM-1: SVG text only).
pub fn as_rendered(svg: &ChartSvg) -> regolith_markdown_render_diagrams::Rendered {
    regolith_markdown_render_diagrams::Rendered {
        svg: svg.svg.clone(),
        width: svg.width as f32,
        height: svg.height as f32,
        baseline: None,
    }
}

/// How long the index must be quiet before queries are evaluated again (REQ-QRY-9).
pub const QUERY_DEBOUNCE_MS: u64 = 250;

/// When query blocks refresh by themselves (REQ-QRY-9): 250 ms after the last change of the
/// index, and when the date changes. Pure bookkeeping; the caller supplies the times.
#[derive(Clone, Debug)]
pub struct RefreshPlan {
    last_change_ms: Option<u64>,
    day: (i32, u8, u8),
}

impl RefreshPlan {
    /// A plan that starts on `today` with nothing pending.
    pub fn new(today: Date) -> RefreshPlan {
        RefreshPlan {
            last_change_ms: None,
            day: (today.year, today.month, today.day),
        }
    }

    /// The index changed at `now_ms` (milliseconds on any steady clock).
    pub fn index_changed(&mut self, now_ms: u64) {
        self.last_change_ms = Some(now_ms);
    }

    /// Whether queries should be evaluated again now. True once, 250 ms after the last change, and
    /// once when `today` differs from the day last seen.
    pub fn poll(&mut self, now_ms: u64, today: Date) -> bool {
        let day = (today.year, today.month, today.day);
        let mut fire = false;
        if day != self.day {
            self.day = day;
            fire = true;
        }
        if let Some(t) = self.last_change_ms {
            if now_ms.saturating_sub(t) >= QUERY_DEBOUNCE_MS {
                self.last_change_ms = None;
                fire = true;
            }
        }
        fire
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::MemoryData;
    use regolith_markdown_tasks::Weekday;

    fn ctx<'a>(
        theme: &'a ChartTheme,
        data: Option<&'a dyn QueryData>,
        cancel: &'a AtomicBool,
    ) -> RenderContext<'a> {
        RenderContext {
            query_limit_default: crate::query::DEFAULT_LIMIT,
            theme,
            width: 600,
            data,
            clock: Clock::from_unix(1_790_000_000, 0, Weekday::Monday),
            budget: Budget::scan_only(10_000),
            cancel,
        }
    }

    #[test]
    fn each_kind_renders_and_a_failure_keeps_its_source() {
        let theme = ChartTheme::default();
        let cancel = AtomicBool::new(false);
        let data = MemoryData::default();
        let c = ctx(&theme, Some(&data), &cancel);
        assert!(matches!(
            render_block("rg-chart", starter("rg-chart").unwrap(), &c),
            BlockOutput::Chart(_)
        ));
        assert!(matches!(
            render_block("rg-svg", starter("rg-svg").unwrap(), &c),
            BlockOutput::Svg { .. }
        ));
        assert!(matches!(
            render_block("rg-html", starter("rg-html").unwrap(), &c),
            BlockOutput::Html(_)
        ));
        assert!(matches!(
            render_block("rg-query", starter("rg-query").unwrap(), &c),
            BlockOutput::Query(_)
        ));
        let bad = "type: donut\nseries: []\n";
        match render_block("rg-chart", bad, &c) {
            BlockOutput::Error(f) => {
                assert_eq!(f.source, bad);
                assert_eq!((f.error.line, f.error.col), (1, 7));
                assert_eq!(f.kind, "rg-chart");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            render_block("mermaid", "graph TD", &c),
            BlockOutput::Error(_)
        ));
        assert!(matches!(
            render_block("rg-query", "from: notes", &ctx(&theme, None, &cancel)),
            BlockOutput::Error(_)
        ));
    }

    #[test]
    fn every_starter_is_valid_clean_and_in_the_registry() {
        let theme = ChartTheme::default();
        let cancel = AtomicBool::new(false);
        let data = MemoryData::default();
        let c = ctx(&theme, Some(&data), &cancel);
        assert_eq!(STARTERS.len(), 4);
        for (kind, text) in STARTERS {
            assert_eq!(regolith_markdown_syntax::block_kind(kind), Some(kind));
            let out = render_block(kind, text, &c);
            assert!(!matches!(out, BlockOutput::Error(_)), "{kind}: {out:?}");
            assert!(
                out.removed().is_none(),
                "{kind} starter must not lose anything to the sanitizer"
            );
            assert!(!out.alt().is_empty());
            let fenced = starter_block(kind).expect("starter");
            assert!(fenced.starts_with(&format!("```{kind}\n")) && fenced.ends_with("```\n"));
        }
    }

    #[test]
    fn the_key_has_every_part_of_the_specification_and_widths_are_bucketed() {
        let a = BlockKey::new("rg-chart", "type: bar", "dark", 600);
        assert_eq!(a, BlockKey::new("rg-chart", "type: bar", "dark", 600));
        assert_ne!(a, BlockKey::new("rg-chart", "type: line", "dark", 600));
        assert_ne!(a, BlockKey::new("rg-chart", "type: bar", "light", 600));
        assert_ne!(a, BlockKey::new("rg-chart", "type: bar", "dark", 700));
        assert_eq!(
            a,
            BlockKey::new("rg-chart", "type: bar", "dark", 590),
            "same bucket"
        );
        assert_eq!(width_bucket(1), 32);
        assert_eq!(width_bucket(32), 32);
        assert_eq!(width_bucket(33), 64);
        let t = Date {
            year: 2026,
            month: 10,
            day: 29,
        };
        let q = BlockKey::new("rg-query", "from: notes", "dark", 600);
        assert_ne!(q.clone().with_query(1, t), q.clone().with_query(2, t));
        assert_ne!(
            q.clone().with_query(1, t),
            q.clone().with_query(1, Date { day: 30, ..t })
        );
        assert_eq!(content_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(content_hash("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn a_changed_key_gives_the_stale_output_until_the_new_one_arrives() {
        let mut cache = BlockCache::new(2);
        let theme = ChartTheme::default();
        let cancel = AtomicBool::new(false);
        let c = ctx(&theme, None, &cancel);
        let key1 = BlockKey::new("rg-chart", starter("rg-chart").unwrap(), "dark", 600);
        assert_eq!(cache.lookup(&key1), Lookup::Miss);
        let out = render_block("rg-chart", starter("rg-chart").unwrap(), &c);
        cache.insert(key1.clone(), out.clone());
        assert_eq!(cache.lookup(&key1), Lookup::Fresh(&out));
        let key2 = BlockKey::new("rg-chart", starter("rg-chart").unwrap(), "light", 600);
        assert_eq!(cache.lookup(&key2), Lookup::Stale(&out));
        let other = BlockKey::new(
            "rg-chart",
            "type: line\nseries:\n  - values: [1]\n",
            "dark",
            600,
        );
        assert_eq!(cache.lookup(&other), Lookup::Miss);
        cache.insert(key2.clone(), out.clone());
        assert_eq!(cache.lookup(&key2), Lookup::Fresh(&out));
    }

    #[test]
    fn the_cache_drops_the_oldest_entry_and_never_exceeds_its_capacity() {
        let mut cache = BlockCache::new(2);
        let out = BlockOutput::Svg {
            svg: "<svg/>".into(),
            report: SanitizeReport::default(),
            alt: "x".into(),
        };
        for i in 0..5 {
            cache.insert(
                BlockKey::new("rg-svg", &format!("{i}"), "t", 100),
                out.clone(),
            );
            assert!(cache.len() <= 2);
        }
        assert_eq!(
            cache.lookup(&BlockKey::new("rg-svg", "0", "t", 100)),
            Lookup::Miss
        );
        assert!(matches!(
            cache.lookup(&BlockKey::new("rg-svg", "4", "t", 100)),
            Lookup::Fresh(_)
        ));
        assert!(!cache.is_empty());
    }

    #[test]
    fn printing_scales_wide_blocks_and_never_splits_one_that_fits_a_page() {
        let p = plan_print(400.0, 100.0, 500.0, 700.0, 600.0);
        assert_eq!((p.scale, p.new_page), (1.0, false));
        let p = plan_print(1000.0, 200.0, 500.0, 700.0, 600.0);
        assert_eq!(p.scale, 0.5);
        assert_eq!((p.width, p.height), (500.0, 100.0));
        let p = plan_print(400.0, 300.0, 500.0, 700.0, 200.0);
        assert!(p.new_page, "does not fit what is left, fits a page");
        let p = plan_print(400.0, 900.0, 500.0, 700.0, 200.0);
        assert!(!p.new_page, "taller than a page: it cannot be kept whole");
    }

    #[test]
    fn queries_refresh_250_ms_after_the_last_change_and_when_the_day_changes() {
        let day = Date {
            year: 2026,
            month: 10,
            day: 29,
        };
        let mut r = RefreshPlan::new(day);
        assert!(!r.poll(0, day));
        r.index_changed(1000);
        assert!(!r.poll(1100, day));
        r.index_changed(1200);
        assert!(!r.poll(1300, day), "another change restarts the wait");
        assert!(!r.poll(1449, day));
        assert!(r.poll(1450, day));
        assert!(!r.poll(1500, day), "once per burst of changes");
        assert!(
            r.poll(2000, Date { day: 30, ..day }),
            "a new day refreshes at once"
        );
        assert!(!r.poll(2001, Date { day: 30, ..day }));
    }

    #[test]
    fn a_chart_is_an_svg_rendering_for_the_diagram_service_too() {
        let theme = ChartTheme::default();
        let spec = parse_chart(starter("rg-chart").unwrap()).expect("starter");
        let svg = render_chart(&spec, &theme, 640);
        let r = as_rendered(&svg);
        assert!(
            r.svg.starts_with("<svg")
                && r.width == 640.0
                && r.height == 240.0
                && r.baseline.is_none()
        );
        assert_eq!(
            chart_summary_of(starter("rg-chart").unwrap()).as_deref(),
            Some("Chart: bar, 1 series, 3 points")
        );
    }
}
