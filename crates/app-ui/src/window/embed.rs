//! The `.canvas` embed (C5a, ticket §10/Q8): a standalone `![[Board.canvas]]` line in a note
//! draws a live, read-only miniature of the board in the space the line occupies.
//!
//! The engine seam (`EditorState::set_embed_provider`, editor-engine `lib.rs:1744`): the
//! provider is handed the embed line's inner text (`Board.canvas|480`) and returns the host
//! view plus the height to reserve, or `None` for the clickable chip fallback. The engine
//! calls it twice per frame per embed — once while shaping lines (height only, the view is
//! discarded) and once to place the overlay — and never while the caret is on the line, so
//! the raw line returns on caret with no work here. It receives no width and no `cx`, so a
//! view cannot be created inside it: following the block-card precedent (`BlockCard` in
//! `state.rs`, created by `tick_blocks` in `window.rs`), the provider records a request and
//! returns the cached view once `tick_canvas_embeds` has built it; until then the line
//! shows the engine's chip for a frame or two and settles.
//!
//! Sizing (settled here, ticket §10): the embed box is the given width or the note column,
//! by the given height or 320 px (`|480` is the width only, `|300x200` is both). The whole
//! board is fitted inside the box preserving aspect and centred — unlike the full tab's
//! fit-on-open (`CanvasViewport::fit_bbox`, capped at 100 % by D2), a miniature's job is to
//! fit the whole board into the given box, so the scale is uncapped in both directions.
//! Only cards intersecting the embed rectangle are drawn (viewport-lazy, ticket §14).
//!
//! Depth: the provider installed in a tab editor runs at depth 0, in a canvas card editor
//! or card face at depth 1 (the board is already one level deep). Miniature cards are drawn
//! as plain labels — no face editors are created inside a miniature in this slice — so no
//! production path nests past depth 1 today; the cap of 3 is enforced in the tick's plan
//! (`depth_allows`) as the backstop for any future nesting (C5b faces), which then shows
//! the placeholder instead of recursing.
//!
//! Read-only: the miniature carries no press handlers and no editing path. Presses over it
//! are inert here (the engine's overlay occludes them from the text layer); pan/zoom inside
//! the rectangle and double-click-a-card are C5b, deliberately not built.

use super::*;

use regolith_markdown_diagram_view::canvas::{CanvasDoc, CanvasNode, CanvasRect};

/// The deepest host depth whose embeds still draw a miniature (C5 sitting, 2026-12-11): a
/// provider at depth 3 or more answers with the placeholder, never a nested board.
pub(super) const MAX_EMBED_DEPTH: u32 = 3;

/// The height reserved for an embed that names none (ticket §10/Q8).
pub(super) const DEFAULT_EMBED_HEIGHT: f32 = 320.0;

/// The most height an embed may reserve, whatever `|300x99999` asks for: a guard against a
/// pathological layout, not a design number.
pub(super) const MAX_EMBED_HEIGHT: f32 = 2000.0;

/// The most height a placeholder reserves: two lines (path, reason) at caption size.
pub(super) const PLACEHOLDER_MAX_HEIGHT: f32 = 96.0;

/// One embed's requested size: `|480` sets only the width, `|300x200` both. A component
/// that does not parse as a positive number is absent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct EmbedSize {
    /// The given width in px, if any.
    pub(super) width: Option<f32>,
    /// The given height in px, if any.
    pub(super) height: Option<f32>,
}

impl EmbedSize {
    /// The box height: the given height or the 320 px default, clamped to a sane layout.
    pub(super) fn box_height(&self) -> f32 {
        self.height
            .unwrap_or(DEFAULT_EMBED_HEIGHT)
            .clamp(1.0, MAX_EMBED_HEIGHT)
    }

    /// The height a placeholder for this size reserves: the box height capped so a missing
    /// board does not leave a 320 px hole with two lines in it.
    pub(super) fn placeholder_height(&self) -> f32 {
        self.box_height().min(PLACEHOLDER_MAX_HEIGHT)
    }
}

/// A standalone embed line parsed: the path as written (before any `#fragment` or `|size`),
/// the fragment if any, and the size. Only a `.canvas` path is a board embed; every other
/// target keeps the engine's chip behaviour (note and image embeds are out of C5 scope).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ParsedEmbed {
    /// The target path as written, without fragment or size.
    pub(super) target: String,
    /// Everything after the first `#`, if present (meaningless for a board; carried only so
    /// the written target round-trips into the placeholder title).
    #[allow(dead_code)] // read by the parse tests; the board itself has no fragments
    pub(super) fragment: Option<String>,
    /// The size after `|`, in the documented forms (`480`, `300x200`).
    pub(super) size: EmbedSize,
}

/// Parse one size component: a positive finite number, else absent.
fn embed_size_component(text: &str) -> Option<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

/// Parse the text after `|` (`480` or `300x200`): each component is read independently, so
/// `0x200` keeps its height and drops its width.
pub(super) fn parse_embed_size(text: &str) -> EmbedSize {
    let text = text.trim();
    if text.is_empty() {
        return EmbedSize::default();
    }
    match text.split_once('x') {
        Some((width, height)) => EmbedSize {
            width: embed_size_component(width),
            height: embed_size_component(height),
        },
        None => EmbedSize {
            width: embed_size_component(text),
            height: None,
        },
    }
}

/// Parse the engine's inner text for one standalone embed line (`Board.canvas|480`,
/// `Board.canvas#heading|300x200`): the path is everything before the first `#` or `|`.
pub(super) fn parse_embed_target(inner: &str) -> ParsedEmbed {
    let (target_and_fragment, size_text) = match inner.split_once('|') {
        Some((left, right)) => (left, Some(right)),
        None => (inner, None),
    };
    let (target, fragment) = match target_and_fragment.split_once('#') {
        Some((path, frag)) => (path, Some(frag.trim().to_string())),
        None => (target_and_fragment, None),
    };
    ParsedEmbed {
        target: target.trim().to_string(),
        fragment,
        size: size_text.map_or_else(EmbedSize::default, parse_embed_size),
    }
}

/// Whether a parsed embed's target is a board: the `.canvas` extension, case-insensitively
/// (the one `is_canvas_path` test the tree dispatch uses, so the two cannot disagree).
pub(super) fn embed_is_canvas(parsed: &ParsedEmbed) -> bool {
    is_canvas_path(&parsed.target)
}

/// Whether a host at `depth` may draw a miniature: the cap is exclusive — depth 3 shows the
/// placeholder (see the module doc on how depth is counted).
pub(super) fn depth_allows(depth: u32) -> bool {
    depth < MAX_EMBED_DEPTH
}

/// The reason a missing board's placeholder shows, naming the path as written.
pub(super) fn missing_board_reason(target: &str) -> String {
    format!("no board at {target} in this vault")
}

/// The reason a depth-capped placeholder shows; the placeholder's title carries the path.
pub(super) fn embed_depth_reason() -> String {
    format!("embed nesting is capped at depth {MAX_EMBED_DEPTH}")
}

/// The one vault `.canvas` file a written target names: an exact (case-insensitive) vault
/// path first, else the unique vault-wide name match ([`vault_wide_name_match`], the face
/// link rule). `None` when nothing — or, for a bare name, more than one file — matches:
/// an ambiguous name is missing, never guessed. Pure over the window's file list.
pub(super) fn find_canvas_file(files: &[VaultPath], target: &str) -> Option<VaultPath> {
    let wanted = target.trim().trim_start_matches('/');
    if let Some(path) = files
        .iter()
        .find(|file| file.as_str().eq_ignore_ascii_case(wanted) && is_canvas_path(file.as_str()))
    {
        return Some(path.clone());
    }
    vault_wide_name_match(files, target).filter(|path| is_canvas_path(path.as_str()))
}

/// Read a board from its file bytes, with the session's refusal reasons: the same UTF-8 and
/// `CanvasDoc::parse` messages `open_canvas_file` logs when a board tab refuses to open, so
/// the placeholder and the tab agree on why.
pub(super) fn parse_embed_board(bytes: &[u8]) -> Result<CanvasDoc, String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => return Err(format!("it is not UTF-8 text ({error})")),
    };
    CanvasDoc::parse(text)
}

/// The bounds of a whole board in board pixels `(min_x, min_y, max_x, max_y)` over every
/// node's frame (unknown nodes contribute their raw frame, as the pane draws them). `None`
/// for an empty board.
pub(super) fn board_bounds(doc: &CanvasDoc) -> Option<(f32, f32, f32, f32)> {
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for node in &doc.nodes {
        let Some(rect) = canvas_node_frame(node) else {
            continue;
        };
        let (x, y) = (rect.x as f32, rect.y as f32);
        let corner = (
            x,
            y,
            x + rect.width.max(0) as f32,
            y + rect.height.max(0) as f32,
        );
        bounds = Some(match bounds {
            None => corner,
            Some((min_x, min_y, max_x, max_y)) => (
                min_x.min(corner.0),
                min_y.min(corner.1),
                max_x.max(corner.2),
                max_y.max(corner.3),
            ),
        });
    }
    bounds
}

/// The fitted view of a miniature: the board box centred in `box_w`×`box_h`, preserving
/// aspect, at the scale that fits the whole board into the box (uncapped — see the module
/// doc). A box with no width or height fits by its other axis; a point board centres at
/// 100 %; an unmeasured box (`<= 0`) yields the identity view. The transform itself is the
/// full tab's [`CanvasViewport`]: `screen = board * scale + pan`.
pub(super) fn fit_viewport(
    bounds: Option<(f32, f32, f32, f32)>,
    box_w: f32,
    box_h: f32,
) -> CanvasViewport {
    if box_w <= 0.0 || box_h <= 0.0 || !box_w.is_finite() || !box_h.is_finite() {
        return CanvasViewport::default();
    }
    let Some((min_x, min_y, max_x, max_y)) = bounds else {
        return CanvasViewport::default();
    };
    let (board_w, board_h) = ((max_x - min_x).max(0.0), (max_y - min_y).max(0.0));
    let fit_w = if board_w > 0.0 {
        box_w / board_w
    } else {
        f32::INFINITY
    };
    let fit_h = if board_h > 0.0 {
        box_h / board_h
    } else {
        f32::INFINITY
    };
    let scale = fit_w.min(fit_h);
    // A point board fits by neither axis: centre it at 100 %.
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    CanvasViewport {
        pan_x: (box_w - board_w * scale) / 2.0 - min_x * scale,
        pan_y: (box_h - board_h * scale) / 2.0 - min_y * scale,
        scale,
    }
}

/// The board rectangle a fitted miniature's box shows, `(min_x, min_y, max_x, max_y)` in
/// board pixels: the box corners back through the view. Cards outside it are not drawn
/// (viewport-lazy); with a whole-board fit that is every card, and the cull still guards a
/// degenerate box.
pub(super) fn visible_board_rect(
    view: CanvasViewport,
    box_w: f32,
    box_h: f32,
) -> (f32, f32, f32, f32) {
    let (x1, y1) = view.to_board(0.0, 0.0);
    let (x2, y2) = view.to_board(box_w, box_h);
    (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2))
}

/// Whether a node's frame intersects the visible board rectangle (edges inclusive, so a
/// card touching the box edge still draws).
pub(super) fn frame_intersects_visible(frame: &CanvasRect, visible: (f32, f32, f32, f32)) -> bool {
    let left = frame.x as f32;
    let top = frame.y as f32;
    let right = left + frame.width.max(0) as f32;
    let bottom = top + frame.height.max(0) as f32;
    right >= visible.0 && left <= visible.2 && bottom >= visible.1 && top <= visible.3
}

/// Whether the segment `(x1, y1)..(x2, y2)` can show inside the visible board rectangle:
/// its bounding box intersects. A long edge crossing the box with both ends outside still
/// draws its crossing part (clipped by the surface).
pub(super) fn segment_intersects_visible(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    visible: (f32, f32, f32, f32),
) -> bool {
    x1.min(x2) <= visible.2
        && x1.max(x2) >= visible.0
        && y1.min(y2) <= visible.3
        && y1.max(y2) >= visible.1
}

/// What an embed view draws: a fitted miniature of a parsed board, or a placeholder box
/// naming the path as written and why there is no board.
#[derive(Clone, Debug)]
pub(super) enum EmbedContent {
    /// A board that read and parsed: its vault path (for the accessibility label), its
    /// document and the requested size.
    Miniature {
        /// The board's vault path.
        path: String,
        /// The board as read.
        doc: CanvasDoc,
        /// The requested size.
        size: EmbedSize,
    },
    /// No board to draw: the written/resolved path and the reason.
    Placeholder {
        /// The path as written (or resolved, when the file exists but refused).
        title: String,
        /// Why there is no miniature.
        reason: String,
        /// The requested size.
        size: EmbedSize,
    },
}

impl EmbedContent {
    /// The requested size, whichever arm holds it.
    pub(super) fn size(&self) -> EmbedSize {
        match self {
            EmbedContent::Miniature { size, .. } | EmbedContent::Placeholder { size, .. } => *size,
        }
    }
}

/// The height the editor reserves for one embed content: a miniature takes its box height,
/// a placeholder its capped two-line height. The view's root is exactly this tall.
pub(super) fn embed_content_height(content: &EmbedContent) -> f32 {
    match content {
        EmbedContent::Miniature { size, .. } => size.box_height(),
        EmbedContent::Placeholder { size, .. } => size.placeholder_height(),
    }
}

/// Which kind of editor asked for an embed, recorded by its provider at request time so the
/// tick can resolve the target from the right base and wake the asking editor (the
/// `BlockHost` pattern in `state.rs`). A face is named by its card's node id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EmbedHost {
    /// A tab (note or loose) editor.
    Tab,
    /// The floating card editor over a board.
    CardEditor,
    /// A canvas card face editor, by node id.
    Face(String),
}

/// One provider request, from an editor's layout to the next tick: the cache key, the host
/// that asked, its depth and the line's inner text as written.
#[derive(Clone, Debug)]
pub(super) struct CanvasEmbedRequest {
    /// The cache key: (asking editor's entity id, inner text, depth).
    pub(super) key: EmbedProviderKey,
    /// The asking editor's entity id: how the tick finds the asking tab (a tab editor
    /// serves whichever note its tab shows, and resolution bases on that note).
    pub(super) install_id: u64,
    /// Which kind of editor asked.
    pub(super) host: EmbedHost,
    /// The asking surface's embed depth (see the module doc).
    pub(super) depth: u32,
    /// The embed line's inner text (`Board.canvas|480`).
    pub(super) inner: String,
}

/// The shared cache key of one embed view: the asking editor (so two notes resolving the
/// same written target differently never share a drawing), the inner text and the depth.
pub(super) type EmbedProviderKey = (u64, String, u32);

/// A miniature board drawn read-only, fitted into its embed box (C5a): the board's cards,
/// edges and colours through the full tab's viewport transform and projection helpers, with
/// no handlers — a press over it does nothing here (C5b owns gestures). The surface size is
/// measured by an inner canvas into `client` (the `CanvasTab::client` pattern) so a
/// column-width embed fits the note column it actually landed in; a fixed-width embed
/// knows its box at render time and never measures.
pub(super) struct CanvasEmbedView {
    /// What to draw.
    pub(super) content: EmbedContent,
    /// The window palette at creation, as `BlockCard` captures its ink.
    pub(super) palette: Palette,
    /// The body text size at creation (the pane's `metrics.text(1)`): card text
    /// scales by the fit, like the pane's D8 rule.
    pub(super) text_px: Pixels,
    /// The caption text size at creation: group and unknown labels, edge labels.
    pub(super) caption_px: Pixels,
    /// The surface as last laid out, `(origin x, origin y, width, height)` in window
    /// pixels, recorded by the measuring canvas.
    pub(super) client: Rc<Cell<(f32, f32, f32, f32)>>,
}

impl Render for CanvasEmbedView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let embed_size = self.content.size();
        let height = embed_content_height(&self.content);
        let mut root = div()
            .id(("canvas-embed", cx.entity_id().as_u64() as usize))
            .relative()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.background))
            .h(px(height));
        root = match embed_size.width {
            Some(width) => root.w(px(width)),
            None => root.w_full(),
        };
        match &self.content {
            EmbedContent::Placeholder { title, reason, .. } => {
                let label = format!("{title}: {reason}");
                root = root.role(Role::Image).aria_label(label).child(
                    div()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .text_size(self.caption_px)
                        .child(
                            div()
                                .text_color(rgb(p.text))
                                .overflow_hidden()
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.error))
                                .overflow_hidden()
                                .child(reason.clone()),
                        ),
                );
            }
            EmbedContent::Miniature { path, doc, .. } => {
                root = root.role(Role::Image).aria_label(format!(
                    "Canvas board {path} with {} cards",
                    doc.nodes.len()
                ));
                // The box the board fits into: the given width, else the measured column
                // width (600 px until the first measure lands, the block overlay's
                // fallback width — the measure notifies once and the next frame fits).
                let measured_w = self.client.get().2;
                let box_w =
                    embed_size
                        .width
                        .unwrap_or(if measured_w > 1.0 { measured_w } else { 600.0 });
                let box_h = height;
                let view = fit_viewport(board_bounds(doc), box_w, box_h);
                let scale = view.scale_or_one();
                // Measure the surface (only a column-width embed needs it): when the
                // measured size changes, notify once so the next frame refits — the
                // `CanvasTab::client` pattern from the full pane's dot grid.
                if embed_size.width.is_none() {
                    let client = Rc::clone(&self.client);
                    let me = cx.entity_id();
                    root = root.child(
                        canvas(
                            move |bounds, _window, cx| {
                                let measured = (
                                    f32::from(bounds.origin.x),
                                    f32::from(bounds.origin.y),
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                let known = client.get();
                                if measured.2 > 1.0
                                    && measured.3 > 1.0
                                    && ((measured.0 - known.0).abs() > 0.5
                                        || (measured.1 - known.1).abs() > 0.5
                                        || (measured.2 - known.2).abs() > 0.5
                                        || (measured.3 - known.3).abs() > 0.5)
                                {
                                    client.set(measured);
                                    cx.notify(me);
                                }
                            },
                            |_bounds, _state, _window, _cx| {},
                        )
                        .absolute()
                        .size_full(),
                    );
                }
                // The dot grid, as on the full board: dots on board points 12 px past each
                // 24 px multiple, stopping when they would merge (the pane's rule).
                let dot = p.border_subtle;
                let spacing = 24.0 * scale;
                if spacing >= 6.0 {
                    let (first_x, first_y) = (
                        (12.0 * scale + view.pan_x).rem_euclid(spacing),
                        (12.0 * scale + view.pan_y).rem_euclid(spacing),
                    );
                    root = root.child(
                        canvas(
                            |_bounds, _window, _cx| {},
                            move |bounds, _state, window, _cx| {
                                let (w, h) =
                                    (f32::from(bounds.size.width), f32::from(bounds.size.height));
                                let mut y = first_y;
                                while y < h {
                                    let mut x = first_x;
                                    while x < w {
                                        window.paint_quad(gpui::fill(
                                            Bounds::new(
                                                point(
                                                    bounds.origin.x + px(x),
                                                    bounds.origin.y + px(y),
                                                ),
                                                size(px(2.), px(2.)),
                                            ),
                                            rgb(dot),
                                        ));
                                        x += spacing;
                                    }
                                    y += spacing;
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    );
                }
                let visible = visible_board_rect(view, box_w, box_h);
                // Cards, in the pane's z-order (groups behind, then edges, then the rest)
                // and culling: only a frame intersecting the visible board rectangle draws.
                let mut group_cards: Vec<AnyElement> = Vec::new();
                let mut other_cards: Vec<AnyElement> = Vec::new();
                for node in &doc.nodes {
                    let Some(rect) = canvas_node_frame(node) else {
                        continue;
                    };
                    if !frame_intersects_visible(&rect, visible) {
                        continue;
                    }
                    let (label, is_group, is_unknown) = match node {
                        CanvasNode::Unknown(_) => (canvas_unknown_label(node), false, true),
                        _ => {
                            let (label, is_group) = canvas_node_label(node);
                            (label, is_group, false)
                        }
                    };
                    let (left, top) = view.to_screen(rect.x as f32, rect.y as f32);
                    let (mut width, mut height) = view.size(
                        rect.width.max(if is_unknown { 60 } else { 24 }) as f32,
                        rect.height.max(if is_unknown { 30 } else { 18 }) as f32,
                    );
                    width = width.max(0.0);
                    height = height.max(0.0);
                    let card = div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .p_2()
                        .border_2()
                        .border_color(rgb(if is_group || is_unknown {
                            p.border_subtle
                        } else {
                            p.border
                        }))
                        .bg(rgb(if is_group {
                            mix(p.background, p.surface, 0.5)
                        } else {
                            p.surface
                        }))
                        .text_size(
                            (if is_group || is_unknown {
                                self.caption_px
                            } else {
                                self.text_px
                            }) * scale,
                        )
                        .text_color(rgb(if is_group || is_unknown {
                            p.muted
                        } else {
                            p.text
                        }))
                        .overflow_hidden()
                        .child(label)
                        .into_any_element();
                    if is_group {
                        group_cards.push(card);
                    } else {
                        other_cards.push(card);
                    }
                }
                for group in group_cards {
                    root = root.child(group);
                }
                // The edge layer, as the pane paints it (C3): endpoints by the one rule
                // (`canvas_edge_endpoint`), lines through the view, arrowheads and labels.
                // Stroke and head floors are screen pixels so a fitted-down board's edges
                // stay visible where the pane's pure board scaling would vanish.
                struct MiniEdge {
                    x1: f32,
                    y1: f32,
                    x2: f32,
                    y2: f32,
                    colour: u32,
                    label: String,
                    from_arrow: bool,
                    to_arrow: bool,
                }
                let presets = [p.error, p.warning, p.success, p.info, p.link, p.accent];
                let mut mini_edges: Vec<MiniEdge> = Vec::new();
                for edge in &doc.edges {
                    let (Some((bx1, by1)), Some((bx2, by2))) = (
                        canvas_edge_endpoint(doc, &edge.from_node, edge.from_side.as_ref()),
                        canvas_edge_endpoint(doc, &edge.to_node, edge.to_side.as_ref()),
                    ) else {
                        continue;
                    };
                    if !segment_intersects_visible(bx1, by1, bx2, by2, visible) {
                        continue;
                    }
                    let (x1, y1) = view.to_screen(bx1, by1);
                    let (x2, y2) = view.to_screen(bx2, by2);
                    mini_edges.push(MiniEdge {
                        x1,
                        y1,
                        x2,
                        y2,
                        colour: canvas_edge_rgb(edge.color.as_deref(), p.accent, presets),
                        label: crate::oneline::one_line(edge.label.as_deref().unwrap_or("")),
                        from_arrow: edge.from_shape()
                            == &regolith_markdown_diagram_view::canvas::EdgeEnd::Arrow,
                        to_arrow: edge.to_shape()
                            == &regolith_markdown_diagram_view::canvas::EdgeEnd::Arrow,
                    });
                }
                if !mini_edges.is_empty() {
                    let label_size = self.caption_px * scale;
                    let board_bg = p.background;
                    root = root.child(
                        canvas(
                            |_bounds, _window, _cx| {},
                            move |bounds, _state, window, cx| {
                                let at = |x: f32, y: f32| {
                                    point(bounds.origin.x + px(x), bounds.origin.y + px(y))
                                };
                                for line in &mini_edges {
                                    let mut path = PathBuilder::stroke(px((2.0 * scale).max(1.0)));
                                    path.move_to(at(line.x1, line.y1));
                                    path.line_to(at(line.x2, line.y2));
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, rgb(line.colour));
                                    }
                                    let head_size = (CANVAS_EDGE_ARROW_BOARD_PX * scale).max(4.0);
                                    if line.to_arrow
                                        && let Some(tri) = crate::diagramtab::arrowhead(
                                            (line.x1, line.y1),
                                            (line.x2, line.y2),
                                            head_size,
                                        )
                                    {
                                        let mut head = PathBuilder::fill();
                                        head.move_to(at(tri[0].0, tri[0].1));
                                        head.line_to(at(tri[1].0, tri[1].1));
                                        head.line_to(at(tri[2].0, tri[2].1));
                                        head.close();
                                        if let Ok(head) = head.build() {
                                            window.paint_path(head, rgb(line.colour));
                                        }
                                    }
                                    if line.from_arrow
                                        && let Some(tri) = crate::diagramtab::arrowhead(
                                            (line.x2, line.y2),
                                            (line.x1, line.y1),
                                            head_size,
                                        )
                                    {
                                        let mut head = PathBuilder::fill();
                                        head.move_to(at(tri[0].0, tri[0].1));
                                        head.line_to(at(tri[1].0, tri[1].1));
                                        head.line_to(at(tri[2].0, tri[2].1));
                                        head.close();
                                        if let Ok(head) = head.build() {
                                            window.paint_path(head, rgb(line.colour));
                                        }
                                    }
                                    if !line.label.is_empty() && f32::from(label_size) > 0.0 {
                                        let font = window.text_style().font();
                                        let run = gpui::TextRun {
                                            len: line.label.len(),
                                            font,
                                            color: rgb(line.colour).into(),
                                            background_color: None,
                                            underline: None,
                                            strikethrough: None,
                                        };
                                        let shaped = window.text_system().shape_line(
                                            line.label.clone().into(),
                                            label_size,
                                            &[run],
                                            None,
                                        );
                                        let mid =
                                            ((line.x1 + line.x2) / 2.0, (line.y1 + line.y2) / 2.0);
                                        let pad_w = shaped.width() + px(8.0);
                                        let pad_h = label_size + px(4.0);
                                        window.paint_quad(gpui::fill(
                                            Bounds::new(
                                                point(
                                                    bounds.origin.x + px(mid.0) - pad_w * 0.5,
                                                    bounds.origin.y + px(mid.1) - pad_h * 0.5,
                                                ),
                                                size(pad_w, pad_h),
                                            ),
                                            rgb(board_bg),
                                        ));
                                        let _ = shaped.paint(
                                            point(
                                                bounds.origin.x + px(mid.0) - shaped.width() * 0.5,
                                                bounds.origin.y + px(mid.1) - label_size * 0.5,
                                            ),
                                            label_size * 1.25,
                                            gpui::TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    }
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    );
                }
                for card in other_cards {
                    root = root.child(card);
                }
            }
        }
        root
    }
}

impl RootView {
    /// Install the canvas embed provider on one editor (C5a): the first `set_embed_provider`
    /// call in the app. The closure classifies synchronously from the written target — a
    /// non-`.canvas` target answers `None` and keeps the engine's chip — and for a board it
    /// records the request for the next tick (`tick_canvas_embeds`), answering the cached
    /// view once built. It captures only shared maps and the editor's entity id: never the
    /// editor itself (a strong capture would cycle) and never `self` (the provider runs
    /// during the editor's own layout, outside any `RootView` borrow; the tick, which owns
    /// the session and the file list, does the resolving).
    pub(super) fn install_canvas_embed_provider(
        &self,
        editor: &Entity<EditorState>,
        host: EmbedHost,
        depth: u32,
        cx: &mut Context<Self>,
    ) {
        let install_id = editor.entity_id().as_u64();
        let (pending, cache, requested) = (
            self.embed_pending.clone(),
            self.embed_cache.clone(),
            self.embed_requested.clone(),
        );
        editor.update(cx, |ed, _| {
            ed.set_embed_provider(move |inner: &str| {
                let parsed = parse_embed_target(inner);
                if !embed_is_canvas(&parsed) {
                    return None;
                }
                let key: EmbedProviderKey = (install_id, inner.to_string(), depth);
                let hit = {
                    let cache = cache.borrow();
                    cache
                        .get(&key)
                        .map(|(view, height)| (view.clone(), *height))
                };
                if let Some((view, height)) = hit {
                    return Some((view, px(height)));
                }
                let fresh = requested.borrow_mut().insert(key.clone());
                if fresh {
                    pending.borrow_mut().push(CanvasEmbedRequest {
                        key,
                        install_id,
                        host: host.clone(),
                        depth,
                        inner: inner.to_string(),
                    });
                }
                None
            });
        });
    }

    /// The editors a host kind resolves to right now, for waking: every tab editor for
    /// `Tab` (a tab editor serves whichever note its tab shows), the open card editor for
    /// `CardEditor`, the named face for `Face`.
    fn embed_host_editors(&self, host: &EmbedHost) -> Vec<Entity<EditorState>> {
        match host {
            EmbedHost::Tab => self.all_tabs().map(|tab| tab.editor.clone()).collect(),
            EmbedHost::CardEditor => self
                .canvas
                .as_ref()
                .and_then(|state| state.editing.as_ref())
                .map(|edit| edit.editor.clone())
                .into_iter()
                .collect(),
            EmbedHost::Face(id) => self
                .canvas
                .as_ref()
                .and_then(|state| state.faces.get(id))
                .map(|face| face.editor.clone())
                .into_iter()
                .collect(),
        }
    }

    /// Wake each editor that asked for `keys`, once per editor: a built embed relayouts its
    /// hosts (the block tick's `notify_block_hosts` discipline).
    fn notify_embed_hosts(&self, hosts: &[EmbedHost], cx: &mut Context<Self>) {
        let mut editors: Vec<Entity<EditorState>> = Vec::new();
        for host in hosts {
            for editor in self.embed_host_editors(host) {
                if !editors.contains(&editor) {
                    editors.push(editor);
                }
            }
        }
        for editor in editors {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    /// The live document of a board open in a tab, if any (C5a): the active board on the
    /// window, else a stashed tab payload — the same search `open_canvas_file` makes for an
    /// existing tab. A miniature of an open board shows the tab's live cards, unsaved edits
    /// included, not the last-saved file.
    fn open_canvas_doc(&self, path: &VaultPath) -> Option<CanvasDoc> {
        if let Some(state) = self.canvas.as_ref()
            && state.path.as_ref() == Some(path)
        {
            return Some(state.doc.clone());
        }
        self.tabs
            .tabs()
            .iter()
            .find(|tab| {
                tab.payload
                    .canvas
                    .as_ref()
                    .and_then(|state| state.path.as_ref())
                    == Some(path)
            })
            .and_then(|tab| tab.payload.canvas.as_ref().map(|state| state.doc.clone()))
    }

    /// Load and parse one board file through the session, cached by `(path, index
    /// version)`: a redrawn frame never re-reads, and a watcher change (which bumps the
    /// index version) re-reads exactly once. Refusals carry the session's reasons
    /// (`parse_embed_board`, the read error's own message).
    fn load_embed_board(&mut self, path: &VaultPath) -> Result<CanvasDoc, String> {
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
        let key = (path.as_str().to_string(), version);
        if let Some(cached) = self.embed_board_cache.get(&key) {
            return cached.clone();
        }
        let loaded = match self.with_session(|s| s.read_file(path)) {
            Some(Ok(file)) => parse_embed_board(&file.bytes),
            Some(Err(error)) => Err(format!("could not be read ({error:?})")),
            None => Err("no vault is open".to_string()),
        };
        self.embed_board_cache.insert(key, loaded.clone());
        loaded
    }

    /// Resolve one recorded request to its content (C5a): the depth cap first, then the
    /// vault resolution — the asking note's own resolver when the host has a base file
    /// (the `follow_wiki_link` ruling), else the unique vault-wide canvas match. `None`
    /// means the chip: the written target resolved to a non-canvas file, so no miniature
    /// and no placeholder (non-canvas embeds keep today's behaviour).
    fn resolve_embed_content(
        &mut self,
        request: &CanvasEmbedRequest,
        parsed: &ParsedEmbed,
    ) -> Option<EmbedContent> {
        // The resolution base: the asking tab's own note for a tab editor (found by the
        // editor entity the provider recorded — the active tab's note would be the wrong
        // folder for an embed in a dormant tab), else the board the card or face sits on.
        // No base (a loose or empty tab) falls through to the vault-wide name match.
        let base = match &request.host {
            EmbedHost::Tab => self
                .all_tabs()
                .find(|tab| tab.editor.entity_id().as_u64() == request.install_id)
                .and_then(|tab| tab.open.as_ref())
                .map(|open| open.path.clone()),
            EmbedHost::CardEditor | EmbedHost::Face(_) => {
                self.canvas.as_ref().and_then(|state| state.path.clone())
            }
        };
        let resolved = base
            .and_then(|from| self.with_session(|s| s.resolve_link(&from, &parsed.target)))
            .and_then(|resolution| match resolution {
                Resolution::Resolved(path) if is_canvas_path(path.as_str()) => Some(path),
                _ => None,
            })
            .or_else(|| find_canvas_file(&self.files, &parsed.target));
        let Some(path) = resolved else {
            return Some(EmbedContent::Placeholder {
                title: parsed.target.clone(),
                reason: missing_board_reason(&parsed.target),
                size: parsed.size,
            });
        };
        if let Some(doc) = self.open_canvas_doc(&path) {
            return Some(EmbedContent::Miniature {
                path: path.as_str().to_string(),
                doc,
                size: parsed.size,
            });
        }
        match self.load_embed_board(&path) {
            Ok(doc) => Some(EmbedContent::Miniature {
                path: path.as_str().to_string(),
                doc,
                size: parsed.size,
            }),
            Err(reason) => Some(EmbedContent::Placeholder {
                title: path.as_str().to_string(),
                reason,
                size: parsed.size,
            }),
        }
    }

    /// Build the views for the embeds the editors asked for since the last tick (C5a):
    /// resolve each at the current stamps, create its entity once, cache the view and
    /// height the providers read, and wake the asking editors. A stamp change (the file
    /// list or the session index moved) drops every cached view, cache and request mark —
    /// the providers re-ask on their next layout and the tick rebuilds them — so a board
    /// edited outside the app, created, deleted or renamed shows fresh, while a merely
    /// redrawn frame re-reads nothing. Runs on the block tick's 50 ms loop.
    pub(super) fn tick_canvas_embeds(&mut self, cx: &mut Context<Self>) {
        let stamp = (
            self.files_version,
            self.with_session(|s| s.index().version()).unwrap_or(0),
        );
        if self.embed_stamp != Some(stamp) {
            if self.embed_stamp.is_some() {
                self.embed_views.clear();
                self.embed_cache.borrow_mut().clear();
                self.embed_requested.borrow_mut().clear();
                self.embed_board_cache.clear();
                cx.notify();
            }
            self.embed_stamp = Some(stamp);
        }
        // Second wake for last tick's builds: overlay placement reads the previous
        // paint's line tops, so the build frame alone leaves a stale overlap (see the
        // `embed_relayout` field). One extra wake on the next tick runs the frame that
        // places everything from the refreshed tops.
        if !self.embed_relayout.is_empty() {
            let hosts = std::mem::take(&mut self.embed_relayout);
            self.notify_embed_hosts(&hosts, cx);
        }
        let pending = std::mem::take(&mut *self.embed_pending.borrow_mut());
        if pending.is_empty() {
            return;
        }
        let mut built_hosts: Vec<EmbedHost> = Vec::new();
        for request in pending {
            if self.embed_views.contains_key(&request.key) {
                continue;
            }
            let parsed = parse_embed_target(&request.inner);
            if !embed_is_canvas(&parsed) {
                continue;
            }
            let content = if depth_allows(request.depth) {
                self.resolve_embed_content(&request, &parsed)
            } else {
                Some(EmbedContent::Placeholder {
                    title: parsed.target.clone(),
                    reason: embed_depth_reason(),
                    size: parsed.size,
                })
            };
            // No content is the chip: the request mark stays, so the provider keeps
            // answering `None` until a stamp change clears it.
            let Some(content) = content else {
                continue;
            };
            let height = embed_content_height(&content);
            let entity = cx.new(|_| CanvasEmbedView {
                content,
                palette: self.palette,
                text_px: self.metrics.text(1),
                caption_px: TypeRole::Caption.size(&self.metrics),
                client: Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0))),
            });
            self.embed_cache
                .borrow_mut()
                .insert(request.key.clone(), (AnyView::from(entity.clone()), height));
            self.embed_views.insert(request.key, entity);
            if !built_hosts.contains(&request.host) {
                built_hosts.push(request.host);
            }
        }
        if !built_hosts.is_empty() {
            self.notify_embed_hosts(&built_hosts, cx);
            // Wake the same hosts once more on the next tick, for the corrected frame
            // (see the relayout wake above).
            self.embed_relayout = built_hosts;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(inner: &str) -> ParsedEmbed {
        parse_embed_target(inner)
    }

    fn board(json: &str) -> CanvasDoc {
        CanvasDoc::parse(json).expect("the fixture board reads")
    }

    /// C5a (req_canvas_7): the size forms — bare, width only, both — and the defaults they
    /// settle to (ticket §10): `|480` is the width, `|300x200` is both, no size is the
    /// column by 320 px; a component that does not parse positive is absent.
    #[test]
    fn req_canvas_7_1_embed_sizes_parse_in_the_documented_forms() {
        assert_eq!(
            parsed("Board.canvas"),
            ParsedEmbed {
                target: "Board.canvas".to_string(),
                fragment: None,
                size: EmbedSize::default(),
            }
        );
        assert_eq!(
            parsed("Board.canvas|480").size,
            EmbedSize {
                width: Some(480.0),
                height: None
            }
        );
        assert_eq!(
            parsed("Board.canvas|300x200").size,
            EmbedSize {
                width: Some(300.0),
                height: Some(200.0)
            }
        );
        // Each component independently: a zero or unreadable half drops, the other stays.
        assert_eq!(
            parsed("Board.canvas|0x200").size,
            EmbedSize {
                width: None,
                height: Some(200.0)
            }
        );
        assert_eq!(parsed("Board.canvas|wide").size, EmbedSize::default());
        assert_eq!(
            parsed("Board.canvas|480|note").size.width,
            None,
            "only the first | begins a size; a second one makes it unparsable, hence absent"
        );
        // The box heights the forms settle to.
        assert_eq!(EmbedSize::default().box_height(), 320.0);
        assert_eq!(parsed("Board.canvas|480").size.box_height(), 320.0);
        assert_eq!(parsed("Board.canvas|300x200").size.box_height(), 200.0);
        // A fragment is not part of the path.
        let with_fragment = parsed("Board.canvas#Heading|480");
        assert_eq!(with_fragment.target, "Board.canvas");
        assert_eq!(with_fragment.fragment.as_deref(), Some("Heading"));
        assert_eq!(with_fragment.size.width, Some(480.0));
    }

    /// C5a (req_canvas_7): only a `.canvas` target is a board embed — the extension test is
    /// the tree's own, case-insensitive; a bare stem, a note and a longer extension are not
    /// boards and keep the chip.
    #[test]
    fn req_canvas_7_2_only_a_canvas_extension_is_a_board_embed() {
        assert!(embed_is_canvas(&parsed("Board.canvas")));
        assert!(embed_is_canvas(&parsed("folder/Board.CANVAS")));
        assert!(!embed_is_canvas(&parsed("Board")));
        assert!(!embed_is_canvas(&parsed("Note.md")));
        assert!(!embed_is_canvas(&parsed("Board.canvas.png")));
        assert!(
            embed_is_canvas(&parsed("Board.canvas|300")),
            "the size is not part of the target"
        );
    }

    /// C5a (req_canvas_7): a placeholder reserves its two lines, not the whole
    /// 320 px box: the box height capped at 96 px, a smaller given height kept.
    #[test]
    fn req_canvas_7_3_a_placeholder_reserves_two_lines_not_the_box() {
        let missing = EmbedContent::Placeholder {
            title: "Board.canvas".to_string(),
            reason: missing_board_reason("Board.canvas"),
            size: EmbedSize::default(),
        };
        assert_eq!(embed_content_height(&missing), PLACEHOLDER_MAX_HEIGHT);
        let small = EmbedContent::Placeholder {
            title: "Board.canvas".to_string(),
            reason: "gone".to_string(),
            size: EmbedSize {
                width: Some(300.0),
                height: Some(50.0),
            },
        };
        assert_eq!(embed_content_height(&small), 50.0);
        let miniature = EmbedContent::Miniature {
            path: "Board.canvas".to_string(),
            doc: board("{}"),
            size: EmbedSize::default(),
        };
        assert_eq!(embed_content_height(&miniature), DEFAULT_EMBED_HEIGHT);
        assert!(
            missing_board_reason("Board.canvas").contains("Board.canvas"),
            "the missing reason names the path"
        );
        assert!(
            embed_depth_reason().contains('3'),
            "the depth reason names the cap"
        );
    }

    /// C5a (req_canvas_7): the recursion cap — depths 0, 1 and 2 draw, depth 3 (and past)
    /// is refused to the placeholder.
    #[test]
    fn req_canvas_7_4_the_depth_cap_refuses_the_fourth_level() {
        assert_eq!(MAX_EMBED_DEPTH, 3);
        assert!(depth_allows(0));
        assert!(depth_allows(1));
        assert!(depth_allows(2));
        assert!(!depth_allows(3));
        assert!(!depth_allows(4));
    }

    /// C5a (req_canvas_7): the miniature fit — the whole board centred in the box,
    /// aspect preserved, up- or down-scaled: a wide board in a wide box, a tall board, a
    /// small board scaled up to fill, a point board centred at 100 %, an empty board, a
    /// negative-origin board, and an unmeasured box.
    #[test]
    fn req_canvas_7_5_the_fit_centres_the_whole_board_in_the_box() {
        // Wide board (400x100) in a 200x200 box: scale 0.5, centred vertically.
        let view = fit_viewport(Some((0.0, 0.0, 400.0, 100.0)), 200.0, 200.0);
        assert_eq!(view.scale, 0.5);
        assert_eq!(view.to_screen(0.0, 0.0), (0.0, 75.0));
        assert_eq!(view.to_screen(400.0, 100.0), (200.0, 125.0));
        // Tall board (100x400) in the same box: the height decides.
        let view = fit_viewport(Some((0.0, 0.0, 100.0, 400.0)), 200.0, 200.0);
        assert_eq!(view.scale, 0.5);
        assert_eq!(view.to_screen(0.0, 0.0), (75.0, 0.0));
        // Small board (50x50) in a 300x200 box: upscaled to fill by the height.
        let view = fit_viewport(Some((0.0, 0.0, 50.0, 50.0)), 300.0, 200.0);
        assert_eq!(view.scale, 4.0);
        assert_eq!(view.to_screen(25.0, 25.0), (150.0, 100.0));
        // A point board centres at 100 %.
        let view = fit_viewport(Some((10.0, 20.0, 10.0, 20.0)), 200.0, 200.0);
        assert_eq!(view.scale, 1.0);
        assert_eq!(view.to_screen(10.0, 20.0), (100.0, 100.0));
        // A negative-origin board centres like any other: its box is what fits.
        let view = fit_viewport(Some((-100.0, -50.0, 100.0, 50.0)), 200.0, 100.0);
        assert_eq!(view.scale, 1.0);
        assert_eq!(view.to_screen(-100.0, -50.0), (0.0, 0.0));
        // Empty board and unmeasured box: the identity view.
        assert_eq!(fit_viewport(None, 200.0, 200.0), CanvasViewport::default());
        assert_eq!(
            fit_viewport(Some((0.0, 0.0, 10.0, 10.0)), 0.0, 200.0),
            CanvasViewport::default()
        );
    }

    /// C5a (req_canvas_7): board bounds over known and unknown frames, and the
    /// viewport-lazy cull: the visible board rectangle of a fitted box, a frame inside it
    /// draws, a frame outside it does not, and a long edge crossing it draws.
    #[test]
    fn req_canvas_7_6_bounds_and_the_visible_cull_follow_the_view() {
        let doc = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":-10,"y":20,"width":100,"height":50,"text":"A"},
                {"id":"u","type":"weird","x":200,"y":-30,"width":80,"height":40}
            ]}"#,
        );
        assert_eq!(
            board_bounds(&doc),
            Some((-10.0, -30.0, 280.0, 70.0)),
            "the unknown node's raw frame counts, as the pane draws it"
        );
        assert_eq!(board_bounds(&board("{}")), None);
        // A 100x100 box at 50 % over the origin shows board (0,0)..(200,200).
        let view = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 0.5,
        };
        let visible = visible_board_rect(view, 100.0, 100.0);
        assert_eq!(visible, (0.0, 0.0, 200.0, 200.0));
        let inside = CanvasRect::new(150, 150, 40, 40);
        let outside = CanvasRect::new(300, 300, 40, 40);
        let touching = CanvasRect::new(200, 0, 10, 10);
        assert!(frame_intersects_visible(&inside, visible));
        assert!(!frame_intersects_visible(&outside, visible));
        assert!(frame_intersects_visible(&touching, visible));
        // An edge from inside to far outside crosses the box; one wholly outside does not.
        assert!(segment_intersects_visible(
            100.0, 100.0, 900.0, 900.0, visible
        ));
        assert!(!segment_intersects_visible(
            300.0, 300.0, 900.0, 900.0, visible
        ));
    }

    /// C5a (req_canvas_7): vault resolution of a written board target — an exact path, a
    /// unique bare name, an ambiguous bare name refused, a note of the same stem ignored,
    /// and a missing board.
    #[test]
    fn req_canvas_7_7_a_written_target_resolves_to_its_one_board() {
        let files: Vec<VaultPath> = [
            "Board.canvas",
            "sub/Other.canvas",
            "Board.md",
            "a/Dup.canvas",
            "b/Dup.canvas",
        ]
        .iter()
        .map(|path| VaultPath::new(path).expect("vault path"))
        .collect();
        assert_eq!(
            find_canvas_file(&files, "Board.canvas").map(|p| p.as_str().to_string()),
            Some("Board.canvas".to_string())
        );
        assert_eq!(
            find_canvas_file(&files, "sub/Other.canvas").map(|p| p.as_str().to_string()),
            Some("sub/Other.canvas".to_string())
        );
        assert_eq!(
            find_canvas_file(&files, "Dup.canvas"),
            None,
            "ambiguous is not guessed"
        );
        assert_eq!(find_canvas_file(&files, "Missing.canvas"), None);
        // A bare name matches by file name, uniquely.
        assert_eq!(
            find_canvas_file(&files, "Other.canvas").map(|p| p.as_str().to_string()),
            Some("sub/Other.canvas".to_string())
        );
    }

    /// C5a (req_canvas_7): board reading for the miniature — a good board parses (an empty
    /// `{}` included), malformed JSON and non-UTF-8 refuse with the session's reasons.
    #[test]
    fn req_canvas_7_8_board_bytes_refuse_with_the_sessions_reasons() {
        let doc = parse_embed_board(
            br#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"hi"}]}"#,
        )
        .expect("a good board reads");
        assert_eq!(doc.nodes.len(), 1);
        assert!(
            parse_embed_board(b"{}")
                .expect("{} is a valid empty board")
                .nodes
                .is_empty()
        );
        let bad_json = parse_embed_board(br#"{"nodes":[}"#).expect_err("malformed JSON refuses");
        assert!(bad_json.contains("not valid JSON"), "{bad_json}");
        let bad_utf8 = parse_embed_board(&[0xff, 0xfe, 0x00]).expect_err("non-UTF-8 refuses");
        assert!(bad_utf8.contains("not UTF-8"), "{bad_utf8}");
    }
}
