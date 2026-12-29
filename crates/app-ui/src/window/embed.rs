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
//! Read-only (C5b): there is no editing path inside a note, but the miniature pans and
//! zooms inside its own rectangle with the full board's gesture vocabulary (plain wheel
//! pans, ctrl/cmd+wheel zooms at the pointer, left-drag pans — the pane's D3/D4 rules in
//! `canvas_wheel_action` / `CanvasViewport`), and a double-click on a file card queues its
//! file to open in its own tab through the tree's `click_file` dispatch. Every other press
//! is consumed inertly: a single click opens, drags and selects nothing, and a text, link,
//! group or unknown card does not open on double-click. Gesture state lives in the cached
//! `CanvasEmbedView` entity and changes only through its own handlers; the provider (which
//! runs twice per frame during editor layout) never touches it. A stamp clear in
//! `tick_canvas_embeds` drops the cached entities, so a pan/zoom the user made resets to
//! the fitted view then — acceptable, and the same moment the board itself is rebuilt.

use super::*;

use regolith_markdown_diagram_view::canvas::{CanvasDoc, CanvasNode, CanvasRect};

use super::diagram::group_background_elements;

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

/// Whether a parsed embed's target is a base file: the `.base` extension, case-insensitively
/// (the one `basetab::is_base_path` test every base route uses).
pub(super) fn embed_is_base(parsed: &ParsedEmbed) -> bool {
    crate::basetab::is_base_path(&parsed.target)
}

/// Whether a host at `depth` may draw a miniature: the cap is exclusive — depth 3 shows the
/// placeholder (see the module doc on how depth is counted).
pub(super) fn depth_allows(depth: u32) -> bool {
    depth < MAX_EMBED_DEPTH && crate::blockviews::base_embed_depth_allows(depth)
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

/// One left-drag pan in progress on a miniature (C5b): the pointer's last window point and
/// whether it has moved since the press. `pan_to` is the same delta-since-last-move rule as
/// the full pane's `CanvasTab::pan_to` (D4), minus its space/middle variants — a left press
/// is the miniature's one drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EmbedPanDrag {
    /// The last pointer position, window pixels.
    pub(super) last_x: f32,
    /// The last pointer position, window pixels.
    pub(super) last_y: f32,
    /// Whether the pointer has moved since the press (what logs `panned` once, on release).
    pub(super) moved: bool,
}

impl EmbedPanDrag {
    /// Arm a pan at a window point (a left press with `click_count == 1`).
    pub(super) fn new(x: f32, y: f32) -> Self {
        EmbedPanDrag {
            last_x: x,
            last_y: y,
            moved: false,
        }
    }

    /// Pan `view` to the pointer: the board follows by the distance since the last move.
    /// `false` when the pointer has not moved. Delta-only in window pixels, so it needs no
    /// surface origin (unlike zoom-at-pointer and hit-testing, which are box-local).
    pub(super) fn pan_to(&mut self, view: &mut CanvasViewport, x: f32, y: f32) -> bool {
        let (dx, dy) = (x - self.last_x, y - self.last_y);
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        self.last_x = x;
        self.last_y = y;
        self.moved = true;
        view.pan_by(dx, dy);
        true
    }
}

/// The view a miniature draws through (C5b): the user's view once any gesture has taken
/// one (`user_view`), else the C5a fitted view of the whole board in the box. Once set, a
/// later box change (the column measure landing, a window resize) never refits over the
/// user's camera — the full pane's `user_took_camera` ruling (D304).
pub(super) fn embed_view(
    user_view: Option<CanvasViewport>,
    doc: &CanvasDoc,
    box_w: f32,
    box_h: f32,
) -> CanvasViewport {
    user_view.unwrap_or_else(|| fit_viewport(board_bounds(doc), box_w, box_h))
}

/// Apply one wheel ruling to a miniature's view (C5b): the pane's `canvas_wheel_action`
/// decision (D3) made concrete — ctrl/cmd zooms at the box-local pointer with
/// `CanvasViewport::zoom_at` (which clamps the scale to `CANVAS_ZOOM_MIN`..=`CANVAS_ZOOM_MAX`
/// and keeps the board point under the pointer fixed), plain/shift pans by the delta, and
/// `ScrollableOnly` (a non-finite delta; a miniature has no face or panel to own the wheel)
/// changes nothing.
pub(super) fn embed_wheel_view(
    view: CanvasViewport,
    action: CanvasWheelAction,
    local_x: f32,
    local_y: f32,
) -> CanvasViewport {
    match action {
        CanvasWheelAction::Zoom(factor) => {
            let mut next = view;
            next.zoom_at(factor, local_x, local_y);
            next
        }
        CanvasWheelAction::Pan { dx, dy } => {
            let mut next = view;
            next.pan_by(dx, dy);
            next
        }
        CanvasWheelAction::ScrollableOnly => view,
    }
}

/// The card a double-click landed on, in board terms (C5b): its node id, its kind name
/// (`text`/`file`/`link`/`group`/`unknown`, `CanvasNode::kind_name`), for a file card the
/// vault path it points at, and for a link card (D337) the address it carries.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EmbedHit {
    /// The node's id. Read by the hit-test tests (and carried for the harness's anchors);
    /// production reads only `file`/`url` (through the `embed_hit_openable_*` helpers).
    #[allow(dead_code)]
    pub(super) id: String,
    /// The node's kind name, read by the hit-test tests as `id` is.
    #[allow(dead_code)]
    pub(super) kind: &'static str,
    /// The file a file card points at; `None` for every other kind.
    pub(super) file: Option<String>,
    /// The address a link card points at; `None` for every other kind.
    pub(super) url: Option<String>,
}

/// The topmost card under a box-local screen point, through `view` (C5b): the point goes
/// back to board pixels (`view.to_board`) and the last node in document order whose frame
/// contains it wins — document order is the spec's z-order (first is bottom-most), as the
/// pane draws. Frames are the raw board frames (`canvas_node_frame`, unknown nodes at their
/// rounded raw frame); an empty frame contains nothing.
pub(super) fn embed_card_at(
    doc: &CanvasDoc,
    view: CanvasViewport,
    local_x: f32,
    local_y: f32,
) -> Option<EmbedHit> {
    let (board_x, board_y) = view.to_board(local_x, local_y);
    for node in doc.nodes.iter().rev() {
        let Some(rect) = canvas_node_frame(node) else {
            continue;
        };
        let left = rect.x as f32;
        let top = rect.y as f32;
        let right = left + rect.width.max(0) as f32;
        let bottom = top + rect.height.max(0) as f32;
        if board_x >= left && board_x < right && board_y >= top && board_y < bottom {
            return Some(EmbedHit {
                id: node.id().to_string(),
                kind: node.kind_name(),
                file: match node {
                    CanvasNode::File(card) => Some(card.file.clone()),
                    _ => None,
                },
                url: match node {
                    CanvasNode::Link(card) => Some(card.url.clone()),
                    _ => None,
                },
            });
        }
    }
    None
}

/// Whether a double-clicked card opens its file (ticket §10/Q8): only a file card, and
/// only with a path to open — a text, group or unknown card is inert here (no editing
/// inside the note). Link cards answer through `embed_hit_openable_url` (D337).
pub(super) fn embed_hit_openable_file(hit: &EmbedHit) -> Option<String> {
    hit.file.clone().filter(|path| !path.is_empty())
}

/// Whether a double-clicked card opens its address (C6 link cards, D337): only a link
/// card, and only with an address to hand to the shared link policy. The eventual open
/// still classifies through `crossvault::link_action`, so a stored non-allowlisted
/// address from elsewhere is refused there, never opened from the miniature.
pub(super) fn embed_hit_openable_url(hit: &EmbedHit) -> Option<String> {
    hit.url.clone().filter(|url| !url.is_empty())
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
    /// A base file evaluated for an embed: its path, the pure readable model, and the size.
    Base {
        /// The `.base` file's vault path.
        path: String,
        /// Evaluated view model: readable rows with clickable vault targets.
        model: Box<crate::blockviews::BaseEmbedModel>,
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
            EmbedContent::Miniature { size, .. }
            | EmbedContent::Base { size, .. }
            | EmbedContent::Placeholder { size, .. } => *size,
        }
    }
}

/// The height the editor reserves for one embed content: a miniature or base takes its box height,
/// a placeholder its capped two-line height. The view's root is exactly this tall.
pub(super) fn embed_content_height(content: &EmbedContent) -> f32 {
    match content {
        EmbedContent::Miniature { size, .. } | EmbedContent::Base { size, .. } => size.box_height(),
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

/// A miniature board drawn read-only, fitted into its embed box (C5a) and pannable and
/// zoomable inside that box (C5b): the board's cards, edges and colours through the full
/// tab's viewport transform and projection helpers. The surface is measured by an inner
/// canvas into `client` (the `CanvasTab::client` pattern) — a column-width embed fits the
/// note column it actually landed in, and every gesture converts its window point against
/// the measured origin. Until the first measure lands, gestures that need box-local points
/// (wheel, hit-testing) are ignored; a drag needs only window deltas and always works.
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
    /// The view the user's gestures have taken, once any of them has (`embed_view`): `None`
    /// is the untouched C5a fitted view. Set only by this entity's own wheel/drag handlers
    /// — never by the provider — and dropped with the entity on a stamp clear.
    pub(super) user_view: Option<CanvasViewport>,
    /// A left-drag pan in progress, armed by a single click's press and ended by its
    /// release (or by a double-click, which never pans).
    pub(super) drag: Option<EmbedPanDrag>,
    /// File opens queued by a double-click on a file card, performed by the window in
    /// `render` (the `BlockCard` actions precedent): this entity has no `Window`, and the
    /// open route (`click_file`) needs one.
    pub(super) open_requests: Rc<RefCell<Vec<String>>>,
    /// Link opens queued by a double-click on a link card (D337), performed by the window
    /// beside the file opens through `follow_link_url` — a sibling queue, never the file
    /// one, so an address can never reach `click_file`.
    pub(super) url_requests: Rc<RefCell<Vec<String>>>,
    /// The window to wake when an open is queued, so it is performed on the very next frame.
    pub(super) root: WeakEntity<RootView>,
    /// Logs the gestures, so a capture can show a pan, a zoom or an opened card was reached.
    pub(super) log: Arc<AppLog>,
    /// Ready background pictures for this board's groups (D343), keyed by group node id —
    /// the pane's exact map shape. Prefetched at build by the tick (the provider cannot ask:
    /// it runs in editor layout with no `cx`), then refreshed by the tick-pull sweep, which
    /// re-derives the map each tick so ready, failed, and watcher-invalidated pictures all
    /// land without a completion push. Absent id = plain group fill, the pane's rule.
    pub(super) group_pictures: HashMap<String, Arc<Vec<u8>>>,
}

impl CanvasEmbedView {
    /// A window point made box-local against the measured surface, or `None` before it has
    /// been measured (no usable origin yet — the first-frame guard the pane's wheel uses).
    fn local_point(&self, window_x: f32, window_y: f32) -> Option<(f32, f32)> {
        let (origin_x, origin_y, measured_w, measured_h) = self.client.get();
        if measured_w <= 1.0
            || measured_h <= 1.0
            || !measured_w.is_finite()
            || !measured_h.is_finite()
            || !window_x.is_finite()
            || !window_y.is_finite()
        {
            return None;
        }
        Some((window_x - origin_x, window_y - origin_y))
    }

    /// End a drag pan, keeping the panned view: `true` when the board moved, which logs
    /// `panned` once per gesture. A release and a release-out cannot double-log (the drag
    /// is taken, as `CanvasTab::finish_pan`).
    fn finish_drag(&mut self) -> bool {
        self.drag.take().is_some_and(|drag| drag.moved)
    }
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
            EmbedContent::Base { path, model, .. } => {
                root = root.role(Role::Table).aria_label(format!(
                    "Base {} view {} with {} rows",
                    path, model.view_name, model.visible_count
                ));
                let mut serial = 0usize;
                // The header opens the `.base` file in its own tab, like the tree's row.
                let open_requests = Rc::clone(&self.open_requests);
                let root_weak = self.root.clone();
                let log = self.log.clone();
                let base_path = path.clone();
                let header_label = if let Some(notice) = &model.notice {
                    format!("{} · {} · {}", path, model.view_name, notice)
                } else {
                    format!("{} · {}", path, model.view_name)
                };
                let header = div()
                    .id(("base-embed-header", cx.entity_id().as_u64() as usize))
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(self.caption_px)
                    .text_color(rgb(p.muted))
                    .overflow_hidden()
                    .child(header_label)
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        log.event("base-embed", &format!("open base {base_path}"));
                        open_requests.borrow_mut().push(base_path.clone());
                        if let Some(root) = root_weak.upgrade() {
                            root.update(cx, |_, cx| cx.notify());
                        }
                    });
                root = root.child(header);
                if !model.columns.is_empty() {
                    serial += 1;
                    let mut columns = div()
                        .id(("base-embed-columns", cx.entity_id().as_u64() as usize))
                        .flex()
                        .flex_row()
                        .gap_2()
                        .px(px(6.))
                        .text_size(self.caption_px)
                        .text_color(rgb(p.text))
                        .overflow_hidden();
                    for name in &model.columns {
                        columns = columns.child(div().flex_none().child(name.clone()));
                    }
                    root = root.child(columns);
                }
                let box_h = height;
                let row_capacity = (((box_h - 30.0) / 22.0).floor().max(1.0) as usize)
                    .saturating_sub(usize::from(!model.columns.is_empty()))
                    .max(1);
                let mut shown = 0usize;
                if model.rows.is_empty() {
                    root = root.child(
                        div()
                            .px(px(6.))
                            .text_size(self.caption_px)
                            .text_color(rgb(p.muted))
                            .child(model.empty_text.clone()),
                    );
                }
                for row in model.rows.iter().take(row_capacity) {
                    serial += 1;
                    shown += 1;
                    let mut line = div()
                        .id(("base-embed-row", serial))
                        .flex()
                        .flex_row()
                        .gap_2()
                        .px(px(6.))
                        .text_size(self.caption_px)
                        .text_color(rgb(if row.header { p.muted } else { p.text }))
                        .overflow_hidden();
                    if row.cells.len() > 1 {
                        for cell in &row.cells {
                            line =
                                line.child(div().flex_none().overflow_hidden().child(cell.clone()));
                        }
                    } else {
                        line = line.child(row.cells.first().cloned().unwrap_or_default());
                    }
                    if let Some(target) = row.target.clone() {
                        let open_requests = Rc::clone(&self.open_requests);
                        let root_weak = self.root.clone();
                        let log = self.log.clone();
                        line = line.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            log.event("base-embed", &format!("open {target}"));
                            open_requests.borrow_mut().push(target.clone());
                            if let Some(root) = root_weak.upgrade() {
                                root.update(cx, |_, cx| cx.notify());
                            }
                        });
                    }
                    root = root.child(line);
                }
                let left = model.rows.len().saturating_sub(shown);
                if left > 0 {
                    root = root.child(
                        div()
                            .px(px(6.))
                            .text_size(self.caption_px)
                            .text_color(rgb(p.muted))
                            .child(format!("… and {left} more")),
                    );
                }
                if let Some(status) = &model.status {
                    root = root.child(
                        div()
                            .px(px(6.))
                            .text_size(self.caption_px)
                            .text_color(rgb(p.muted))
                            .overflow_hidden()
                            .child(status.clone()),
                    );
                }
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
                // The view this frame draws through (C5b): the user's pan/zoom once a
                // gesture has taken one, else the C5a fit of the whole board. Everything
                // below — dots, cards, edges and the visible-rect cull — follows it, so a
                // board panned past the box draws nothing but the background and dots.
                let view = embed_view(self.user_view, doc, box_w, box_h);
                let scale = view.scale_or_one();
                // Gestures (C5b), the pane's vocabulary (D3/D4) in miniature: plain wheel
                // pans, ctrl/cmd+wheel zooms at the pointer, a left press arms a drag-pan
                // and a left double-click opens a file card's file. Every handler consumes
                // the event (`stop_propagation`): the wheel must not scroll the note under
                // the miniature, and a press here is read-only — a single click selects,
                // opens and drags nothing in the note. Handlers read the live `content`,
                // `user_view` and measured origin at event time (`this`), capturing only
                // this frame's box size, as the pane's wheel captures its guard rects.
                root = root
                    .on_scroll_wheel(cx.listener(
                        move |this, ev: &ScrollWheelEvent, _window, cx| {
                            cx.stop_propagation();
                            let pointer = window_point(ev.position);
                            let Some((local_x, local_y)) = this.local_point(pointer.0, pointer.1)
                            else {
                                return;
                            };
                            let current = match &this.content {
                                EmbedContent::Miniature { doc, .. } => {
                                    embed_view(this.user_view, doc, box_w, box_h)
                                }
                                EmbedContent::Base { .. } | EmbedContent::Placeholder { .. } => {
                                    return;
                                }
                            };
                            let delta = ev.delta.pixel_delta(px(16.));
                            let action = canvas_wheel_action(
                                ev.modifiers.control || ev.modifiers.platform,
                                ev.modifiers.shift,
                                f32::from(delta.x),
                                f32::from(delta.y),
                                false,
                                false,
                            );
                            let next = embed_wheel_view(current, action, local_x, local_y);
                            if next != current {
                                this.user_view = Some(next);
                                if let CanvasWheelAction::Zoom(_) = action {
                                    this.log.event(
                                        "canvas-embed",
                                        &format!("zoom {:.0}%", next.percent()),
                                    );
                                }
                                cx.notify();
                            }
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            let pointer = window_point(ev.position);
                            if ev.click_count == 2 {
                                // A double-click never pans (the pane clears its drag the
                                // same way): it either opens the card's file or is inert.
                                this.drag = None;
                                let hit = match &this.content {
                                    EmbedContent::Miniature { doc, .. } => this
                                        .local_point(pointer.0, pointer.1)
                                        .and_then(|(local_x, local_y)| {
                                            embed_card_at(
                                                doc,
                                                embed_view(this.user_view, doc, box_w, box_h),
                                                local_x,
                                                local_y,
                                            )
                                        }),
                                    EmbedContent::Base { .. }
                                    | EmbedContent::Placeholder { .. } => None,
                                };
                                if let Some(hit) = hit.as_ref()
                                    && let Some(path) = embed_hit_openable_file(hit)
                                {
                                    this.log.event(
                                        "canvas-embed",
                                        &format!("double-click opens {path}"),
                                    );
                                    this.open_requests.borrow_mut().push(path);
                                    if let Some(root) = this.root.upgrade() {
                                        root.update(cx, |_, cx| cx.notify());
                                    }
                                } else if let Some(hit) = hit.as_ref()
                                    && let Some(url) = embed_hit_openable_url(hit)
                                {
                                    // D337: the same double-click opens a link card's
                                    // address. The log carries the host only (credentials
                                    // and query never persist); the perform classifies
                                    // again before any hand-off.
                                    this.log.event(
                                        "canvas-embed",
                                        &format!(
                                            "double-click opens link {}",
                                            crate::crossvault::url_host_for_log(&url)
                                        ),
                                    );
                                    this.url_requests.borrow_mut().push(url);
                                    if let Some(root) = this.root.upgrade() {
                                        root.update(cx, |_, cx| cx.notify());
                                    }
                                }
                                return;
                            }
                            // One click arms the drag-pan and nothing else; a third or later
                            // rapid press is inert. The view changes only once the pointer
                            // moves (`pan_to`), so a plain click leaves the fitted view be.
                            this.drag = (ev.click_count == 1)
                                .then(|| EmbedPanDrag::new(pointer.0, pointer.1));
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _window, cx| {
                        let pointer = window_point(ev.position);
                        let mut view = match &this.content {
                            EmbedContent::Miniature { doc, .. } => {
                                embed_view(this.user_view, doc, box_w, box_h)
                            }
                            EmbedContent::Base { .. } | EmbedContent::Placeholder { .. } => return,
                        };
                        let moved = {
                            let Some(drag) = this.drag.as_mut() else {
                                return;
                            };
                            drag.pan_to(&mut view, pointer.0, pointer.1)
                        };
                        if moved {
                            cx.stop_propagation();
                            this.user_view = Some(view);
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _window, _cx| {
                            if this.finish_drag() {
                                this.log.event("canvas-embed", "panned");
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _window, _cx| {
                            if this.finish_drag() {
                                this.log.event("canvas-embed", "panned");
                            }
                        }),
                    );
                // Measure the surface: a column-width embed refits to the column it landed
                // in, and the gestures above convert their window points against the
                // measured origin (C5b measures a fixed-width embed too, for its origin).
                // When the measured rect changes, notify once so the next frame refits —
                // the `CanvasTab::client` pattern from the full pane's dot grid.
                {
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
                    // D338 tint, mirroring the pane: the node's colour spec (an unknown
                    // node's raw `"color"`, read-only) replaces the kind border; a
                    // coloured group also mixes its fill. No selection here, so no
                    // accent/source precedence to mirror.
                    let kind_border = if is_group || is_unknown {
                        p.border_subtle
                    } else {
                        p.border
                    };
                    let node_spec: Option<&str> = match node {
                        CanvasNode::Unknown(value) => value.get("color").and_then(|c| c.as_str()),
                        _ => node.color(),
                    };
                    let node_tint = node_spec.map(|spec| {
                        canvas_colour_rgb(
                            Some(spec),
                            kind_border,
                            [p.error, p.warning, p.success, p.info, p.link, p.accent],
                        )
                    });
                    // D343: this group's ready background picture elements, fitted per its
                    // style exactly as the pane draws them (`group_background_elements`),
                    // inserted ahead of the label below. Handler-free and clipped by the
                    // card's `overflow_hidden`, so C5b gestures are untouched; no ready
                    // picture means no elements and exactly today's plain fill.
                    let background_elements: Vec<AnyElement> = if is_group {
                        let fit = match node {
                            CanvasNode::Group(group) => {
                                group_background_fit(group.background_style.as_ref())
                            }
                            _ => GroupBackgroundFit::Cover,
                        };
                        self.group_pictures
                            .get(node.id())
                            .map(|bytes| {
                                group_background_elements(bytes, fit, width, height, scale)
                            })
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    let has_picture = !background_elements.is_empty();
                    let mut card = div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height))
                        .p_2()
                        .border_1()
                        .border_color(rgb(node_tint.unwrap_or(kind_border)))
                        .bg(rgb(if is_group {
                            match node_tint {
                                Some(tint) => mix(tint, mix(p.background, p.surface, 0.5), 0.5),
                                None => mix(p.background, p.surface, 0.5),
                            }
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
                        .overflow_hidden();
                    for element in background_elements {
                        card = card.child(element);
                    }
                    // D343 label wash, mirroring the pane: a group that drew a picture gets
                    // its label on a translucent theme chip; pictureless groups keep the
                    // plain label exactly.
                    card = if is_group && has_picture {
                        card.child(
                            div()
                                .bg(with_alpha(p.background, 0.7))
                                .px(px(4.))
                                .py(px(2.))
                                .child(label),
                        )
                    } else {
                        card.child(label)
                    };
                    let card = card.into_any_element();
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
                // stay visible; the helpers are shared with the pane since D345 measured
                // pure board scaling vanishing there too.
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
                        colour: canvas_colour_rgb(edge.color.as_deref(), p.accent, presets),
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
                                    let mut path = PathBuilder::stroke(px(
                                        canvas_edge_screen_stroke(2.0, scale),
                                    ));
                                    path.move_to(at(line.x1, line.y1));
                                    path.line_to(at(line.x2, line.y2));
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, rgb(line.colour));
                                    }
                                    let head_size = canvas_edge_screen_head(scale);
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
                if !embed_is_canvas(&parsed) && !embed_is_base(&parsed) {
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
    pub(super) fn embed_host_editors(&self, host: &EmbedHost) -> Vec<Entity<EditorState>> {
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
    pub(super) fn notify_embed_hosts(&self, hosts: &[EmbedHost], cx: &mut Context<Self>) {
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
    /// (the `follow_wiki_link` ruling), else the unique vault-wide canvas/base match. `None`
    /// means the chip: the written target resolved to neither a board nor a base file, so no
    /// miniature, base view or placeholder (other embeds keep today's behaviour).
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
        if embed_is_base(parsed) {
            let parsed_base = crate::basetab::parse_base_embed(&request.inner);
            let size = EmbedSize {
                width: parsed_base.width,
                height: parsed_base.height,
            };
            return Some(self.resolve_base_embed_content(&base, &parsed_base, size));
        }
        let resolved = base
            .as_ref()
            .and_then(|from| self.with_session(|s| s.resolve_link(from, &parsed.target)))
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

    /// The live source of an open `.base` tab for `path`, if any, so an embed shows unsaved
    /// rendered-tab source like the canvas miniature shows a board's live cards.
    fn open_base_source(&self, path: &VaultPath) -> Option<String> {
        if let Some(state) = self.base.as_ref()
            && state.path.as_ref() == Some(path)
        {
            return Some(state.source.clone());
        }
        self.all_tabs().find_map(|tab| {
            tab.base
                .as_ref()
                .filter(|state| state.path.as_ref() == Some(path))
                .map(|state| state.source.clone())
        })
    }

    /// Read a `.base` file through the session, cached by `(path, index version)`: a redrawn
    /// frame re-reads nothing, while a save or watcher change bumps the version and re-reads.
    fn load_embed_base_source(&mut self, path: &VaultPath) -> Result<String, String> {
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
        let key = (path.as_str().to_string(), version);
        if let Some(cached) = self.embed_base_cache.get(&key) {
            return cached.clone();
        }
        let loaded = match self.with_session(|s| s.read_file(path)) {
            Some(Ok(file)) => match std::str::from_utf8(&file.bytes) {
                Ok(text) => Ok(text.to_string()),
                Err(error) => Err(format!("it is not UTF-8 text ({error})")),
            },
            Some(Err(error)) => Err(format!("could not be read ({error:?})")),
            None => Err("no vault is open".to_string()),
        };
        self.embed_base_cache.insert(key, loaded.clone());
        loaded
    }

    /// Resolve and evaluate one `.base` embed: missing/ambiguous/base-error placeholders and a
    /// readable table/list model with clickable rows. `this` is the embedding file (the note for
    /// a tab editor, the board for a card or face editor).
    fn resolve_base_embed_content(
        &mut self,
        embedding: &Option<VaultPath>,
        parsed: &crate::basetab::ParsedBaseEmbed,
        size: EmbedSize,
    ) -> EmbedContent {
        use crate::blockviews::BaseEmbedResolution;
        let target = parsed.target.clone();
        let mut resolution = BaseEmbedResolution::Missing;
        if let Some(from) = embedding {
            if let Some(found) = self.with_session(|s| s.resolve_link(from, &target)) {
                match found {
                    Resolution::Resolved(path) if crate::basetab::is_base_path(path.as_str()) => {
                        resolution = BaseEmbedResolution::Found(path);
                    }
                    Resolution::Ambiguous(paths) => {
                        let bases: Vec<VaultPath> = paths
                            .into_iter()
                            .filter(|path| crate::basetab::is_base_path(path.as_str()))
                            .collect();
                        match bases.len() {
                            1 => {
                                if let Some(path) = bases.into_iter().next() {
                                    resolution = BaseEmbedResolution::Found(path);
                                }
                            }
                            n if n > 1 => {
                                resolution = BaseEmbedResolution::Ambiguous {
                                    target: target.clone(),
                                    matches: bases
                                        .iter()
                                        .map(|path| path.as_str().to_string())
                                        .collect(),
                                };
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        if matches!(resolution, BaseEmbedResolution::Missing) {
            resolution = crate::blockviews::resolve_base_embed(&self.files, &target);
        }
        let path = match resolution {
            BaseEmbedResolution::Found(path) => path,
            BaseEmbedResolution::Ambiguous { matches, .. } => {
                let reason = crate::blockviews::base_embed_ambiguous_reason(&target, &matches);
                self.log
                    .event("base", &format!("embed {target} ambiguous: {reason}"));
                return EmbedContent::Placeholder {
                    title: target,
                    reason,
                    size,
                };
            }
            BaseEmbedResolution::Missing => {
                let reason = crate::blockviews::base_embed_missing_reason(&target);
                self.log
                    .event("base", &format!("embed {target} missing: {reason}"));
                return EmbedContent::Placeholder {
                    title: target,
                    reason,
                    size,
                };
            }
        };
        let source = match self.open_base_source(&path) {
            Some(source) => Ok(source),
            None => self.load_embed_base_source(&path),
        };
        let source = match source {
            Ok(source) => source,
            Err(reason) => {
                self.log
                    .event("base", &format!("embed {} error: {reason}", path.as_str()));
                return EmbedContent::Placeholder {
                    title: path.as_str().to_string(),
                    reason,
                    size,
                };
            }
        };
        let Some(data) = self.base_memory_snapshot() else {
            return EmbedContent::Placeholder {
                title: path.as_str().to_string(),
                reason: "no vault index is open, so the base cannot be evaluated".to_string(),
                size,
            };
        };
        let this_path = embedding.as_ref().map(|path| path.as_str());
        let now = (epoch_ms() as i64).max(0);
        match crate::blockviews::base_embed_model(
            path.as_str(),
            this_path,
            parsed.fragment.as_deref(),
            &source,
            &data,
            now,
        ) {
            Ok(model) => {
                self.log.event(
                    "base",
                    &format!(
                        "embed {} view {} ({} rows)",
                        path.as_str(),
                        model.view_name,
                        model.visible_count
                    ),
                );
                EmbedContent::Base {
                    path: path.as_str().to_string(),
                    model: Box::new(model),
                    size,
                }
            }
            Err(failure) => {
                let reason = failure.reason();
                self.log
                    .event("base", &format!("embed {} error: {reason}", path.as_str()));
                EmbedContent::Placeholder {
                    title: path.as_str().to_string(),
                    reason,
                    size,
                }
            }
        }
    }

    /// Perform the file opens the embed views queued (C5b): a double-click on a file card
    /// inside a miniature pushes the card's path onto `embed_open_requests` and wakes this
    /// window; the drain runs in `render` beside `perform_block_actions` (which calls this),
    /// where the `Window` the route needs exists. Each path goes through `click_file` — the
    /// tree's own dispatch, the same route a file card's double-click takes on the full
    /// board (`canvas_card_press`, C4) — so a `.md` opens a note tab, a `.canvas` a canvas
    /// tab, a diagram or PDF its own viewer, and anything else its attachment tab (or its
    /// error tab, unresolved). The click logs as the tree click logs.
    pub(super) fn perform_embed_open_requests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let queued: Vec<String> = self.embed_open_requests.borrow_mut().drain(..).collect();
        for path in queued {
            self.log.event("click", &format!("file {path}"));
            self.click_file(&path, window, cx);
        }
    }

    /// Perform the link opens the embed views queued (D337): a double-click on a link
    /// card inside a miniature pushes the card's address onto `embed_url_requests` and
    /// wakes this window; the drain runs beside the file opens in `render`. Each address
    /// goes through `follow_link_url` — the shared D336 policy — so an allowlisted
    /// address hands off to the OS opener and anything else is refused, exactly as a
    /// note link or a full-board link card behaves.
    pub(super) fn perform_embed_url_open_requests(&mut self, cx: &mut Context<Self>) {
        let queued: Vec<String> = self.embed_url_requests.borrow_mut().drain(..).collect();
        for url in queued {
            self.follow_link_url(&url, cx);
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
                self.embed_base_cache.clear();
                cx.notify();
            }
            self.embed_stamp = Some(stamp);
        }
        // D343 tick-pull sweep: re-derive every built miniature's group pictures from the
        // manager (ready hit = map lookup; a miss re-asks, exactly as the pane re-asks per
        // frame). Covers decodes landing, failures, and watcher invalidations uniformly —
        // an invalidated picture drops OUT of the map. The picture changes pixels inside a
        // fixed-height box, so hosts are not re-notified: no relayout depends on it.
        {
            let views: Vec<Entity<CanvasEmbedView>> = self.embed_views.values().cloned().collect();
            for entity in views {
                let (sources, current) = {
                    let view = entity.read(cx);
                    let sources = match &view.content {
                        EmbedContent::Miniature { doc, .. } => group_background_sources(doc),
                        EmbedContent::Base { .. } | EmbedContent::Placeholder { .. } => Vec::new(),
                    };
                    (sources, view.group_pictures.clone())
                };
                let mut next: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
                for (id, path) in &sources {
                    if let Some(bytes) = self.group_background_picture(path, cx) {
                        next.insert(id.clone(), bytes);
                    }
                }
                let changed = next.len() != current.len()
                    || next.iter().any(|(id, bytes)| {
                        current.get(id).is_none_or(|old| !Arc::ptr_eq(old, bytes))
                    });
                if changed {
                    entity.update(cx, |view, cx| {
                        view.group_pictures = next;
                        cx.notify();
                    });
                }
            }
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
            if !embed_is_canvas(&parsed) && !embed_is_base(&parsed) {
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
            // D343 prefetch: the tick owns `&mut self` + `cx`, so it asks the group
            // manager for this board's ready pictures before the entity exists (misses
            // start the deduped decode; the sweep above lands them). Placeholders ask
            // nothing.
            let initial_pictures: HashMap<String, Arc<Vec<u8>>> = match &content {
                EmbedContent::Miniature { doc, .. } => {
                    let mut pictures = HashMap::new();
                    for (id, path) in group_background_sources(doc) {
                        if let Some(bytes) = self.group_background_picture(&path, cx) {
                            pictures.insert(id, bytes);
                        }
                    }
                    pictures
                }
                EmbedContent::Base { .. } | EmbedContent::Placeholder { .. } => HashMap::new(),
            };
            let open_requests = Rc::clone(&self.embed_open_requests);
            let url_requests = Rc::clone(&self.embed_url_requests);
            let root = cx.weak_entity();
            let log = self.log.clone();
            let entity = cx.new(|_| CanvasEmbedView {
                content,
                palette: self.palette,
                text_px: self.metrics.text(1),
                caption_px: TypeRole::Caption.size(&self.metrics),
                client: Rc::new(Cell::new((0.0, 0.0, 0.0, 0.0))),
                // A fresh entity starts at the fitted view (C5b); a stamp clear drops the
                // entity whole, which is also what resets a user's pan/zoom.
                user_view: None,
                drag: None,
                open_requests,
                url_requests,
                root,
                log,
                group_pictures: initial_pictures,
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

    /// C5b (req_canvas_8): the fitted view is the untouched starting state — with no user
    /// view the miniature draws through the C5a fit, and once a gesture has taken a view
    /// that view stands verbatim (a later box change never refits over it, D304).
    #[test]
    fn req_canvas_8_1_the_fitted_view_is_the_untouched_starting_view() {
        let doc = board(
            r#"{"nodes":[
                {"id":"a","type":"text","x":0,"y":0,"width":400,"height":100,"text":"A"}
            ]}"#,
        );
        let fitted = embed_view(None, &doc, 200.0, 200.0);
        assert_eq!(
            fitted,
            fit_viewport(Some((0.0, 0.0, 400.0, 100.0)), 200.0, 200.0)
        );
        assert_eq!(fitted.scale, 0.5);
        let taken = CanvasViewport {
            pan_x: 12.0,
            pan_y: -7.0,
            scale: 2.0,
        };
        assert_eq!(embed_view(Some(taken), &doc, 200.0, 200.0), taken);
        assert_eq!(
            embed_view(Some(taken), &doc, 900.0, 50.0),
            taken,
            "a different box does not refit over the user's camera"
        );
    }

    /// C5b (req_canvas_8): wheel adjustment mirrors the pane (D3) — plain wheel pans by
    /// the delta, ctrl+wheel zooms about the pointer keeping the board point under it
    /// fixed, and the scale clamps to the pane's 0.1..=8 range (`zoom_at`'s clamp).
    #[test]
    fn req_canvas_8_2_wheel_pans_and_ctrl_wheel_zooms_at_the_pointer_within_the_clamp() {
        let view = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        // Plain wheel: the pane's ruling pans by both deltas, sign included.
        let action = canvas_wheel_action(false, false, 10.0, -30.0, false, false);
        assert_eq!(
            action,
            CanvasWheelAction::Pan {
                dx: 10.0,
                dy: -30.0
            }
        );
        let panned = embed_wheel_view(view, action, 40.0, 40.0);
        assert_eq!(
            (panned.pan_x, panned.pan_y, panned.scale),
            (10.0, -30.0, 1.0)
        );
        // Ctrl+wheel: factor 1 + 500 * 0.002 = 2, about the pointer (200, 150).
        let action = canvas_wheel_action(true, false, 0.0, 500.0, false, false);
        assert_eq!(action, CanvasWheelAction::Zoom(2.0));
        let zoomed = embed_wheel_view(view, action, 200.0, 150.0);
        assert_eq!(zoomed.scale, 2.0);
        assert_eq!(
            zoomed.to_board(200.0, 150.0),
            view.to_board(200.0, 150.0),
            "the board point under the pointer stays under it"
        );
        assert_eq!(zoomed.to_board(200.0, 150.0), (200.0, 150.0));
        // The clamps: the pane's bounds, reached through the same `zoom_at`.
        assert_eq!(
            embed_wheel_view(view, CanvasWheelAction::Zoom(1000.0), 0.0, 0.0).scale,
            CANVAS_ZOOM_MAX
        );
        assert_eq!(
            embed_wheel_view(view, CanvasWheelAction::Zoom(1e-9), 0.0, 0.0).scale,
            CANVAS_ZOOM_MIN
        );
        // Nothing scrollable owns a miniature's wheel, but a non-finite delta still
        // decides nothing, and a bogus factor changes nothing.
        let undecided = canvas_wheel_action(false, false, f32::NAN, 1.0, false, false);
        assert_eq!(undecided, CanvasWheelAction::ScrollableOnly);
        assert_eq!(embed_wheel_view(view, undecided, 0.0, 0.0), view);
        assert_eq!(
            embed_wheel_view(view, CanvasWheelAction::Zoom(0.0), 5.0, 5.0),
            view
        );
    }

    /// C5b (req_canvas_8): a left-drag pans by the distance since the last move (the
    /// pane's `pan_to` rule): no movement, no pan and no `moved`; movement follows the
    /// pointer in window pixels and repeats from the new point.
    #[test]
    fn req_canvas_8_3_a_drag_pan_follows_the_pointer_from_the_last_move() {
        let mut view = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        let mut drag = EmbedPanDrag::new(100.0, 100.0);
        assert!(!drag.moved);
        assert!(!drag.pan_to(&mut view, 100.0, 100.0), "no movement, no pan");
        assert_eq!((view.pan_x, view.pan_y), (0.0, 0.0));
        assert!(drag.pan_to(&mut view, 130.0, 90.0));
        assert!(drag.moved);
        assert_eq!((view.pan_x, view.pan_y), (30.0, -10.0));
        assert!(
            !drag.pan_to(&mut view, 130.0, 90.0),
            "still pointer, still view"
        );
        assert!(drag.pan_to(&mut view, 120.0, 95.0));
        assert_eq!(
            (view.pan_x, view.pan_y),
            (20.0, -5.0),
            "each move pans from the last, as the pane's pan does"
        );
    }

    /// The C5b fixture board: one card of each kind at known frames, plus a text card
    /// overlapping the file card later in document order (on top of it in z-order).
    fn gesture_board() -> CanvasDoc {
        board(
            r#"{"nodes":[
                {"id":"g","type":"group","x":400,"y":0,"width":200,"height":200,"label":"G"},
                {"id":"a","type":"text","x":0,"y":0,"width":100,"height":50,"text":"A"},
                {"id":"b","type":"file","x":200,"y":0,"width":100,"height":50,"file":"notes/b.md"},
                {"id":"c","type":"link","x":0,"y":100,"width":100,"height":50,"url":"https://example.test"},
                {"id":"u","type":"weird","x":600,"y":0,"width":80,"height":40},
                {"id":"d","type":"text","x":200,"y":0,"width":50,"height":50,"text":"D"}
            ]}"#,
        )
    }

    /// C5b (req_canvas_8): hit-testing a box-local point through the current view — the
    /// fitted identity view, then the same screen point under a panned view and a zoomed
    /// view lands on the board point those views put there; empty board space hits
    /// nothing, and the later (topmost) card wins an overlap.
    #[test]
    fn req_canvas_8_4_hit_testing_follows_the_panned_and_zoomed_view() {
        let doc = gesture_board();
        let identity = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        // (250, 25) is inside file card b; (50, 25) inside text a; (650, 20) inside the
        // unknown placeholder; (150, 75) is empty board between the cards.
        let hit = embed_card_at(&doc, identity, 250.0, 25.0).expect("b is under the point");
        assert_eq!((hit.id.as_str(), hit.kind), ("b", "file"));
        assert_eq!(hit.file.as_deref(), Some("notes/b.md"));
        let hit = embed_card_at(&doc, identity, 50.0, 25.0).expect("a is under the point");
        assert_eq!((hit.id.as_str(), hit.kind), ("a", "text"));
        let hit = embed_card_at(&doc, identity, 650.0, 20.0).expect("u is under the point");
        assert_eq!((hit.id.as_str(), hit.kind), ("u", "unknown"));
        assert_eq!(embed_card_at(&doc, identity, 150.0, 75.0), None);
        // The overlap: (210, 10) is inside both b and the later text card d; d is on top.
        let hit = embed_card_at(&doc, identity, 210.0, 10.0).expect("d is on top there");
        assert_eq!((hit.id.as_str(), hit.kind), ("d", "text"));
        // Panned left by 200: screen (50, 25) now shows board (250, 25) — file card b,
        // where the same screen point before showed text card a.
        let panned = CanvasViewport {
            pan_x: -200.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        let hit = embed_card_at(&doc, panned, 50.0, 25.0).expect("b moved under the point");
        assert_eq!((hit.id.as_str(), hit.kind), ("b", "file"));
        // Zoomed 2x about the origin: screen (500, 50) shows board (250, 25) — b again.
        let zoomed = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 2.0,
        };
        let hit = embed_card_at(&doc, zoomed, 500.0, 50.0).expect("b zoomed under the point");
        assert_eq!((hit.id.as_str(), hit.kind), ("b", "file"));
        // A fitted-down view: at 50 % the file card's screen span is (100..150, 0..25).
        let fitted = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 0.5,
        };
        let hit = embed_card_at(&doc, fitted, 140.0, 10.0).expect("b fitted under the point");
        assert_eq!(hit.id.as_str(), "b");
    }

    /// C5b (req_canvas_8): double-click eligibility (ticket §10/Q8) — a file card opens
    /// its file; a text, link, group or unknown card is inert, as is a file card with no
    /// path to open.
    #[test]
    fn req_canvas_8_5_only_a_file_or_link_card_opens_on_double_click() {
        // C5b opened file cards from a miniature; D337 (link cards) extends the same
        // double-click to link cards, queued for the shared link policy. Text, group and
        // unknown cards stay inert, and an empty path/address opens nothing.
        let doc = gesture_board();
        let identity = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        let openable = |x: f32, y: f32| {
            embed_card_at(&doc, identity, x, y)
                .as_ref()
                .and_then(embed_hit_openable_file)
        };
        let openable_url = |x: f32, y: f32| {
            embed_card_at(&doc, identity, x, y)
                .as_ref()
                .and_then(embed_hit_openable_url)
        };
        assert_eq!(openable(270.0, 25.0).as_deref(), Some("notes/b.md"));
        assert_eq!(openable(50.0, 25.0), None, "a text card never opens");
        assert_eq!(openable(50.0, 125.0), None, "a link card is no file card");
        assert_eq!(
            openable_url(50.0, 125.0).as_deref(),
            Some("https://example.test"),
            "a link card opens its address from here (D337)"
        );
        assert_eq!(
            openable_url(270.0, 25.0),
            None,
            "a file card carries no address"
        );
        assert_eq!(openable(500.0, 150.0), None, "a group card never opens");
        assert_eq!(
            openable_url(500.0, 150.0),
            None,
            "a group carries no address"
        );
        assert_eq!(openable(650.0, 20.0), None, "an unknown card never opens");
        assert_eq!(
            openable(150.0, 75.0),
            None,
            "empty board space opens nothing"
        );
        let pathless = EmbedHit {
            id: "x".to_string(),
            kind: "file",
            file: Some(String::new()),
            url: None,
        };
        assert_eq!(
            embed_hit_openable_file(&pathless),
            None,
            "a file card with an empty path has nothing to open"
        );
        let addressless = EmbedHit {
            id: "y".to_string(),
            kind: "link",
            file: None,
            url: Some(String::new()),
        };
        assert_eq!(
            embed_hit_openable_url(&addressless),
            None,
            "a link card with an empty address has nothing to open"
        );
    }

    /// C5b (req_canvas_8): panned past the board, the visible board rectangle holds no
    /// card — the cull draws nothing (empty space shows through: no placeholder, no
    /// crash), exactly as the fitted view draws what it shows.
    #[test]
    fn req_canvas_8_6_panning_off_the_board_culls_every_card() {
        let doc = gesture_board();
        let identity = CanvasViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        let visible = visible_board_rect(identity, 800.0, 200.0);
        assert_eq!(visible, (0.0, 0.0, 800.0, 200.0));
        assert!(
            doc.nodes.iter().any(|node| canvas_node_frame(node)
                .is_some_and(|rect| frame_intersects_visible(&rect, visible))),
            "the identity view shows cards"
        );
        // The user's view panned 100000 px left: the box now looks at board x >= 100000,
        // past every card and every edge span on the board.
        let off_board = CanvasViewport {
            pan_x: -100000.0,
            pan_y: 0.0,
            scale: 1.0,
        };
        assert_eq!(embed_view(Some(off_board), &doc, 800.0, 200.0), off_board);
        let visible = visible_board_rect(off_board, 800.0, 200.0);
        assert_eq!(visible.0, 100000.0);
        assert!(
            doc.nodes.iter().all(|node| canvas_node_frame(node)
                .is_none_or(|rect| !frame_intersects_visible(&rect, visible))),
            "no card draws in empty space far past the board"
        );
        assert!(!segment_intersects_visible(0.0, 0.0, 680.0, 40.0, visible));
    }
}
