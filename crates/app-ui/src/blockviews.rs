//! The block views of the editor, without the window (6.18.12 WP 8 and WP 9; REQ-BLK-3, REQ-BLK-8,
//! REQ-BLK-13, REQ-BLK-17, REQ-QRY-10, REQ-QRY-14, REQ-TOC-1, REQ-TASK-6).
//!
//! The editor asks for the view of a fenced block (or of a `[TOC]` line) while it lays out a note.
//! The request is queued here; [`BlockViews::take_new_requests`] starts the drawing off the
//! interface thread and returns the new cards, which the window turns into entities;
//! [`BlockViews::pump`] moves finished drawings into the cards and reports which changed.
//!
//! A card holds what to show: a picture (an SVG document, drawn by the window as an image), the
//! text alternative, the role, the removal badge, a "refreshing" mark, and rows. A row of a query
//! has actions: a click opens its note (REQ-QRY-10); a task row also has a checkbox whose click
//! toggles the task by the verified edit of REQ-TASK-6. The actions go into a queue shared with the
//! window, which performs them where it has the editor and the vault.
//!
//! A query reads a copy of the index rows ([`BlockViews::set_data`]). When the index changes or the day
//! turns, [`BlockViews::sync_queries`] draws every query card again; each keeps its old rows, marked as
//! refreshing, until the new ones arrive (REQ-BLK-3, REQ-QRY-9). A card is as tall as what it shows, up to
//! [`MAX_CARD_HEIGHT`] (D109); charts are drawn in the window's own ink (D108).
//!
//! Everything here is headless and testable. Written, not compiled (D54).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use regolith_markdown_base::{
    BaseData as _, BaseResult as BaseEvalResult, Cell as BaseCell, EvalContext,
    MemoryData as BaseMemoryData, Value as BaseValue, ViewSurface,
    display_text as base_display_text,
};
use regolith_markdown_blocks::chart::ChartTheme;
use regolith_markdown_blocks::query::{
    Budget, Cell, MemoryData, QueryData, QueryResult, ResultGroup, ResultRow, RowKind, RowTarget,
    ViewKind,
};
#[cfg(feature = "window")]
use regolith_markdown_blocks::sanitize::{SanitizeReport, sanitize_generated_svg};
use regolith_markdown_blocks::{
    BlockError, BlockFailure, BlockKey, BlockOutput, BlockRenderer, Display, RefreshPlan,
    RenderContext, TocEntry, content_hash, layout_html, render_block, toc_depth, toc_key,
    width_bucket,
};
use regolith_markdown_render_diagrams::Theme;
#[cfg(feature = "window")]
use regolith_markdown_render_diagrams::{MermaidBackend, Renderer};
use regolith_markdown_tasks::{
    Date, IndexedTask, ToggleOptions, View, line_hash, verified_toggle, view_from_toml,
};
use regolith_markdown_vault_core::VaultPath;

use crate::clock::query_clock;
use regolith_markdown_workspace::SavedViewFile;

/// The kinds the editor draws in place (D64). `mermaid` is rendered to SVG by the diagram service and drawn as a
/// vector picture; no bitmap cache (HC-9, item 20). Without the `window` feature there is no backend, so the fence
/// stays as source text.
pub const DRAWN_KINDS: [&str; 8] = [
    "rg-chart",
    "rg-svg",
    "rg-html",
    "rg-query",
    "mermaid",
    "excalidraw",
    "drawio",
    "base",
];

/// Render an `excalidraw` or `drawio` fence as a sanitized SVG card, embedded in a note (D151, D163, D165).
/// The conversion is pure Rust through `diagram-view`; no webview or JavaScript engine is involved.
#[cfg(feature = "window")]
fn diagram_fence_output(kind: &str, source: &str) -> BlockOutput {
    use regolith_markdown_diagram_view::{detect, to_svg};

    let name = if kind == "excalidraw" {
        "embedded.excalidraw"
    } else {
        "embedded.drawio"
    };
    match detect(name, source.as_bytes()).and_then(|diagram| to_svg(&diagram)) {
        Ok(svg) => match sanitize_generated_svg(&svg) {
            Ok(clean) => BlockOutput::Svg {
                svg: clean.svg,
                report: clean.report,
                alt: format!("{kind} diagram embedded in the note"),
            },
            Err(error) => BlockOutput::Error(BlockFailure {
                kind: kind.to_string(),
                error,
                source: source.to_string(),
            }),
        },
        Err(error) => BlockOutput::Error(BlockFailure {
            kind: kind.to_string(),
            error: BlockError::new(0, 0, error.to_string()),
            source: source.to_string(),
        }),
    }
}

/// Draw a fence in ink on white, for paper; `None` when `kind` is not a drawn kind (D360).
pub fn draw_block(
    kind: &str,
    source: &str,
    width: u32,
    queries: Option<(&dyn QueryData, usize)>,
) -> Option<BlockOutput> {
    let colors = BlockColors::builtin("light");
    match kind {
        "mermaid" => Some(mermaid_output(source, &colors.page_theme())),
        #[cfg(feature = "window")]
        "excalidraw" | "drawio" => Some(diagram_fence_output(kind, source)),
        "rg-chart" | "rg-svg" | "rg-html" | "rg-query" => {
            let ctx = RenderContext {
                query_limit_default: queries.map_or(1, |(_, limit)| limit),
                theme: &colors.chart_theme(),
                width,
                data: queries.map(|(data, _)| data),
                clock: query_clock(jiff::Timestamp::now().as_second()),
                budget: Budget::scan_only(10_000),
                cancel: &AtomicBool::new(false),
            };
            Some(render_block(kind, source, &ctx))
        }
        _ => None,
    }
}

/// Render a `mermaid` fence as a sanitized SVG card (item 20). The backend is pure Rust and returns a vector
/// document; it is sanitized like any other SVG block before the window draws it, so scripts and external links
/// cannot reach the view. The text alternative names the diagram so a screen reader has something to announce.
fn mermaid_output(source: &str, theme: &Theme) -> BlockOutput {
    #[cfg(feature = "window")]
    {
        match MermaidBackend.render_mermaid(source, theme) {
            Ok(rendered) => match sanitize_generated_svg(&rendered.svg) {
                Ok(clean) => {
                    let headline = source.lines().next().unwrap_or("diagram").trim();
                    BlockOutput::Svg {
                        svg: clean.svg,
                        // A Mermaid source cannot write SVG attributes: the ones dropped here are the
                        // renderer's own, so the badge must not tell the author something was removed.
                        report: SanitizeReport {
                            attributes: 0,
                            ..clean.report
                        },
                        alt: format!("Mermaid diagram: {headline}"),
                    }
                }
                Err(error) => BlockOutput::Error(BlockFailure {
                    kind: "mermaid".to_string(),
                    error,
                    source: source.to_string(),
                }),
            },
            Err(error) => BlockOutput::Error(BlockFailure {
                kind: "mermaid".to_string(),
                error: BlockError::new(
                    error.line.unwrap_or(0),
                    error.column.unwrap_or(0),
                    error.message,
                ),
                source: source.to_string(),
            }),
        }
    }
    #[cfg(not(feature = "window"))]
    {
        let _ = (source, theme);
        BlockOutput::Error(BlockFailure {
            kind: "mermaid".to_string(),
            error: BlockError::new(0, 0, "Mermaid rendering needs the window feature"),
            source: source.to_string(),
        })
    }
}

/// The kind of the `[TOC]` widget. It is not a fence; the editor asks for it with this kind.
pub const TOC_KIND: &str = "toc";

/// Height of one line of a card, in layout units. Measured on the 0.3.28 screenshots (2x): 60 px between lines, which
/// is 30 units, not the 22 first guessed.
pub const ROW_HEIGHT: f32 = 30.0;

/// The kind of a query block.
pub const QUERY_KIND: &str = "rg-query";

/// The kind of an inline `base` fenced block.
pub const BASE_KIND: &str = "base";

/// The deepest embed nesting that still draws a base embed (the canvas embed's cap).
pub const BASE_EMBED_MAX_DEPTH: u32 = 3;

/// The width the editor lays out at when it has none to give (its default), in layout units.
pub const DEFAULT_LAYOUT_WIDTH: u32 = 600;

/// How many frames the editor may go without asking at a width of its own before the default is taken as its real width.
const REAL_WIDTH_FRAMES: u64 = 8;

/// The tallest a card grows, in layout units. A result that needs more is cut to fit and says how many rows are left.
pub const MAX_CARD_HEIGHT: f32 = 480.0;

/// The room a card's padding takes, top and bottom together, in layout units.
pub const CARD_PAD: f32 = 16.0;

/// The least height of a picture, in layout units.
pub const MIN_PICTURE_HEIGHT: f32 = 48.0;

/// The width a character takes in a table cell, in layout units. Measured on the 0.3.30 screenshots (2x): a date
/// `2026-11-11 02:47` is 126.5 units of ink for 16 characters, a word such as `Welcome` 51 for 7, and the advance widths
/// the layout wraps by are a little more. 8.0 wrapped both; 9.5 leaves room.
pub const CHAR_UNITS: f32 = 9.5;

/// Room added to every column, in layout units. A flat width a character cannot fit a proportional font: on the 0.3.32
/// screenshot `Welcome` (7 characters, with a wide W and m) is 66 units, 9.5 a character, and was cut at its last letter
/// in a column of exactly that; `2026-11-11 02:47` is 129, 8 a character.
pub const COLUMN_PAD: f32 = 12.0;

/// The narrowest and the widest a table column is drawn, in layout units.
pub const MIN_COLUMN_WIDTH: f32 = 40.0;
pub const MAX_COLUMN_WIDTH: f32 = 320.0;

/// The width of each column of a table card: the longest of its header and its cells, and [`COLUMN_PAD`], so the columns
/// line up and an empty cell keeps its place. A wide character (three bytes or more in UTF-8: Japanese, an emoji) counts as two.
pub fn column_widths(columns: &[String], rows: &[CardRow]) -> Vec<f32> {
    fn weight(text: &str) -> usize {
        text.chars()
            .map(|c| if c.len_utf8() >= 3 { 2 } else { 1 })
            .sum()
    }
    // Only rows of a grid count: a group title or the "… and N more" line is one cell.
    let grid = || rows.iter().filter(|r| r.cells.len() > 1);
    let count = grid()
        .map(|r| r.cells.len())
        .chain([columns.len()])
        .max()
        .unwrap_or(0);
    (0..count)
        .map(|i| {
            let longest = columns
                .get(i)
                .map(|c| weight(c.as_str()))
                .into_iter()
                .chain(
                    grid()
                        .filter_map(|r| r.cells.get(i))
                        .map(|c| weight(c.as_str())),
                )
                .max()
                .unwrap_or(0);
            (longest as f32 * CHAR_UNITS + COLUMN_PAD).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
        })
        .collect()
}

/// The lines of text a card may show: what fits [`MAX_CARD_HEIGHT`] after its padding and the two lines a badge and
/// a refreshing mark may add.
pub fn max_lines() -> usize {
    ((MAX_CARD_HEIGHT - CARD_PAD - 2.0 * ROW_HEIGHT) / ROW_HEIGHT).floor() as usize
}

/// How many lines `text` takes in a card `width` units wide, at about 7.5 units a character. At least one.
pub fn text_lines(text: &str, width: u32) -> usize {
    let per_line = (((width as f32 - CARD_PAD) / 7.5).floor() as usize).max(8);
    text.lines()
        .map(|line| line.chars().count().div_ceil(per_line).max(1))
        .sum::<usize>()
        .max(1)
}

/// The size an SVG document declares on its root element: `width` and `height`, else the `viewBox`.
/// `None` when it declares neither (or a size in percent).
pub fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("<svg")?;
    let tag = &svg[start..start + svg[start..].find('>')?];
    let attr = |name: &str| -> Option<String> {
        let needle = format!("{name}=\"");
        let mut from = 0;
        while let Some(i) = tag[from..].find(&needle) {
            let at = from + i;
            let value_start = at + needle.len();
            // The name must begin here: `width` must not match inside `stroke-width`.
            if at == 0 || tag.as_bytes()[at - 1].is_ascii_whitespace() {
                let end = tag[value_start..].find('"')?;
                return Some(tag[value_start..value_start + end].to_string());
            }
            from = value_start;
        }
        None
    };
    let number = |text: &str| {
        text.trim()
            .trim_end_matches("px")
            .trim()
            .parse::<f32>()
            .ok()
    };
    if let (Some(w), Some(h)) = (
        attr("width").and_then(|t| number(&t)),
        attr("height").and_then(|t| number(&t)),
    ) && w > 0.0
        && h > 0.0
    {
        return Some((w, h));
    }
    let view_box = attr("viewBox")?;
    let parts: Vec<f32> = view_box
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    match parts.as_slice() {
        [_, _, w, h] if *w > 0.0 && *h > 0.0 => Some((*w, *h)),
        _ => None,
    }
}

/// The height of a picture in a card `width` units wide, from the size the picture declares: in proportion, shrunk to
/// the card's width, never enlarged past its own size, and kept within [`MIN_PICTURE_HEIGHT`] and the card's maximum.
/// A picture that declares no size gets the height of an SVG block.
pub fn picture_height(width: u32, size: Option<(f32, f32)>) -> f32 {
    let inner = (width as f32 - CARD_PAD).max(1.0);
    match size {
        Some((w, h)) if w > 0.0 && h > 0.0 => {
            let natural = if w < inner { h } else { h * inner / w };
            natural.clamp(MIN_PICTURE_HEIGHT, MAX_CARD_HEIGHT - CARD_PAD)
        }
        _ => reserved_height("rg-svg") - CARD_PAD,
    }
}

/// What the badge and the refreshing mark add to a card's height.
pub fn extra_height(badge: bool, refreshing: bool) -> f32 {
    (usize::from(badge) + usize::from(refreshing)) as f32 * ROW_HEIGHT
}

/// The height of the picture inside a card that shows one: what is left after the padding and the extra lines.
pub fn picture_box(state: &CardState) -> f32 {
    (state.height - CARD_PAD - extra_height(state.badge.is_some(), state.refreshing))
        .max(MIN_PICTURE_HEIGHT)
}

/// The colors blocks are drawn in: the window's own, so that a chart, an HTML block or an SVG reads on the page it sits
/// on, light or dark (D111). Before 0.3.36 every block was drawn for the light page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockColors {
    /// The theme id (`light`, `dark`): part of a drawing's cache key.
    pub id: String,
    /// Text and line color, `#rrggbb`.
    pub foreground: String,
    /// The muted text color.
    pub muted: String,
    /// The color of grid lines and rules.
    pub grid: String,
    /// The page color.
    pub background: String,
}

impl BlockColors {
    /// From the window's theme, as the `0xRRGGBB` values its palette holds.
    pub fn from_rgb(id: &str, background: u32, text: u32, muted: u32, border: u32) -> BlockColors {
        let hex = |c: u32| format!("#{:06x}", c & 0x00ff_ffff);
        BlockColors {
            id: id.to_string(),
            foreground: hex(text),
            muted: hex(muted),
            grid: hex(border),
            background: hex(background),
        }
    }

    /// The colors of the built-in light or dark theme, for a `BlockViews` that is not given the window's.
    pub fn builtin(theme_id: &str) -> BlockColors {
        if theme_id == "dark" {
            // D213: the crimson dark theme. The blocks follow it so a chart sits on the same page.
            BlockColors::from_rgb("dark", 0x07_02_03, 0xe9_ed_f1, 0xc9_bd_c1, 0x8a_5a_62)
        } else {
            BlockColors::from_rgb("light", 0xff_ff_ff, 0x1a_1a_1a, 0x55_55_55, 0xd4_d4_d4)
        }
    }

    /// What a chart is drawn with: these colors and the chart's own series colors.
    pub fn chart_theme(&self) -> ChartTheme {
        let base = ChartTheme::default();
        ChartTheme {
            id: self.id.clone(),
            foreground: self.foreground.clone(),
            muted: self.muted.clone(),
            grid: self.grid.clone(),
            // ED-5 (D259): by name, so the SVG renderer finds the bundled face; the generic
            // `sans-serif` resolved to the first face the system lists.
            font_family: crate::fonts::BUNDLED_FONT_FAMILY.to_string(),
            series: base.series,
        }
    }

    /// What an HTML block is laid out with.
    pub fn page_theme(&self) -> Theme {
        Theme {
            id: self.id.clone(),
            foreground: self.foreground.clone(),
            background: self.background.clone(),
        }
    }
}

/// The colors charts are drawn with, for a built-in window theme: dark ink on the light page, light ink on the dark one.
/// `ChartTheme::default()` is the dark palette, which would be unreadable on the light page (D108).
pub fn chart_theme(theme_id: &str) -> ChartTheme {
    BlockColors::builtin(theme_id).chart_theme()
}

/// The height of a `[TOC]` card: its text alternative on the first line, then a line for each heading, within the
/// card's limits. The blocks crate's `toc_height` counts 22 units a line, which clips the card.
pub fn toc_card_height(entries: usize) -> f32 {
    (CARD_PAD + (1 + entries) as f32 * ROW_HEIGHT).clamp(60.0, MAX_CARD_HEIGHT)
}

/// An SVG with `currentcolor` replaced by `ink`. The sanitizer writes the keyword in lower case, which the SVG decoder
/// does not know as `currentColor`, so a stroke or fill that asked for the text color was drawn as nothing.
pub fn with_ink(svg: &str, ink: &str) -> String {
    svg.replace("=\"currentcolor\"", &format!("=\"{ink}\""))
}

/// An SVG with a default `fill` on its root element, unless it has one. In SVG a shape with no fill is black, which on a
/// dark page is the one color that cannot be seen, and a drawing in a note is meant for the page it is on (the starter
/// drawing is a circle with no fill beside a stroke of `currentColor`). Only the root's fill, which a shape inherits, is
/// set: a shape with a fill of its own, `none` included, keeps it.
pub fn with_default_fill(svg: &str, ink: &str) -> String {
    let Some(start) = svg.find("<svg") else {
        return svg.to_string();
    };
    let Some(length) = svg[start..].find('>') else {
        return svg.to_string();
    };
    let tag = &svg[start..start + length];
    // A `fill=` that starts an attribute: `fill-rule=` and `stroke-fill=` are not it.
    let has_fill = tag
        .match_indices("fill=")
        .any(|(i, _)| tag[..i].ends_with(|c: char| c.is_ascii_whitespace()));
    if has_fill {
        return svg.to_string();
    }
    let at = start + "<svg".len();
    format!("{} fill=\"{ink}\"{}", &svg[..at], &svg[at..])
}

/// Seconds since the Unix epoch, now.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Whether a fence of this kind is drawn by [`BlockViews`].
pub fn is_drawn_kind(kind: &str) -> bool {
    DRAWN_KINDS.contains(&kind)
}

/// Whether a base embed at `depth` may draw; the cap is exclusive, as for canvas embeds.
pub fn base_embed_depth_allows(depth: u32) -> bool {
    depth < BASE_EMBED_MAX_DEPTH
}

/// One file-resolution result for a written `.base` embed target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseEmbedResolution {
    /// The one vault path the target names.
    Found(VaultPath),
    /// More than one vault `.base` file has the bare name; never guessed.
    Ambiguous {
        /// The target as written.
        target: String,
        /// Matching vault paths, in file-list order.
        matches: Vec<String>,
    },
    /// Nothing in the vault names the target.
    Missing,
}

/// Resolve a written `.base` embed target (`Board.base`, `folder/Board.base`) over the vault's
/// file list. Exact case-insensitive path first, then a unique case-insensitive file name. Pure.
pub fn resolve_base_embed(files: &[VaultPath], target: &str) -> BaseEmbedResolution {
    if let Some(found) = crate::basetab::find_base_file(files, target) {
        return BaseEmbedResolution::Found(found);
    }
    let wanted = target.trim().trim_start_matches('/');
    let matches: Vec<String> = files
        .iter()
        .filter(|file| {
            crate::basetab::is_base_path(file.as_str())
                && file.file_name().eq_ignore_ascii_case(wanted)
        })
        .map(|file| file.as_str().to_string())
        .collect();
    if matches.len() > 1 {
        BaseEmbedResolution::Ambiguous {
            target: target.to_string(),
            matches,
        }
    } else {
        BaseEmbedResolution::Missing
    }
}

/// The placeholder reason for a missing base embed.
pub fn base_embed_missing_reason(target: &str) -> String {
    format!("no base at {target} in this vault")
}

/// The placeholder reason for an ambiguous base embed.
pub fn base_embed_ambiguous_reason(target: &str, matches: &[String]) -> String {
    format!(
        "more than one base matches {target}: {}",
        matches.join(", ")
    )
}

/// A base evaluation failure with the source position, when the failure is a parse error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseEvalFailure {
    /// Source line, from 1, or 0 for a whole-base failure.
    pub line: u32,
    /// Source column, from 1, or 0 for a whole-base failure.
    pub col: u32,
    /// Human-readable reason.
    pub message: String,
}

impl BaseEvalFailure {
    /// One readable line for a placeholder or status message.
    pub fn reason(&self) -> String {
        if self.line == 0 {
            self.message.clone()
        } else {
            format!("Line {}, column {}: {}", self.line, self.col, self.message)
        }
    }
}

/// The evaluation context a base block or embed uses: the injected clock and time zone, a stable
/// random seed, and `this_path` (the base file in a tab, the containing note in an embed or inline
/// block). Base never reads the clock itself; this helper does.
pub fn base_eval_context(this_path: Option<&str>, now_ms: i64) -> EvalContext {
    let mut ctx = EvalContext::zoned(now_ms.max(0), jiff::tz::TimeZone::system());
    ctx.this_path = this_path.map(str::to_string);
    ctx.random_seed = 0x5eed_1234_abcd_ef01;
    ctx
}

/// Evaluate a base source in an embed/inline context (`fragment` picks a view by name; `None` picks
/// the first view). Returns the result and classified surface, or a readable failure.
pub fn evaluate_base_source(
    source: &str,
    fragment: Option<&str>,
    data: &BaseMemoryData,
    this_path: Option<&str>,
    now_ms: i64,
) -> Result<(BaseEvalResult, ViewSurface), BaseEvalFailure> {
    let ctx = base_eval_context(this_path, now_ms);
    let (result, surface) =
        crate::basetab::BaseTab::evaluate_embedded(source, fragment, data, &ctx);
    if result.fatal {
        if let Some(diag) = result.diagnostics.iter().find(|d| d.is_error()) {
            return Err(BaseEvalFailure {
                line: diag.line,
                col: diag.col,
                message: diag.message.clone(),
            });
        }
        return Err(BaseEvalFailure {
            line: 0,
            col: 0,
            message: "The base source could not be parsed".to_string(),
        });
    }
    if !result.supported {
        let message = match &surface {
            ViewSurface::Unsupported { reason, .. } => reason.clone(),
            _ => result
                .status_message()
                .unwrap_or_else(|| "This base view cannot be shown".to_string()),
        };
        return Err(BaseEvalFailure {
            line: 0,
            col: 0,
            message,
        });
    }
    Ok((result, surface))
}

fn base_cell_to_query(cell: &BaseCell) -> Cell {
    if let Some(error) = &cell.error {
        return Cell::Text(format!("Error: {error}"));
    }
    match &cell.value {
        BaseValue::Null => Cell::Empty,
        BaseValue::Bool(value) => Cell::Bool(*value),
        BaseValue::Number(value) => Cell::Number(*value),
        BaseValue::String(value) => Cell::Text(value.clone()),
        BaseValue::Date(value) => Cell::Date(value.display()),
        BaseValue::Duration(value) => Cell::Text(value.display()),
        BaseValue::List(items) => Cell::List(items.iter().map(base_display_text).collect()),
        BaseValue::Object(_) => Cell::Text(base_display_text(&cell.value)),
        BaseValue::File(path) => Cell::Link {
            text: path.clone(),
            path: path.clone(),
        },
        BaseValue::Link(link) => Cell::Link {
            text: link.display.clone().unwrap_or_else(|| link.target.clone()),
            path: link.resolved.clone().unwrap_or_else(|| link.target.clone()),
        },
        BaseValue::Url(value) => Cell::Text(value.clone()),
        BaseValue::Image(value) => Cell::Text(value.clone()),
        BaseValue::Icon(value) => Cell::Text(value.clone()),
        BaseValue::Html(_) => Cell::Text(crate::basetab::cell_display(cell)),
        BaseValue::Regex(value) => Cell::Text(format!("/{}/{}", value.pattern, value.flags)),
    }
}

/// Convert an evaluated base view into the existing query block output: a table for tables, a
/// list of rows for cards/list/kanban, every row targeting its vault file. Errors become readable
/// error cards, and an empty result carries the "no rows" text the query card already understands.
pub fn base_result_to_block_output(
    source: &str,
    result: &BaseEvalResult,
    surface: &ViewSurface,
) -> BlockOutput {
    let view = match surface {
        ViewSurface::Table(_) => ViewKind::Table,
        ViewSurface::Cards(_) | ViewSurface::List(_) | ViewSurface::Kanban(_) => ViewKind::List,
        ViewSurface::Unsupported { .. } => ViewKind::Table,
    };
    let columns: Vec<String> = result.columns.iter().map(|c| c.title.clone()).collect();
    let row_of = |row: &regolith_markdown_base::ResultRow| ResultRow {
        cells: row.cells.iter().map(base_cell_to_query).collect(),
        target: Some(RowTarget::Note {
            path: row.path.clone(),
        }),
    };
    let groups = if result.grouped && !result.groups.is_empty() {
        result
            .groups
            .iter()
            .map(|group| ResultGroup {
                title: Some(if group.label.is_empty() {
                    "None".to_string()
                } else {
                    group.label.clone()
                }),
                rows: group
                    .rows
                    .iter()
                    .filter_map(|&index| result.rows.get(index))
                    .map(&row_of)
                    .collect(),
            })
            .collect()
    } else if result.rows.is_empty() {
        Vec::new()
    } else {
        vec![ResultGroup {
            title: None,
            rows: result.rows.iter().map(&row_of).collect(),
        }]
    };
    let empty_text = result
        .notice
        .clone()
        .unwrap_or_else(|| "No rows.".to_string());
    let alt = match &result.notice {
        Some(notice) if !notice.is_empty() => format!(
            "Base view {}: {} rows. {notice}",
            result.view_name, result.visible_count
        ),
        _ => format!(
            "Base view {}: {} rows",
            result.view_name, result.visible_count
        ),
    };
    let query = QueryResult {
        row_kind: RowKind::Notes,
        view,
        title: Some(result.view_name.clone()),
        columns,
        groups,
        grouped: result.grouped,
        count: None,
        chart: None,
        total: result.total_matched,
        shown: result.visible_count,
        truncated: result.visible_count < result.total_matched,
        partial: result.partial,
        canceled: false,
        scanned: 0,
        empty_text,
        notice: result.notice.clone().unwrap_or_default(),
        alt,
        announcement: format!("{} rows", result.visible_count),
    };
    let _ = source;
    BlockOutput::Query(Box::new(regolith_markdown_blocks::QueryOutput {
        result: query,
        chart: None,
    }))
}

/// Evaluate an inline `base` fence to the query block output, or a readable error card.
pub fn base_block_output(
    source: &str,
    data: Option<&BaseMemoryData>,
    this_path: Option<&str>,
    now_ms: i64,
) -> BlockOutput {
    let Some(data) = data else {
        return BlockOutput::Error(BlockFailure {
            kind: BASE_KIND.to_string(),
            error: BlockError::whole(
                "no vault index is open, so this base has no files to evaluate",
            ),
            source: source.to_string(),
        });
    };
    match evaluate_base_source(source, None, data, this_path, now_ms) {
        Ok((result, surface)) => base_result_to_block_output(source, &result, &surface),
        Err(failure) => BlockOutput::Error(BlockFailure {
            kind: BASE_KIND.to_string(),
            error: BlockError::new(failure.line, failure.col, failure.message),
            source: source.to_string(),
        }),
    }
}

/// One row of a base embed's readable table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseEmbedRow {
    /// Cell texts in display order.
    pub cells: Vec<String>,
    /// Vault path a click opens, for a file row.
    pub target: Option<String>,
    /// A group heading or other non-clickable separator row.
    pub header: bool,
}

/// The pure, headless model an embed draws: a readable table of the evaluated view's rows with
/// clickable targets, plus the view name, notices and empty text.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseEmbedModel {
    /// The `.base` file's vault path.
    pub path: String,
    /// The embedding note's path, used as `this`.
    pub this_path: Option<String>,
    /// Selected view name.
    pub view_name: String,
    /// Surface kind (`table`, `cards`, `list`, `kanban`).
    pub view_kind: String,
    /// Column titles.
    pub columns: Vec<String>,
    /// Display rows in view order.
    pub rows: Vec<BaseEmbedRow>,
    /// Limit/search/group notice, if any.
    pub notice: Option<String>,
    /// Diagnostic status line, if any.
    pub status: Option<String>,
    /// Total rows matching the view filters before limit.
    pub total_matched: usize,
    /// Rows displayed.
    pub visible_count: usize,
    /// Whether evaluation stopped at a budget and returned partial rows.
    pub partial: bool,
    /// Text shown when the table is empty.
    pub empty_text: String,
}

fn base_surface_table(
    _result: &BaseEvalResult,
    surface: &ViewSurface,
) -> (&'static str, Vec<String>, Vec<BaseEmbedRow>) {
    match surface {
        ViewSurface::Table(table) => {
            let columns: Vec<String> = table.columns.iter().map(|c| c.title.clone()).collect();
            let mut rows = Vec::new();
            if !table.groups.is_empty() {
                for group in &table.groups {
                    let label = if group.label.is_empty() {
                        "None".to_string()
                    } else {
                        group.label.clone()
                    };
                    rows.push(BaseEmbedRow {
                        cells: vec![label],
                        target: None,
                        header: true,
                    });
                    for &index in &group.rows {
                        if let Some(row) = table.rows.get(index) {
                            rows.push(BaseEmbedRow {
                                cells: row.cells.iter().map(|c| c.text.clone()).collect(),
                                target: Some(row.path.clone()),
                                header: false,
                            });
                        }
                    }
                }
            } else {
                for row in &table.rows {
                    rows.push(BaseEmbedRow {
                        cells: row.cells.iter().map(|c| c.text.clone()).collect(),
                        target: Some(row.path.clone()),
                        header: false,
                    });
                }
            }
            ("table", columns, rows)
        }
        ViewSurface::Cards(cards) => {
            let mut field_titles: Vec<String> = Vec::new();
            for card in &cards.cards {
                for field in &card.fields {
                    if !field_titles.contains(&field.title) {
                        field_titles.push(field.title.clone());
                    }
                }
            }
            let mut columns = vec!["Title".to_string()];
            columns.extend(field_titles.iter().cloned());
            let row_of = |card: &regolith_markdown_base::CardModel| {
                let mut cells = vec![card.title.clone()];
                for title in &field_titles {
                    cells.push(
                        card.fields
                            .iter()
                            .find(|field| &field.title == title)
                            .map(|field| field.cell.text.clone())
                            .unwrap_or_default(),
                    );
                }
                BaseEmbedRow {
                    cells,
                    target: Some(card.path.clone()),
                    header: false,
                }
            };
            let mut rows = Vec::new();
            if !cards.groups.is_empty() {
                for group in &cards.groups {
                    let label = if group.label.is_empty() {
                        "None".to_string()
                    } else {
                        group.label.clone()
                    };
                    rows.push(BaseEmbedRow {
                        cells: vec![label],
                        target: None,
                        header: true,
                    });
                    for &index in &group.rows {
                        if let Some(card) = cards.cards.get(index) {
                            rows.push(row_of(card));
                        }
                    }
                }
            } else {
                rows.extend(cards.cards.iter().map(&row_of));
            }
            ("cards", columns, rows)
        }
        ViewSurface::List(list) => {
            let columns = vec!["Item".to_string()];
            let mut rows = Vec::new();
            if !list.groups.is_empty() {
                for group in &list.groups {
                    let label = if group.label.is_empty() {
                        "None".to_string()
                    } else {
                        group.label.clone()
                    };
                    rows.push(BaseEmbedRow {
                        cells: vec![label],
                        target: None,
                        header: true,
                    });
                    for &index in &group.rows {
                        if let Some(item) = list.items.get(index) {
                            rows.push(BaseEmbedRow {
                                cells: vec![item.line.clone()],
                                target: Some(item.path.clone()),
                                header: false,
                            });
                        }
                    }
                }
            } else {
                for item in &list.items {
                    rows.push(BaseEmbedRow {
                        cells: vec![item.line.clone()],
                        target: Some(item.path.clone()),
                        header: false,
                    });
                }
            }
            ("list", columns, rows)
        }
        ViewSurface::Kanban(board) => {
            let columns = vec!["Column".to_string(), "Card".to_string()];
            let mut rows = Vec::new();
            for column in &board.columns {
                let label = if column.label.is_empty() {
                    "None".to_string()
                } else {
                    column.label.clone()
                };
                for card in &column.cards {
                    rows.push(BaseEmbedRow {
                        cells: vec![label.clone(), card.title.clone()],
                        target: Some(card.path.clone()),
                        header: false,
                    });
                }
            }
            ("kanban", columns, rows)
        }
        ViewSurface::Unsupported { .. } => ("unsupported", Vec::new(), Vec::new()),
    }
}

/// Evaluate a `.base` source for an embed: `path` is the base file (for the model), `this_path` the
/// embedding note, `fragment` the optional `#View` selection. The returned model is purely data so
/// tests and the window share one conversion.
pub fn base_embed_model(
    path: &str,
    this_path: Option<&str>,
    fragment: Option<&str>,
    source: &str,
    data: &BaseMemoryData,
    now_ms: i64,
) -> Result<BaseEmbedModel, BaseEvalFailure> {
    let (result, surface) = evaluate_base_source(source, fragment, data, this_path, now_ms)?;
    let (view_kind, columns, rows) = base_surface_table(&result, &surface);
    let empty_text = if rows
        .iter()
        .all(|row| row.header || row.cells.iter().all(|cell| cell.is_empty()))
    {
        result
            .notice
            .clone()
            .unwrap_or_else(|| "No rows.".to_string())
    } else {
        String::new()
    };
    Ok(BaseEmbedModel {
        path: path.to_string(),
        this_path: this_path.map(str::to_string),
        view_name: result.view_name.clone(),
        view_kind: view_kind.to_string(),
        columns,
        rows,
        notice: result.notice.clone(),
        status: result.status_message(),
        total_matched: result.total_matched,
        visible_count: result.visible_count,
        partial: result.partial,
        empty_text,
    })
}

/// The saved task views of a vault, from the files the session reads (REQ-TASK-5, REQ-QRY-11). A file that is not a
/// valid view is left out. Also returns a stamp of the files' names and texts, so the window can tell when they change.
pub fn saved_views_from(files: &[SavedViewFile]) -> (Vec<View>, u64) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut views = Vec::new();
    for file in files {
        file.name.hash(&mut hasher);
        file.text.hash(&mut hasher);
        if let Ok(view) = view_from_toml(&file.name, &file.text) {
            views.push(view);
        }
    }
    views.sort_by(|a, b| a.name.cmp(&b.name));
    (views, hasher.finish())
}

/// The header of a card drawn as one line per row: the column names, leaving out a column whose cell is empty in every
/// row, so the header names only what the rows show (REQ-QRY-6). With no rows, every column is named.
pub fn header_cells(columns: &[String], rows: &[CardRow]) -> Vec<String> {
    columns
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            rows.is_empty()
                || rows
                    .iter()
                    .any(|r| r.cells.get(*i).is_some_and(|c| !c.trim().is_empty()))
        })
        .map(|(_, name)| name.clone())
        .collect()
}

/// The text between the cells of a row that is drawn as one line (REQ-QRY-6).
pub const CELL_SEPARATOR: &str = "  ·  ";

/// Joins a row's cells into one line. An empty cell, such as a task with no priority, is left out, so it does not
/// leave a gap between two separators (REQ-QRY-6).
pub fn join_cells<S: AsRef<str>>(cells: &[S]) -> String {
    cells
        .iter()
        .map(AsRef::as_ref)
        .filter(|cell| !cell.trim().is_empty())
        .collect::<Vec<&str>>()
        .join(CELL_SEPARATOR)
}

/// The key of a drawn block: its kind and its source, with carriage returns and trailing whitespace removed, so the
/// source read from a note and the source the editor passes to the block provider compare equal (REQ-BLK-1).
fn block_key(kind: &str, source: &str) -> (String, String) {
    (
        kind.to_string(),
        source.replace('\r', "").trim_end().to_string(),
    )
}

/// Cache context of an inline base block: the containing note path and its source. Both the card id
/// and the block key include it, so two notes with the same fence do not share a `this` context.
fn base_context_key(this_path: Option<&str>, source: &str) -> String {
    format!("{}\u{0}{source}", this_path.unwrap_or(""))
}

/// The fence a line starts with: its marker, its length and the text after it. The editor's rule: only the same
/// marker, at least as long and with nothing after it, closes a block.
fn fence_run(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim_start();
    let marker = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = line.chars().take_while(|c| *c == marker).count();
    let rest = &line[len..];
    (len >= 3 && !(marker == '`' && rest.contains('`'))).then_some((marker, len, rest))
}

/// The blocks a note draws, as keys for [`BlockViews::drop_unused`]. Found the way the editor finds them when it asks
/// the block provider: a fence whose info string is a drawn kind, with the lines between the fences joined by line
/// breaks (REQ-BLK-1). Other fences stay code and are not returned. Reads the text only.
pub fn drawn_blocks_in(text: &str) -> HashSet<(String, String)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = HashSet::new();
    let mut i = 0;
    while i < lines.len() {
        let Some((marker, len, info)) = fence_run(lines[i]) else {
            i += 1;
            continue;
        };
        let kind = info.trim();
        let mut j = i + 1;
        while j < lines.len()
            && !fence_run(lines[j])
                .is_some_and(|(m, n, rest)| m == marker && n >= len && rest.trim().is_empty())
        {
            j += 1;
        }
        if j >= lines.len() {
            break;
        }
        if is_drawn_kind(kind) {
            out.insert(block_key(kind, &lines[i + 1..j].join("\n")));
        }
        i = j + 1;
    }
    out
}

/// The height a card reserves while its output is unknown, in layout units.
pub fn reserved_height(kind: &str) -> f32 {
    match kind {
        "rg-chart" => 240.0,
        "rg-svg" => 200.0,
        "rg-html" => 160.0,
        "rg-query" | "base" => 220.0,
        _ => 120.0,
    }
}

/// How many query rows fit a card of `height`.
pub fn visible_rows(height: f32) -> usize {
    ((height - 24.0) / ROW_HEIGHT).floor().max(1.0) as usize
}

/// What a click on a card does. The window performs it.
#[derive(Clone, Debug, PartialEq)]
pub enum CardAction {
    /// Open the row's note, at its heading or task (REQ-QRY-10).
    Open(RowTarget),
    /// Toggle the task by the verified edit (REQ-TASK-6).
    Toggle(Box<IndexedTask>),
    /// Move the caret to this byte offset of the open note (a `[TOC]` entry).
    Jump(usize),
    /// Open the native editor for an inline diagram card on the open note.
    EditDiagram { kind: String, source: String },
}

/// One queued [`CardAction`] plus where it originated: the shared card queues
/// `from_face: false`, a canvas face's card twin queues `true`. Origin rides beside the
/// action rather than inside it because the same deduped card drawing serves every host
/// and only the click knows which surface it came from; the window refuses a face-origin
/// `Jump` at perform time (a face has no document to jump in).
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedBlockAction {
    pub action: CardAction,
    pub from_face: bool,
}

/// One row of a card.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRow {
    /// The cell texts, one per column (or the single text of a heading row).
    pub cells: Vec<String>,
    /// What a click on the text does.
    pub open: Option<CardAction>,
    /// What a click on the checkbox does, for a task row.
    pub toggle: Option<CardAction>,
    /// The checkbox state of a task row.
    pub done: bool,
}

/// What a card shows.
#[derive(Clone, Debug, PartialEq)]
pub struct CardState {
    /// The text alternative (REQ-BLK-13), or "Drawing…" before the first output.
    pub alt: String,
    /// The accessibility role.
    pub role: &'static str,
    /// The removal badge (REQ-BLK-8), if anything was removed.
    pub badge: Option<String>,
    /// A newer drawing is on its way; this one is shown meanwhile (REQ-BLK-3).
    pub refreshing: bool,
    /// Whether any output has arrived.
    pub ready: bool,
    /// The picture: an SVG document. Charts and SVG blocks are their own; a formatted-text block
    /// is its layout drawn as SVG.
    pub picture: Option<String>,
    /// The height the card occupies, in layout units.
    pub height: f32,
    /// Column headings of a query table.
    pub columns: Vec<String>,
    /// The rows of a query, or the entries of a `[TOC]`.
    pub rows: Vec<CardRow>,
}

impl CardState {
    /// The state before any output.
    pub fn placeholder(height: f32) -> CardState {
        CardState {
            alt: "Drawing…".to_string(),
            role: "img",
            badge: None,
            refreshing: false,
            ready: false,
            picture: None,
            height,
            columns: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// The state that shows `output`, drawn `width` layout units wide. The card is as tall as what it shows
    /// (D109); `reserved` is the height it held before its output came, and is kept only for a card that shows
    /// nothing more than that.
    pub fn of(output: &BlockOutput, refreshing: bool, width: u32, reserved: f32) -> CardState {
        CardState::of_themed(
            output,
            refreshing,
            width,
            reserved,
            &BlockColors::builtin("light").page_theme(),
        )
    }

    /// [`CardState::of`] with the page colors an HTML block is laid out in.
    pub fn of_themed(
        output: &BlockOutput,
        refreshing: bool,
        width: u32,
        reserved: f32,
        page: &Theme,
    ) -> CardState {
        let mut st = CardState {
            alt: output.alt(),
            role: output.role(),
            badge: output.badge(),
            refreshing,
            ready: true,
            picture: None,
            height: reserved,
            columns: Vec::new(),
            rows: Vec::new(),
        };
        let mut picture_size: Option<(f32, f32)> = None;
        match output {
            BlockOutput::Chart(c) => {
                st.picture = Some(c.svg.clone());
                picture_size = Some((c.width as f32, c.height as f32));
            }
            BlockOutput::Svg { svg, .. } => {
                picture_size = svg_size(svg);
                st.picture = Some(svg.clone());
            }
            BlockOutput::Html(h) => {
                let svg = layout_html(h, width as f32, page).svg();
                picture_size = svg_size(&svg);
                st.picture = Some(svg);
            }
            BlockOutput::Query(q) => {
                st.columns = q.result.columns.clone();
                // A count is one number, which the text alternative already says ("Count: 9"): a header line over
                // nothing says nothing more.
                if matches!(q.result.view, ViewKind::Count) {
                    st.columns.clear();
                }
                // The lines the card may show. Above the rows it draws its text alternative and the header; after
                // them, one line says that rows were left out, and the alternative then grows by a sentence.
                let alt_lines = text_lines(&st.alt, width) + 1;
                let budget = max_lines()
                    .saturating_sub(usize::from(!st.columns.is_empty()))
                    .saturating_sub(alt_lines)
                    .saturating_sub(1);
                let mut used = 0usize;
                let mut shown = 0usize;
                'groups: for group in &q.result.groups {
                    if let Some(title) = &group.title {
                        if used >= budget {
                            break 'groups;
                        }
                        used += 1;
                        st.rows.push(CardRow {
                            cells: vec![title.clone()],
                            open: None,
                            toggle: None,
                            done: false,
                        });
                    }
                    for row in &group.rows {
                        if used >= budget {
                            break 'groups;
                        }
                        used += 1;
                        shown += 1;
                        st.rows.push(row_of(q.result.view, row));
                    }
                }
                // Rows the result holds, not its `total`: a count view's total is the count, and it has no rows.
                let available: usize = q.result.groups.iter().map(|g| g.rows.len()).sum();
                if available == 0 && !matches!(q.result.view, ViewKind::Count) {
                    // An empty result says so in the result's own words (`empty:` or "No results.").
                    st.rows.push(CardRow {
                        cells: vec![q.result.empty_text.clone()],
                        open: None,
                        toggle: None,
                        done: false,
                    });
                }
                if available > shown {
                    let left = available - shown;
                    st.alt = format!(
                        "{} Showing {shown} of {available} rows; the rest is cut to fit the block.",
                        st.alt
                    );
                    st.rows.push(CardRow {
                        cells: vec![format!("… and {left} more")],
                        open: None,
                        toggle: None,
                        done: false,
                    });
                }
            }
            BlockOutput::Error(_) => {}
        }
        // The card is as tall as what it shows: a picture in proportion, or its text alternative (drawn above the
        // rows of a query, which the `BlockCard` shows too), the header line and the rows.
        let body = if st.picture.is_some() {
            picture_height(width, picture_size)
        } else {
            (text_lines(&st.alt, width) + usize::from(!st.columns.is_empty()) + st.rows.len())
                as f32
                * ROW_HEIGHT
        };
        st.height =
            (CARD_PAD + body + extra_height(st.badge.is_some(), refreshing)).min(MAX_CARD_HEIGHT);
        st
    }
}

/// The colors pictures are drawn with: the light paper of the printed page.
/// The text of one cell.
pub fn cell_text(cell: &Cell) -> String {
    match cell {
        Cell::Empty => String::new(),
        Cell::Text(s) | Cell::Date(s) => s.clone(),
        Cell::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        Cell::Bool(b) => if *b { "yes" } else { "no" }.to_string(),
        Cell::List(items) => items.join(", "),
        Cell::Link { text, .. } => text.clone(),
    }
}

/// A query row as a card row. A task row of a tasks view has a checkbox.
fn row_of(view: ViewKind, row: &ResultRow) -> CardRow {
    let cells: Vec<String> = row.cells.iter().map(cell_text).collect();
    let open = row.target.clone().map(CardAction::Open);
    let (toggle, done) = match (&row.target, view) {
        (Some(RowTarget::Task(task)), ViewKind::Tasks) => {
            let done = task.task.status == 'x' || task.task.status == 'X';
            (Some(CardAction::Toggle(Box::new((**task).clone()))), done)
        }
        _ => (None, false),
    };
    CardRow {
        cells,
        open,
        toggle,
        done,
    }
}

/// A stable identity for a block: kind, source and width bucket.
pub fn card_id(kind: &str, source: &str, width: u32) -> String {
    format!(
        "{:016x}",
        content_hash(&format!("{kind}\u{0}{source}\u{0}{}", width_bucket(width)))
    )
}

/// Make a task toggle on the bytes of its note, by the verified edit of REQ-TASK-6: only the line
/// that was drawn is changed, and only if it still reads the same. Returns the new bytes.
pub fn toggle_task_bytes(bytes: &[u8], task: &IndexedTask, today: Date) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the note is not UTF-8, so the task was not changed".to_string())?;
    let edit = verified_toggle(
        text,
        task.line,
        line_hash(&task.text),
        today,
        &ToggleOptions::default(),
    )
    .map_err(|_| {
        "the task line changed since the block was drawn; refresh the block and try again"
            .to_string()
    })?;
    let mut out = String::with_capacity(text.len() + edit.text.len());
    out.push_str(&text[..edit.range.start]);
    out.push_str(&edit.text);
    out.push_str(&text[edit.range.end..]);
    Ok(out.into_bytes())
}

/// A block asked for by the editor and not yet drawn, or a `[TOC]` card.
#[derive(Clone, Debug, PartialEq)]
pub struct CardRequest {
    /// The card's identity.
    pub id: String,
    /// The cache key of the drawing.
    pub key: BlockKey,
    /// The kind, `toc` for the outline.
    pub kind: String,
    /// The source between the fences (for the outline, its key).
    pub source: String,
    /// The width asked for, in layout units.
    pub width: u32,
    /// The height the card reserves.
    pub height: f32,
    /// For an inline `base` block: the containing note path, used as `this` and in the cache key.
    pub this_path: Option<String>,
}

struct Card {
    request: CardRequest,
    state: CardState,
    /// The frame this card was last asked for in (see [`BlockViews::next_frame`]).
    seen: u64,
}

/// The block views of one open note.
pub struct BlockViews {
    renderer: BlockRenderer,
    theme_id: String,
    queue: Vec<CardRequest>,
    cards: HashMap<String, Card>,
    outline: Vec<TocEntry>,
    actions: Rc<RefCell<Vec<QueuedBlockAction>>>,
    /// Rows a query block shows when it gives no `limit` (REQ-QRY-7). Set from the settings by `configure`.
    query_limit: usize,
    /// The index rows queries read, copied from the session's index (REQ-QRY-12); none until the window supplies them.
    data: Option<Arc<MemoryData>>,
    /// The vault file snapshot inline `base` blocks and base embeds evaluate against.
    base_data: Option<Arc<BaseMemoryData>>,
    /// The default `this` path for an inline base block requested without a per-editor path (tests
    /// and single-note callers); the window passes each editor's note path explicitly.
    this_path: Option<String>,
    /// The index version and the day the query cards were last started for, so a change of either draws them again.
    query_stamp: Option<(u64, i32, u8, u8)>,
    /// The base snapshot version and the day the base cards were last started for.
    base_stamp: Option<(u64, bool, i32, u8, u8)>,
    /// A card's state changed outside a finished drawing (a query went stale); `pump` reports it.
    dirty: bool,
    /// When the index copy is made again: 250 ms after the last change of the index, and when the day changes (REQ-QRY-9).
    plan: RefreshPlan,
    /// The index version last reported by the window.
    seen_version: Option<u64>,
    /// The colors blocks are drawn in; the window's own once it has given them.
    colors: BlockColors,
    /// The width the editor really has, from the last request that was not a probe (see [`BlockViews::layout_width`]).
    real_width: Option<u32>,
    /// The frame that request came in.
    real_width_frame: u64,
    /// The frame being drawn; the window moves it on once for every frame. Used to say which cards the last frame
    /// asked for, not to drop any: the editor may reuse a layout and not ask for a visible block in a frame.
    epoch: u64,
}

impl BlockViews {
    /// Views that draw with `timeout` (`blocks.timeout_ms`) and remember `capacity` drawings.
    /// Apply the block settings (REQ-BLK-3, REQ-QRY-7): the drawing timeout and the default row limit.
    pub fn configure(&mut self, timeout: Duration, query_limit: usize) {
        self.renderer.set_timeout(timeout);
        self.query_limit = query_limit;
    }

    pub fn new(theme_id: &str, timeout: Duration, capacity: usize) -> BlockViews {
        BlockViews {
            query_limit: regolith_markdown_blocks::query::DEFAULT_LIMIT,
            renderer: BlockRenderer::new(timeout, capacity),
            theme_id: theme_id.to_string(),
            queue: Vec::new(),
            cards: HashMap::new(),
            outline: Vec::new(),
            actions: Rc::new(RefCell::new(Vec::new())),
            data: None,
            base_data: None,
            this_path: None,
            query_stamp: None,
            base_stamp: None,
            dirty: false,
            plan: RefreshPlan::new(query_clock(unix_now()).today),
            seen_version: None,
            colors: BlockColors::builtin(theme_id),
            real_width: None,
            real_width_frame: 0,
            epoch: 0,
        }
    }

    /// The width to draw a block at. The editor asks in several passes of one frame: at 1 (the least a line can be given),
    /// at [`DEFAULT_LAYOUT_WIDTH`] (when it has no width), and at the width it really has. The first two only measure
    /// the editor; a card and a drawing made for them are never seen (the 0.3.29 log lists every block three times). Once
    /// a real width is known they get it. If for [`REAL_WIDTH_FRAMES`] frames the editor asks only at the default, the
    /// editor really is that wide.
    fn layout_width(&mut self, width: u32) -> u32 {
        if width > 1 && width != DEFAULT_LAYOUT_WIDTH {
            self.real_width = Some(width);
            self.real_width_frame = self.epoch;
            return width;
        }
        if self.epoch.saturating_sub(self.real_width_frame) > REAL_WIDTH_FRAMES {
            self.real_width = None;
        }
        self.real_width.unwrap_or(DEFAULT_LAYOUT_WIDTH)
    }

    /// The cache key of a block drawn now. A query also depends on the index version and on today's date, so its
    /// drawing is made again when either changes (REQ-BLK-3). An inline base block additionally keys the
    /// containing note path (`this`) and the base snapshot version.
    fn key_for(
        &self,
        kind: &str,
        source: &str,
        width: u32,
        now: i64,
        this_path: Option<&str>,
    ) -> BlockKey {
        let key_source = if kind == BASE_KIND {
            base_context_key(this_path, source)
        } else {
            source.to_string()
        };
        let key = BlockKey::new(kind, &key_source, &self.theme_id, width);
        if kind == QUERY_KIND {
            let today = query_clock(now).today;
            return key.with_query(self.data.as_ref().map_or(0, |d| d.version()), today);
        }
        if kind == BASE_KIND {
            let today = query_clock(now).today;
            let version = self.base_data.as_ref().map_or(0, |d| d.version());
            return key.with_query(version, today);
        }
        key
    }

    /// Start drawing a block on a worker thread. A query reads the index copy held now; a base
    /// block reads the base snapshot and evaluates with the containing note as `this`.
    fn submit(
        &mut self,
        kind: &str,
        source: &str,
        width: u32,
        key: BlockKey,
        now: i64,
        this_path: Option<&str>,
    ) {
        let query_limit = self.query_limit;
        let data = self.data.clone();
        let base_data = self.base_data.clone();
        let base_this = this_path.map(str::to_string);
        let chart = self.colors.chart_theme();
        let diagram = self.colors.page_theme();
        let (kind_owned, source_owned) = (kind.to_string(), source.to_string());
        self.renderer
            .want(key, kind, source, move |cancel: &AtomicBool| {
                if kind_owned == "mermaid" {
                    // The cancel flag cannot stop this closure: the blocks timeout reports an
                    // error card when it expires, but a layout already running keeps its worker
                    // thread until it finishes. What bounds that work is the source-size caps in
                    // `MermaidBackend::render_mermaid`, checked before layout starts; the timeout
                    // bounds only how long the caller waits for the result.
                    let _ = cancel;
                    return mermaid_output(&source_owned, &diagram);
                }
                #[cfg(feature = "window")]
                if kind_owned == "excalidraw" || kind_owned == "drawio" {
                    let _ = cancel;
                    return diagram_fence_output(&kind_owned, &source_owned);
                }
                if kind_owned == BASE_KIND {
                    let _ = cancel;
                    return base_block_output(
                        &source_owned,
                        base_data.as_deref(),
                        base_this.as_deref(),
                        now.saturating_mul(1000),
                    );
                }
                let ctx = RenderContext {
                    query_limit_default: query_limit,
                    theme: &chart,
                    width,
                    data: data.as_deref().map(|d| d as &dyn QueryData),
                    clock: query_clock(now),
                    budget: Budget::scan_only(10_000),
                    cancel,
                };
                render_block(&kind_owned, &source_owned, &ctx)
            });
    }

    /// Draw blocks in the window's colors. Set once, before the first block is asked for: a drawing is cached by theme id,
    /// not by color, so a change of colors under the same id would not draw cards again.
    pub fn set_colors(&mut self, colors: BlockColors) {
        self.colors = colors;
    }

    /// Switches the theme blocks are drawn in (REQ-SET-2, D111). When the theme changes, every card is dropped: the
    /// editor asks for each visible block again on its next layout, and the block is drawn in the new colors. The
    /// renderer's cache keeps the old drawings under their old keys, so switching back is at once.
    pub fn set_theme(&mut self, theme_id: &str, colors: BlockColors) {
        if self.theme_id != theme_id {
            self.theme_id = theme_id.to_string();
            self.cards.clear();
            self.queue.clear();
            self.dirty = true;
        }
        self.colors = colors;
    }

    /// Forget every card while the theme stays (0.5.4): a new text size or thickness makes the window drop its views.
    /// A card kept here would count as known, get no new view, and leave its block as source text.
    pub fn drop_cards(&mut self) {
        self.cards.clear();
        self.queue.clear();
        self.dirty = true;
    }

    /// Give queries a copy of the index rows. Cards already drawn keep what they show until
    /// [`BlockViews::sync_queries`] draws them again.
    pub fn set_data(&mut self, data: Option<Arc<MemoryData>>) {
        self.data = data;
    }

    /// Give inline `base` blocks a copy of the vault snapshot. Cards already drawn keep what they
    /// show until [`BlockViews::sync_bases`] (or [`BlockViews::sync_queries`]) draws them again.
    pub fn set_base_data(&mut self, data: Option<Arc<BaseMemoryData>>) {
        self.base_data = data;
    }

    /// The default `this` path for inline base blocks asked for through [`BlockViews::request`].
    pub fn set_this_path(&mut self, path: Option<String>) {
        self.this_path = path;
    }

    /// The version of the base snapshot inline blocks read, or `None` when there is none yet.
    pub fn base_data_version(&self) -> Option<u64> {
        self.base_data.as_ref().map(|d| d.version())
    }

    /// The window reports the index version on every tick. Returns whether blocks need a fresh copy of the index now
    /// (REQ-QRY-9): at once when there is no copy yet, then 250 ms after the last change of the version and when the day
    /// changes, and each of those once. `now_ms` is a steady clock in milliseconds.
    pub fn index_due(&mut self, version: u64, now_ms: u64) -> bool {
        if (self.wants_query_data() && self.data.is_none())
            || (self.wants_base_data() && self.base_data.is_none())
            || (!self.wants_data() && self.data.is_none())
        {
            self.seen_version = Some(version);
            return true;
        }
        if self.seen_version != Some(version) {
            self.seen_version = Some(version);
            self.plan.index_changed(now_ms);
        }
        let today = query_clock(unix_now()).today;
        self.plan.poll(now_ms, today)
    }

    /// The version of the index copy queries read, or `None` when there is none yet.
    /// The rows and the row limit that query blocks read now.
    pub fn query_source(&self) -> Option<(Arc<MemoryData>, usize)> {
        self.data.clone().map(|data| (data, self.query_limit))
    }

    pub fn data_version(&self) -> Option<u64> {
        self.data.as_ref().map(|d| d.version())
    }

    /// Whether any query card is on the page or asked for.
    pub fn wants_query_data(&self) -> bool {
        self.queue.iter().any(|r| r.kind == QUERY_KIND)
            || self.cards.values().any(|c| c.request.kind == QUERY_KIND)
    }

    /// Whether any inline `base` block is on the page or asked for.
    pub fn wants_base_data(&self) -> bool {
        self.queue.iter().any(|r| r.kind == BASE_KIND)
            || self.cards.values().any(|c| c.request.kind == BASE_KIND)
    }

    /// Whether any card on the page or asked for reads the vault snapshot.
    pub fn wants_data(&self) -> bool {
        self.wants_query_data() || self.wants_base_data()
    }

    /// Draw every base card again when the base snapshot or the date is not the one they were drawn
    /// for. Each keeps its old rows marked refreshing until the new ones arrive.
    pub fn sync_bases(&mut self) {
        let now = unix_now();
        let today = query_clock(now).today;
        let version = self.base_data.as_ref().map_or(0, |d| d.version());
        let present = self.base_data.is_some();
        let stamp = (version, present, today.year, today.month, today.day);
        if self.base_stamp == Some(stamp) {
            return;
        }
        self.base_stamp = Some(stamp);
        let ids: Vec<String> = self
            .cards
            .iter()
            .filter(|(_, c)| c.request.kind == BASE_KIND)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(card) = self.cards.get(&id) else {
                continue;
            };
            let (source, width, this_path) = (
                card.request.source.clone(),
                card.request.width,
                card.request.this_path.clone(),
            );
            let key = self.key_for(BASE_KIND, &source, width, now, this_path.as_deref());
            if let Some(card) = self.cards.get_mut(&id) {
                card.request.key = key.clone();
            }
            self.submit(BASE_KIND, &source, width, key, now, this_path.as_deref());
            self.dirty = true;
        }
    }

    /// Draw every query card again when the index copy or the date is not the one they were drawn for. Each card
    /// keeps its old rows, marked as refreshing, until the new ones arrive. Cheap when nothing changed.
    /// Also refreshes inline base cards through [`BlockViews::sync_bases`].
    pub fn sync_queries(&mut self) {
        self.sync_bases();
        let now = unix_now();
        let today = query_clock(now).today;
        let version = self.data.as_ref().map_or(0, |d| d.version());
        let stamp = (version, today.year, today.month, today.day);
        if self.query_stamp == Some(stamp) {
            return;
        }
        self.query_stamp = Some(stamp);
        let ids: Vec<String> = self
            .cards
            .iter()
            .filter(|(_, c)| c.request.kind == QUERY_KIND)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let Some(card) = self.cards.get(&id) else {
                continue;
            };
            let (kind, source, width) = (
                card.request.kind.clone(),
                card.request.source.clone(),
                card.request.width,
            );
            let key = self.key_for(&kind, &source, width, now, None);
            if let Some(card) = self.cards.get_mut(&id) {
                card.request.key = key.clone();
            }
            self.submit(&kind, &source, width, key, now, None);
            self.dirty = true;
        }
    }

    /// Start a frame. The window calls this once every time it draws; a card the editor asks for in the frame is
    /// `seen` in it.
    pub fn next_frame(&mut self) {
        self.epoch += 1;
    }

    /// How many cards the last frame asked for, and how many of them have their output.
    pub fn card_counts(&self) -> (usize, usize) {
        let now = self.cards.values().filter(|c| c.seen == self.epoch);
        (now.clone().count(), now.filter(|c| c.state.ready).count())
    }

    /// The cards the last frame asked for, as `kind@width`, sorted: what a page holds, for the log.
    pub fn card_list(&self) -> Vec<String> {
        let mut list: Vec<String> = self
            .cards
            .values()
            .filter(|c| c.seen == self.epoch)
            .map(|c| format!("{}@{}", c.request.kind, c.request.width))
            .collect();
        list.sort();
        list
    }

    /// The queue of clicks, shared with the window, which performs them.
    pub fn actions(&self) -> Rc<RefCell<Vec<QueuedBlockAction>>> {
        Rc::clone(&self.actions)
    }

    /// The headings of the open note, for the `[TOC]` card. A card is redrawn when they change.
    pub fn set_outline(&mut self, entries: Vec<TocEntry>) {
        self.outline = entries;
    }

    /// The editor asks for a fenced block or a `[TOC]`. Returns the card's id, or `None` for a kind
    /// that is not drawn in place. A card already asked for is not queued twice.
    pub fn request(&mut self, kind: &str, source: &str, width: u32) -> Option<String> {
        let this_path = if kind == BASE_KIND {
            self.this_path.clone()
        } else {
            None
        };
        self.request_with_this(kind, source, width, this_path.as_deref())
    }

    /// As [`BlockViews::request`], with the containing note path for an inline `base` block. The
    /// editor providers pass each tab editor's note path here so two notes with the same fence
    /// source do not share a `this` context.
    pub fn request_with_this(
        &mut self,
        kind: &str,
        source: &str,
        width: u32,
        this_path: Option<&str>,
    ) -> Option<String> {
        let (kind_key, source_key, height) = if kind == TOC_KIND {
            (
                TOC_KIND.to_string(),
                toc_key(&self.outline),
                toc_card_height(self.outline.len()),
            )
        } else if is_drawn_kind(kind) {
            (kind.to_string(), source.to_string(), reserved_height(kind))
        } else {
            return None;
        };
        let this = if kind_key == BASE_KIND {
            this_path.map(str::to_string)
        } else {
            None
        };
        let width = self.layout_width(width);
        let id_source = if kind_key == BASE_KIND {
            base_context_key(this.as_deref(), &source_key)
        } else {
            source_key.clone()
        };
        let id = card_id(&kind_key, &id_source, width);
        if let Some(card) = self.cards.get_mut(&id) {
            card.seen = self.epoch;
        }
        let known = self.cards.contains_key(&id) || self.queue.iter().any(|r| r.id == id);
        if !known {
            let key = self.key_for(&kind_key, &source_key, width, unix_now(), this.as_deref());
            self.queue.push(CardRequest {
                id: id.clone(),
                key,
                kind: kind_key,
                source: source_key,
                width,
                height,
                this_path: this,
            });
        }
        Some(id)
    }

    /// Start drawing the queued blocks and return the cards that are new, so the window can create
    /// their views. An outline card is ready at once; the others are drawn off the interface thread.
    pub fn take_new_requests(&mut self) -> Vec<CardRequest> {
        let new = std::mem::take(&mut self.queue);
        for req in &new {
            if req.kind == TOC_KIND {
                let rows: Vec<CardRow> = self
                    .outline
                    .iter()
                    .enumerate()
                    .map(|(i, e)| CardRow {
                        cells: vec![format!(
                            "{}{}",
                            "    ".repeat(toc_depth(&self.outline, i)),
                            e.text
                        )],
                        open: Some(CardAction::Jump(e.offset)),
                        toggle: None,
                        done: false,
                    })
                    .collect();
                let state = CardState {
                    alt: format!("Table of contents, {} headings", self.outline.len()),
                    role: "list",
                    badge: None,
                    refreshing: false,
                    ready: true,
                    picture: None,
                    height: req.height,
                    columns: Vec::new(),
                    rows,
                };
                self.cards.insert(
                    req.id.clone(),
                    Card {
                        request: req.clone(),
                        state,
                        seen: self.epoch,
                    },
                );
                continue;
            }
            // The index copy may have changed since the request was made: the drawing is keyed by the one it reads.
            let now = unix_now();
            let key = self.key_for(
                &req.kind,
                &req.source,
                req.width,
                now,
                req.this_path.as_deref(),
            );
            self.cards.insert(
                req.id.clone(),
                Card {
                    request: CardRequest {
                        key: key.clone(),
                        ..req.clone()
                    },
                    state: CardState::placeholder(req.height),
                    seen: self.epoch,
                },
            );
            self.submit(
                &req.kind,
                &req.source,
                req.width,
                key,
                now,
                req.this_path.as_deref(),
            );
        }
        new
    }

    /// Move finished drawings into their cards. Returns the ids of the cards that changed.
    pub fn pump(&mut self, now: Instant) -> Vec<String> {
        let arrived = self.renderer.pump(now);
        if !arrived && !self.dirty {
            return Vec::new();
        }
        self.dirty = false;
        let ink = self.colors.foreground.clone();
        let page = self.colors.page_theme();
        let renderer = &mut self.renderer;
        let mut changed = Vec::new();
        for (id, card) in self.cards.iter_mut() {
            if card.request.kind == TOC_KIND {
                continue;
            }
            let (width, height) = (card.request.width, card.request.height);
            let mut next = match renderer.display(&card.request.key) {
                Display::Ready(out) => CardState::of_themed(out, false, width, height, &page),
                Display::Refreshing(out) => CardState::of_themed(out, true, width, height, &page),
                Display::Placeholder => continue,
            };
            let is_svg = card.request.kind == "rg-svg";
            if let Some(picture) = next.picture.as_mut() {
                let inked = with_ink(picture, &ink);
                *picture = if is_svg {
                    with_default_fill(&inked, &ink)
                } else {
                    inked
                };
            }
            if next != card.state {
                card.state = next;
                changed.push(id.clone());
            }
        }
        changed.sort();
        changed
    }

    /// What a card shows now.
    pub fn card(&self, id: &str) -> Option<&CardState> {
        self.cards.get(id).map(|c| &c.state)
    }

    /// Drops the cards, and the queued requests, of blocks that no open note draws any more (REQ-BLK-3). A block is
    /// dropped only when its key is in `closed` (the blocks of the note that was closed) and not in `kept` (the blocks
    /// of every note still open), at any width. Returns how many cards were dropped.
    pub fn drop_unused(
        &mut self,
        closed: &HashSet<(String, String)>,
        kept: &HashSet<(String, String)>,
    ) -> usize {
        let unused = |kind: &str, source: &str| {
            let key = block_key(kind, source);
            closed.contains(&key) && !kept.contains(&key)
        };
        let before = self.cards.len();
        self.cards
            .retain(|_, c| !unused(&c.request.kind, &c.request.source));
        self.queue.retain(|r| !unused(&r.kind, &r.source));
        before - self.cards.len()
    }

    /// Requests queued or being drawn.
    pub fn pending(&self) -> usize {
        self.queue.len() + self.renderer.in_flight()
    }

    /// Stop everything being drawn, when the note closes.
    pub fn cancel_all(&mut self) {
        self.renderer.cancel_all();
        self.queue.clear();
    }

    /// Change the timeout for drawings started from now on (`blocks.timeout_ms`).
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.renderer.set_timeout(timeout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(views: &mut BlockViews) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let changed = views.pump(Instant::now());
            if !changed.is_empty() || Instant::now() > deadline {
                return changed;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[cfg(feature = "window")]
    #[test]
    fn a_plain_mermaid_diagram_has_no_removal_badge() {
        let colors = BlockColors::builtin("dark");
        let plain = mermaid_output(
            "flowchart TD\n    A[Start] --> B[End]",
            &colors.page_theme(),
        );
        assert!(matches!(plain, BlockOutput::Svg { .. }));
        assert_eq!(plain.badge(), None);
        // The control: what an author wrote into a drawing and lost is still named.
        let drawing = draw_block(
            "rg-svg",
            r#"<svg viewBox="0 0 9 9"><rect width="9" height="9" onclick="x()"/></svg>"#,
            600,
            None,
        )
        .expect("a drawn kind");
        assert!(drawing.badge().is_some());
    }

    #[test]
    fn only_the_drawn_kinds_get_cards_and_each_block_is_asked_for_once() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        assert!(v.request("mermaid", "graph TD", 600).is_some());
        assert_eq!(v.request("python", "x = 1", 600), None);
        let a = v.request("rg-chart", "type: bar", 600).expect("drawn kind");
        let b = v
            .request("rg-chart", "type: bar", 601)
            .expect("same width bucket");
        assert_eq!(a, b);
        let pending = 2; // the mermaid fence above is also queued
        assert_eq!(v.pending(), pending);
        let c = v
            .request("rg-chart", "type: bar", 1200)
            .expect("another width");
        assert_ne!(a, c);
        assert_eq!(v.take_new_requests().len(), pending + 1);
    }

    #[test]
    fn a_html_card_has_a_picture_its_badge_and_its_role() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        let id = v
            .request("rg-html", "<p>Hi</p><script>alert(1)</script>", 400)
            .expect("drawn");
        v.take_new_requests();
        assert_eq!(v.card(&id).map(|c| c.ready), Some(false));
        assert_eq!(wait(&mut v), vec![id.clone()]);
        let card = v.card(&id).expect("card");
        assert_eq!(card.role, "document");
        assert!(
            card.picture
                .as_deref()
                .is_some_and(|s| s.starts_with("<svg"))
        );
        assert!(
            card.badge
                .as_deref()
                .is_some_and(|b| b.starts_with("Removed"))
        );
    }

    #[test]
    fn a_chart_card_is_its_svg_picture() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        let src = regolith_markdown_blocks::starter("rg-chart").expect("starter");
        let id = v.request("rg-chart", src, 600).expect("drawn");
        v.take_new_requests();
        wait(&mut v);
        let card = v.card(&id).expect("card");
        assert!(
            card.picture
                .as_deref()
                .is_some_and(|s| s.starts_with("<svg"))
        );
        // The starter chart has a title, and a title is the text alternative when there is no `alt` (REQ-BLK-13).
        assert_eq!(card.alt, "Notes per month");
    }

    #[test]
    fn the_outline_card_is_ready_at_once_and_each_entry_jumps_to_its_heading() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.set_outline(vec![
            TocEntry {
                level: 1,
                text: "Intro".into(),
                offset: 0,
            },
            TocEntry {
                level: 2,
                text: "Detail".into(),
                offset: 40,
            },
        ]);
        let id = v.request(TOC_KIND, "", 600).expect("toc");
        v.take_new_requests();
        let card = v.card(&id).expect("card");
        assert!(card.ready);
        assert_eq!(card.rows.len(), 2);
        assert_eq!(card.rows[1].open, Some(CardAction::Jump(40)));
        assert_eq!(
            card.rows[1].cells[0], "    Detail",
            "one step of indent per level"
        );
        v.set_outline(vec![TocEntry {
            level: 1,
            text: "Only".into(),
            offset: 0,
        }]);
        assert_ne!(
            v.request(TOC_KIND, "", 600),
            Some(id),
            "a changed outline is a new card"
        );
    }

    #[test]
    fn a_task_toggle_changes_only_its_line_and_refuses_a_line_that_changed() {
        let today = Date {
            year: 2026,
            month: 11,
            day: 2,
        };
        let task = regolith_markdown_tasks::parse_task_line("- [ ] write it").expect("task");
        let indexed = IndexedTask {
            path: "a.md".into(),
            line: 1,
            line_start: 5,
            text: "- [ ] write it".into(),
            task,
        };
        let bytes = b"# A\n- [ ] write it\n- [ ] keep\n";
        let out = toggle_task_bytes(bytes, &indexed, today).expect("toggled");
        let text = String::from_utf8(out).expect("utf8");
        assert!(
            text.contains("- [x] write it") && text.contains("- [ ] keep"),
            "{text}"
        );
        assert_eq!(text.matches('\n').count(), 3, "no line added or removed");
        let changed = b"# A\n- [ ] something else\n";
        assert!(toggle_task_bytes(changed, &indexed, today).is_err());
    }

    #[test]
    fn cancelling_drops_the_queue_and_the_drawings() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.request("rg-svg", "<svg/>", 300);
        v.cancel_all();
        assert_eq!(v.pending(), 0);
        assert!(v.take_new_requests().is_empty());
    }

    #[test]
    fn visible_rows_fit_the_height() {
        assert_eq!(visible_rows(220.0), 6);
        assert_eq!(visible_rows(10.0), 1);
    }

    fn note(path: &str) -> regolith_markdown_blocks::query::NoteRow {
        let name = path.trim_end_matches(".md").to_string();
        regolith_markdown_blocks::query::NoteRow {
            path: path.to_string(),
            name: name.clone(),
            folder: String::new(),
            title: name,
            ext: "md".to_string(),
            modified_secs: 0,
            size: 0,
            tags: Vec::new(),
            aliases: Vec::new(),
            props: Vec::new(),
            links_out: 0,
            links_in: 0,
            orphan: true,
            headings: 0,
            open_tasks: 0,
            unresolved_links: 0,
            words: 0,
        }
    }

    fn index_of(version: u64, paths: &[&str]) -> Arc<MemoryData> {
        Arc::new(MemoryData {
            version,
            notes: paths.iter().map(|p| note(p)).collect(),
            ..MemoryData::default()
        })
    }

    /// Pump until the card is in the state `done` asks for, or fail after ten seconds.
    fn wait_for(views: &mut BlockViews, id: &str, done: impl Fn(&CardState) -> bool) -> CardState {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            views.pump(Instant::now());
            if let Some(card) = views.card(id)
                && done(card)
            {
                return card.clone();
            }
            assert!(
                Instant::now() < deadline,
                "the card never reached the state asked for"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn an_svg_size_comes_from_width_and_height_then_the_viewbox_and_not_from_stroke_width() {
        let own = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40"><path stroke-width="3"/></svg>"#;
        assert_eq!(svg_size(own), Some((120.0, 40.0)));
        assert_eq!(
            svg_size(r#"<svg width="300px" height="150" viewBox="0 0 10 10">"#),
            Some((300.0, 150.0))
        );
        assert_eq!(
            svg_size(r#"<svg stroke-width="9" viewBox="0 0 8 4">"#),
            Some((8.0, 4.0))
        );
        assert_eq!(
            svg_size(r#"<svg width="100%" height="100%" viewBox="0,0,50,25">"#),
            Some((50.0, 25.0))
        );
        assert_eq!(svg_size("<svg></svg>"), None);
        assert_eq!(svg_size("not a picture"), None);
    }

    #[test]
    fn a_picture_keeps_its_proportion_shrinks_to_the_card_and_is_never_enlarged() {
        assert_eq!(picture_height(700, Some((600.0, 300.0))), 300.0);
        assert_eq!(picture_height(316, Some((600.0, 300.0))), 150.0);
        assert_eq!(picture_height(700, Some((600.0, 2.0))), MIN_PICTURE_HEIGHT);
        assert_eq!(
            picture_height(700, Some((10.0, 5000.0))),
            MAX_CARD_HEIGHT - CARD_PAD
        );
        assert_eq!(
            picture_height(700, None),
            reserved_height("rg-svg") - CARD_PAD
        );
    }

    #[test]
    fn text_takes_a_line_for_each_wrapped_stretch_and_at_least_one() {
        assert_eq!(text_lines("", 400), 1);
        assert_eq!(text_lines("short", 400), 1);
        assert_eq!(text_lines(&"x".repeat(120), 400), 3);
        assert_eq!(text_lines("a\n\nb", 400), 3);
        assert_eq!(max_lines(), 13);
    }

    #[test]
    fn a_chart_is_as_tall_as_its_picture_and_drawn_in_ink_that_shows_on_the_dark_page() {
        let mut v = BlockViews::new("dark", Duration::from_secs(30), 16);
        let src = regolith_markdown_blocks::starter("rg-chart").expect("starter");
        let id = v.request("rg-chart", src, 600).expect("drawn");
        v.take_new_requests();
        let card = wait_for(&mut v, &id, |c| c.ready);
        let picture = card.picture.as_deref().expect("a chart is a picture");
        let size = svg_size(picture);
        assert!(size.is_some(), "a chart declares its size");
        assert_eq!(card.height, CARD_PAD + picture_height(600, size));
        assert_eq!(picture_box(&card), picture_height(600, size));
        assert!(
            picture.contains("#e9edf1") && !picture.contains("#1a1a1a"),
            "the dark page needs the crimson theme's light ink, not a light-page palette"
        );
        assert_eq!(chart_theme("dark").foreground, "#e9edf1");
    }

    #[test]
    fn a_query_says_so_without_an_index_then_shows_its_rows_and_follows_the_index() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        let src = "from: notes\nview: table\ncolumns: [name]\n";
        let id = v.request(QUERY_KIND, src, 600).expect("drawn");
        assert!(v.wants_data(), "a query card asks for the index copy");
        v.take_new_requests();
        // No index copy yet: the card is ready and shows a message, not rows.
        let none = wait_for(&mut v, &id, |c| c.ready);
        assert!(none.rows.is_empty());
        assert_eq!(v.data_version(), None);
        // An index of two notes.
        v.set_data(Some(index_of(1, &["a.md", "b.md"])));
        v.sync_queries();
        let two = wait_for(&mut v, &id, |c| c.rows.len() == 2 && !c.refreshing);
        assert_eq!(v.data_version(), Some(1));
        // The index changes: the card follows it and is one row taller.
        v.set_data(Some(index_of(2, &["a.md", "b.md", "c.md"])));
        v.sync_queries();
        let three = wait_for(&mut v, &id, |c| c.rows.len() == 3 && !c.refreshing);
        assert_eq!(three.height - two.height, ROW_HEIGHT);
        // Nothing changed since: no card is drawn again.
        v.sync_queries();
        assert_eq!(v.pending(), 0);
        let (cards, ready) = v.card_counts();
        assert_eq!((cards, ready), (1, 1));
    }

    #[test]
    fn an_empty_query_shows_its_empty_text_and_the_default_without_one() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.set_data(Some(index_of(1, &["a.md"])));
        let custom = v
            .request(
                QUERY_KIND,
                "from: notes\nwhere:\n  name: missing\nempty: Nothing yet\n",
                600,
            )
            .expect("drawn");
        let default = v
            .request(QUERY_KIND, "from: notes\nwhere:\n  name: missing\n", 600)
            .expect("drawn");
        v.take_new_requests();
        let custom = wait_for(&mut v, &custom, |c| c.ready && !c.refreshing);
        assert_eq!(custom.rows.len(), 1);
        assert_eq!(custom.rows[0].cells, vec!["Nothing yet".to_string()]);
        let default = wait_for(&mut v, &default, |c| c.ready && !c.refreshing);
        assert_eq!(default.rows.len(), 1);
        assert_eq!(default.rows[0].cells, vec!["No results.".to_string()]);
    }

    #[test]
    fn a_page_without_queries_wants_no_index_copy() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.request("rg-chart", "type: bar", 600);
        assert!(!v.wants_data());
    }

    #[test]
    fn the_index_copy_is_due_at_once_when_there_is_none_then_250_ms_after_the_last_change() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        assert!(v.index_due(1, 0), "no copy yet: due at once");
        v.set_data(Some(index_of(1, &["a.md"])));
        assert!(!v.index_due(1, 10), "nothing changed");
        assert!(!v.index_due(2, 1_000), "the index changed just now");
        assert!(!v.index_due(2, 1_249));
        assert!(
            v.index_due(2, 1_250),
            "250 ms after the last change (REQ-QRY-9)"
        );
        assert!(!v.index_due(2, 1_300), "once, not on every tick");
    }

    #[test]
    fn a_toc_card_has_a_line_for_its_alternative_and_one_for_each_heading() {
        assert_eq!(toc_card_height(0), 60.0);
        assert_eq!(toc_card_height(4), CARD_PAD + 5.0 * ROW_HEIGHT);
        assert_eq!(toc_card_height(500), MAX_CARD_HEIGHT);
    }

    #[test]
    fn currentcolor_becomes_the_ink_in_attributes_only() {
        let svg = r#"<path stroke="currentcolor" fill="none"/><text>currentcolor</text>"#;
        assert_eq!(
            with_ink(svg, "#1a1a1a"),
            r##"<path stroke="#1a1a1a" fill="none"/><text>currentcolor</text>"##
        );
        assert_eq!(with_ink("<g/>", "#fff"), "<g/>");
    }

    #[test]
    fn a_count_view_has_no_rows_to_cut_and_says_nothing_about_rows_left_out() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.set_data(Some(index_of(1, &["a.md", "b.md", "c.md"])));
        let id = v
            .request(QUERY_KIND, "from: notes\nview: count\n", 600)
            .expect("drawn");
        v.take_new_requests();
        let card = wait_for(&mut v, &id, |c| c.ready && !c.refreshing);
        assert!(
            !card.alt.contains("Showing"),
            "a count is not a list of rows: {}",
            card.alt
        );
        assert!(
            card.rows
                .iter()
                .all(|r| r.cells.iter().all(|c| !c.contains("more"))),
            "no row says that rows were left out"
        );
    }

    #[test]
    fn the_counts_are_of_the_cards_the_last_frame_asked_for() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.request("rg-chart", "type: bar", 600);
        assert_eq!(
            v.card_list(),
            Vec::<String>::new(),
            "a request is not a card yet"
        );
        v.take_new_requests();
        assert_eq!(v.card_list(), vec!["rg-chart@600".to_string()]);
        v.next_frame();
        assert_eq!(v.card_counts().0, 0, "the new frame has not asked for it");
        v.request("rg-chart", "type: bar", 600);
        assert_eq!(v.card_counts().0, 1);
        assert_eq!(v.card_list(), vec!["rg-chart@600".to_string()]);
    }

    #[test]
    fn the_editors_measuring_passes_share_the_card_of_its_real_width() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        let src = "type: bar";
        let real = v.request("rg-chart", src, 712).expect("drawn");
        // The passes of one frame: a width of 1, the default of 600, and the real one.
        assert_eq!(v.request("rg-chart", src, 1), Some(real.clone()));
        assert_eq!(v.request("rg-chart", src, 600), Some(real.clone()));
        v.take_new_requests();
        assert_eq!(v.card_list(), vec!["rg-chart@712".to_string()]);
        assert_eq!(v.pending(), 1, "one drawing, not three");
    }

    #[test]
    fn an_editor_that_only_asks_at_the_default_width_is_that_wide() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        let src = "type: bar";
        let wide = v.request("rg-chart", src, 712).expect("drawn");
        for _ in 0..10 {
            v.next_frame();
        }
        let narrow = v.request("rg-chart", src, 600).expect("drawn");
        assert_ne!(wide, narrow, "after a while the default is the real width");
    }

    fn grid_row(cells: &[&str]) -> CardRow {
        CardRow {
            cells: cells.iter().map(|c| c.to_string()).collect(),
            open: None,
            toggle: None,
            done: false,
        }
    }

    #[test]
    fn a_column_is_as_wide_as_its_longest_cell_within_limits() {
        let columns: Vec<String> = ["name", "folder", "modified"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        let rows = vec![
            grid_row(&["Welcome", "", "2026-11-11 02:47"]),
            grid_row(&["A much longer note name", "notes", "2026-10-01 09:00"]),
            // A group title and the "more" line are one cell and take no part.
            grid_row(&["… and 31 more"]),
        ];
        let widths = column_widths(&columns, &rows);
        assert_eq!(widths.len(), 3);
        assert_eq!(widths[0], 23.0 * CHAR_UNITS + COLUMN_PAD);
        assert_eq!(
            widths[1],
            6.0 * CHAR_UNITS + COLUMN_PAD,
            "the header `folder` is longer than `notes`"
        );
        assert_eq!(widths[2], 16.0 * CHAR_UNITS + COLUMN_PAD);
        // An empty column keeps a place, and a huge cell is held to the limit.
        let narrow = column_widths(&["x".to_string()], &[grid_row(&["", ""])]);
        assert_eq!(narrow, vec![MIN_COLUMN_WIDTH, MIN_COLUMN_WIDTH]);
        let long = "w".repeat(500);
        let huge = column_widths(&[], &[grid_row(&[long.as_str(), "b"])]);
        assert_eq!(huge[0], MAX_COLUMN_WIDTH);
        assert_eq!(column_widths(&[], &[]), Vec::<f32>::new());
    }

    #[test]
    fn a_wide_character_counts_as_two() {
        let widths = column_widths(&[], &[grid_row(&["日本語のノート", "ab"])]);
        assert_eq!(
            widths[0],
            (7.0 * 2.0 * CHAR_UNITS + COLUMN_PAD).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
        );
    }

    #[test]
    fn a_count_view_has_no_header_line() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        v.set_data(Some(index_of(1, &["a.md", "b.md"])));
        let id = v
            .request(QUERY_KIND, "from: notes\nview: count\n", 600)
            .expect("drawn");
        v.take_new_requests();
        let card = wait_for(&mut v, &id, |c| c.ready && !c.refreshing);
        assert!(
            card.columns.is_empty(),
            "the number is in the description: {}",
            card.alt
        );
        assert!(
            card.alt.contains('2'),
            "the description says the count: {}",
            card.alt
        );
    }

    #[test]
    fn block_colors_come_from_the_windows_palette_and_the_builtins_match_the_themes() {
        let c = BlockColors::from_rgb("dark", 0x10_20_30, 0xaa_bb_cc, 0x11_22_33, 0x0a_0b_0c);
        assert_eq!(
            (
                c.foreground.as_str(),
                c.muted.as_str(),
                c.grid.as_str(),
                c.background.as_str()
            ),
            ("#aabbcc", "#112233", "#0a0b0c", "#102030")
        );
        assert_eq!(c.chart_theme().foreground, "#aabbcc");
        assert_eq!(c.chart_theme().grid, "#0a0b0c");
        assert_eq!(c.page_theme().background, "#102030");
        assert_eq!(c.page_theme().id, "dark");
        // D213: the built-in dark colours are the crimson theme.
        assert_eq!(
            BlockColors::builtin("dark").chart_theme().foreground,
            "#e9edf1"
        );
        assert_eq!(BlockColors::builtin("dark").chart_theme().grid, "#8a5a62");
        assert_ne!(
            BlockColors::builtin("light").foreground,
            BlockColors::builtin("dark").foreground
        );
    }

    #[test]
    fn a_dark_window_draws_charts_in_light_ink_and_svg_strokes_in_the_windows_text_color() {
        let mut v = BlockViews::new("dark", Duration::from_secs(30), 16);
        v.set_colors(BlockColors::from_rgb(
            "dark", 0x1e_1e_1e, 0xc5_c8_c6, 0x80_80_80, 0x3a_3a_3a,
        ));
        let chart = regolith_markdown_blocks::starter("rg-chart").expect("starter");
        let chart_id = v.request("rg-chart", chart, 600).expect("drawn");
        let svg_id = v
            .request(
                "rg-svg",
                "<svg viewBox=\"0 0 10 10\"><path d=\"M0 0 L9 9\" stroke=\"currentColor\"/></svg>",
                600,
            )
            .expect("drawn");
        v.take_new_requests();
        let chart_card = wait_for(&mut v, &chart_id, |c| c.ready);
        let picture = chart_card.picture.as_deref().expect("a picture");
        assert!(
            picture.contains("#c5c8c6") && !picture.contains("#1a1a1a"),
            "light ink on the dark page"
        );
        let svg_card = wait_for(&mut v, &svg_id, |c| c.ready);
        let svg = svg_card.picture.as_deref().expect("a picture");
        assert!(
            svg.contains("stroke=\"#c5c8c6\""),
            "currentcolor is the window's text color: {svg}"
        );
        assert!(
            svg.contains("<svg fill=\"#c5c8c6\""),
            "a shape with no fill is not black: {svg}"
        );
    }

    #[test]
    fn a_default_fill_is_added_to_the_root_only_when_it_has_none() {
        assert_eq!(
            with_default_fill(r#"<svg viewBox="0 0 1 1"><circle r="1"/></svg>"#, "#ccc"),
            r##"<svg fill="#ccc" viewBox="0 0 1 1"><circle r="1"/></svg>"##
        );
        // The root already says what the default is, or only a shape inside it has a fill.
        let own = r#"<svg fill="none" viewBox="0 0 1 1"><circle r="1"/></svg>"#;
        assert_eq!(with_default_fill(own, "#ccc"), own);
        assert_eq!(
            with_default_fill(r#"<svg><circle fill="red" r="1"/></svg>"#, "#ccc"),
            r##"<svg fill="#ccc"><circle fill="red" r="1"/></svg>"##
        );
        // `fill-rule` and `stroke-fill` are not a fill.
        assert_eq!(
            with_default_fill(r#"<svg fill-rule="evenodd" stroke-fill="x"></svg>"#, "#ccc"),
            r##"<svg fill="#ccc" fill-rule="evenodd" stroke-fill="x"></svg>"##
        );
        assert_eq!(with_default_fill("not an svg", "#ccc"), "not an svg");
        assert_eq!(with_default_fill("<svg", "#ccc"), "<svg");
    }
}
