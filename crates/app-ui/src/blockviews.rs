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
//! Everything here is headless and testable. Written, not compiled (D54).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use regolith_markdown_blocks::chart::ChartTheme;
use regolith_markdown_blocks::query::{Budget, Cell, Clock, ResultRow, RowTarget, ViewKind};
use regolith_markdown_blocks::{
    BlockKey, BlockOutput, BlockRenderer, Display, RenderContext, TocEntry, content_hash,
    layout_html, render_block, toc_depth, toc_height, toc_key, width_bucket,
};
use regolith_markdown_render_diagrams::Theme;
use regolith_markdown_tasks::{
    Date, IndexedTask, ToggleOptions, Weekday, line_hash, verified_toggle,
};

/// The kinds the editor draws in place (D64). `mermaid` is drawn by the diagram service.
pub const DRAWN_KINDS: [&str; 4] = ["rg-chart", "rg-svg", "rg-html", "rg-query"];

/// The kind of the `[TOC]` widget. It is not a fence; the editor asks for it with this kind.
pub const TOC_KIND: &str = "toc";

/// Height of one query row, in layout units.
pub const ROW_HEIGHT: f32 = 22.0;

/// Whether a fence of this kind is drawn by [`BlockViews`].
pub fn is_drawn_kind(kind: &str) -> bool {
    DRAWN_KINDS.contains(&kind)
}

/// The height a card reserves while its output is unknown, in layout units.
pub fn reserved_height(kind: &str) -> f32 {
    match kind {
        "rg-chart" => 240.0,
        "rg-svg" => 200.0,
        "rg-html" => 160.0,
        "rg-query" => 220.0,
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

    /// The state that shows `output`, drawn `width` layout units wide in a card of `height`.
    pub fn of(output: &BlockOutput, refreshing: bool, width: u32, height: f32) -> CardState {
        let mut st = CardState {
            alt: output.alt(),
            role: output.role(),
            badge: output.badge(),
            refreshing,
            ready: true,
            picture: None,
            height,
            columns: Vec::new(),
            rows: Vec::new(),
        };
        match output {
            BlockOutput::Chart(c) => st.picture = Some(c.svg.clone()),
            BlockOutput::Svg { svg, .. } => st.picture = Some(svg.clone()),
            BlockOutput::Html(h) => {
                st.picture = Some(layout_html(h, width as f32, &page_theme()).svg());
            }
            BlockOutput::Query(q) => {
                st.columns = q.result.columns.clone();
                let visible = visible_rows(height);
                let mut shown = 0usize;
                'groups: for group in &q.result.groups {
                    if let Some(title) = &group.title {
                        st.rows.push(CardRow {
                            cells: vec![title.clone()],
                            open: None,
                            toggle: None,
                            done: false,
                        });
                    }
                    for row in &group.rows {
                        if shown == visible {
                            break 'groups;
                        }
                        shown += 1;
                        st.rows.push(row_of(q.result.view, row));
                    }
                }
                if q.result.total > shown {
                    st.alt = format!(
                        "{} Showing {shown} of {} rows; the rest is cut to fit the block.",
                        st.alt, q.result.total
                    );
                }
            }
            BlockOutput::Error(_) => {}
        }
        st
    }
}

/// The colors pictures are drawn with: the light paper of the printed page.
fn page_theme() -> Theme {
    Theme {
        id: "light".to_string(),
        foreground: "#1a1a1a".to_string(),
        background: "#ffffff".to_string(),
    }
}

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
}

struct Card {
    request: CardRequest,
    state: CardState,
}

/// The block views of one open note.
pub struct BlockViews {
    renderer: BlockRenderer,
    theme_id: String,
    queue: Vec<CardRequest>,
    cards: HashMap<String, Card>,
    outline: Vec<TocEntry>,
    actions: Rc<RefCell<Vec<CardAction>>>,
    /// Rows a query block shows when it gives no `limit` (REQ-QRY-7). Set from the settings by `configure`.
    query_limit: usize,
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
        }
    }

    /// The queue of clicks, shared with the window, which performs them.
    pub fn actions(&self) -> Rc<RefCell<Vec<CardAction>>> {
        Rc::clone(&self.actions)
    }

    /// The headings of the open note, for the `[TOC]` card. A card is redrawn when they change.
    pub fn set_outline(&mut self, entries: Vec<TocEntry>) {
        self.outline = entries;
    }

    /// The editor asks for a fenced block or a `[TOC]`. Returns the card's id, or `None` for a kind
    /// that is not drawn in place. A card already asked for is not queued twice.
    pub fn request(&mut self, kind: &str, source: &str, width: u32) -> Option<String> {
        let (kind_key, source_key, height) = if kind == TOC_KIND {
            (
                TOC_KIND.to_string(),
                toc_key(&self.outline),
                toc_height(self.outline.len()),
            )
        } else if is_drawn_kind(kind) {
            (kind.to_string(), source.to_string(), reserved_height(kind))
        } else {
            return None;
        };
        let id = card_id(&kind_key, &source_key, width);
        let known = self.cards.contains_key(&id) || self.queue.iter().any(|r| r.id == id);
        if !known {
            let key = BlockKey::new(&kind_key, &source_key, &self.theme_id, width);
            self.queue.push(CardRequest {
                id: id.clone(),
                key,
                kind: kind_key,
                source: source_key,
                width,
                height,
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
                    },
                );
                continue;
            }
            self.cards.insert(
                req.id.clone(),
                Card {
                    request: req.clone(),
                    state: CardState::placeholder(req.height),
                },
            );
            let (kind, source, width) = (req.kind.clone(), req.source.clone(), req.width);
            let key = req.key.clone();
            let query_limit = self.query_limit;
            self.renderer
                .want(key, &req.kind, &req.source, move |cancel: &AtomicBool| {
                    let theme = ChartTheme::default();
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    // Queries read the index the window supplies; until it is connected they report that.
                    let ctx = RenderContext {
                        query_limit_default: query_limit,
                        theme: &theme,
                        width,
                        data: None,
                        clock: Clock::from_unix(now, 0, Weekday::Monday),
                        budget: Budget::scan_only(10_000),
                        cancel,
                    };
                    render_block(&kind, &source, &ctx)
                });
        }
        new
    }

    /// Move finished drawings into their cards. Returns the ids of the cards that changed.
    pub fn pump(&mut self, now: Instant) -> Vec<String> {
        if !self.renderer.pump(now) {
            return Vec::new();
        }
        let renderer = &mut self.renderer;
        let mut changed = Vec::new();
        for (id, card) in self.cards.iter_mut() {
            if card.request.kind == TOC_KIND {
                continue;
            }
            let (width, height) = (card.request.width, card.request.height);
            let next = match renderer.display(&card.request.key) {
                Display::Ready(out) => CardState::of(out, false, width, height),
                Display::Refreshing(out) => CardState::of(out, true, width, height),
                Display::Placeholder => continue,
            };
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

    #[test]
    fn only_the_drawn_kinds_get_cards_and_each_block_is_asked_for_once() {
        let mut v = BlockViews::new("light", Duration::from_secs(30), 16);
        assert_eq!(v.request("mermaid", "graph TD", 600), None);
        assert_eq!(v.request("python", "x = 1", 600), None);
        let a = v.request("rg-chart", "type: bar", 600).expect("drawn kind");
        let b = v
            .request("rg-chart", "type: bar", 601)
            .expect("same width bucket");
        assert_eq!(a, b);
        assert_eq!(v.pending(), 1);
        let c = v
            .request("rg-chart", "type: bar", 1200)
            .expect("another width");
        assert_ne!(a, c);
        assert_eq!(v.take_new_requests().len(), 2);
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
        assert_eq!(visible_rows(220.0), 8);
        assert_eq!(visible_rows(10.0), 1);
    }
}
